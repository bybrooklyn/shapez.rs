//! The item ejector system (`systems/item_ejector.js`) and the shared
//! "hand an item to a building" logic, plus upstream's stale-area tracking
//! (`core/stale_area_detector.js`).
//!
//! Every ejector slot remembers what it ejects into: a belt path, or another
//! building's acceptor slot. Those caches are rebuilt lazily: entity signals
//! mark a rectangle as stale, and the system recomputes the slots of every
//! ejector in that rectangle at the start of its next update.

use crate::belt::ITEM_SPACING_ON_BELTS;
use crate::entity::{Entity, EntityId, EntityManager};
use crate::geometry::{Direction, TileRect};
use crate::item::Item;
use crate::world::World;

/// `StaleAreaDetector`: a rectangle that needs recomputing, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StaleArea {
    pub area: Option<TileRect>,
}

impl StaleArea {
    /// `invalidate(area)`.
    pub fn invalidate(&mut self, area: TileRect) {
        self.area = Some(match self.area {
            Some(a) => a.union(&area),
            None => area,
        });
    }

    /// The checker `recomputeOnComponentsChanged` installs on the entity
    /// signals: if `watched` (the entity has one of the watched components),
    /// invalidate its bounds grown by `tiles_around`.
    pub fn on_entity_signal(&mut self, entity: &Entity, watched: bool, tiles_around: i32) {
        if watched {
            self.invalidate(
                entity
                    .static_map
                    .tile_space_bounds()
                    .expanded_in_all_directions(tiles_around),
            );
        }
    }

    /// The first half of `update()`: hands out the area to recompute and
    /// clears it.
    pub fn take(&mut self) -> Option<TileRect> {
        self.area.take()
    }
}

impl World {
    /// The pass-over part shared by `ItemEjectorSystem.tryPassOverItem` and
    /// `BeltPath.computePassOverFunctionWithoutBelts`: offers `item` to the
    /// building `receiver` through its acceptor slot `slot_index`. Checked in
    /// upstream's order: item processor, underground belt, storage (filters
    /// arrive with the filter building).
    pub(crate) fn pass_over_to_building(
        &mut self,
        receiver: EntityId,
        slot_index: usize,
        item: Item,
    ) -> bool {
        let entities = &mut self.entities;
        if let Some(row) = entities.processors.row(receiver) {
            // Only the quad painter reads its wires (`check_requirements`).
            let wire_inputs = if entities
                .processors
                .at(row)
                .1
                .processing_requirement
                .is_some()
            {
                let entity = entities
                    .get(receiver)
                    .expect("pass-over target is not registered");
                self.wires.truthy_inputs(entity.wired_pins().as_ref())
            } else {
                [false; 4]
            };
            let processor = entities.processors.at_mut(row).1;
            if !processor.check_requirements(&item, slot_index, wire_inputs) {
                return false;
            }
            let taken = processor.try_take_item(item, slot_index);
            if taken {
                self.wake_building(receiver);
            }
            return taken;
        }
        if let Some(storage) = entities.storages.get_mut(receiver) {
            if storage.can_accept_item(&item) {
                storage.take_item(item);
                self.wake_building(receiver);
                return true;
            }
            return false;
        }
        if let Some(underground) = entities.undergrounds.get_mut(receiver) {
            return underground.try_accept_external_item(item);
        }
        let entity = entities
            .get_mut(receiver)
            .expect("pass-over target is not registered");
        if entity.filter().is_some() {
            return self.filter_try_accept(receiver, item);
        }
        false
    }

    /// Whether a building can be handed items by pass-over at all (the
    /// `passOver` function upstream builds is not undefined).
    pub(crate) fn has_pass_over(entities: &EntityManager, id: EntityId) -> bool {
        let entity = entities.get(id).expect("registered");
        entities.processors.row(id).is_some()
            || entities.undergrounds.row(id).is_some()
            || entities.storages.row(id).is_some()
            || entity.filter().is_some()
    }

    /// `ItemEjectorSystem.recomputeArea(area)`.
    fn ejector_recompute_area(&mut self, area: TileRect) {
        let mut seen: Vec<EntityId> = Vec::new();
        for x in 0..area.w {
            for y in 0..area.h {
                let Some(id) =
                    self.map
                        .layer_content_xy(area.x + x, area.y + y, crate::map::Layer::Regular)
                else {
                    continue;
                };
                let has_ejector = self.entities.ejectors.row(id).is_some();
                if has_ejector && !seen.contains(&id) {
                    seen.push(id);
                    self.ejector_recompute_single_entity_cache(id);
                }
            }
        }
    }

    /// `ItemEjectorSystem.recomputeSingleEntityCache(entity)`.
    pub(crate) fn ejector_recompute_single_entity_cache(&mut self, id: EntityId) {
        let entity = self.entities.get(id).expect("listed");
        let static_comp = entity.static_map;
        let num_slots = self.entities.ejector(id).expect("ejector").slots.len();
        for slot_index in 0..num_slots {
            let slot = self.entities.ejector(id).expect("ejector").slots[slot_index];
            let ws_tile = static_comp.local_tile_to_world(slot.pos);
            let ws_direction = static_comp.local_direction_to_world(slot.direction);
            let target_tile = ws_tile + ws_direction.to_vector();

            let mut target_entity = None;
            let mut belt_path = None;
            let mut dest_slot = None;
            for target_id in self
                .map
                .layers_contents_multiple_xy(target_tile.x, target_tile.y)
            {
                let target = self
                    .entities
                    .get(target_id)
                    .expect("map references unregistered entity");
                let target_static = &target.static_map;
                if let Some(belt) = &target.belt {
                    let belt_accepting_direction =
                        target_static.local_direction_to_world(Direction::Top);
                    if ws_direction == belt_accepting_direction {
                        target_entity = Some(target_id);
                        belt_path = belt.assigned_path;
                        break;
                    }
                }
                let Some(acceptor) = &target.item_acceptor else {
                    continue;
                };
                let Some(matching) = acceptor.find_matching_slot(
                    target_static.world_to_local_tile(target_tile),
                    target_static.world_direction_to_local(ws_direction),
                ) else {
                    continue;
                };
                target_entity = Some(target_id);
                dest_slot = Some(matching);
                break;
            }
            let slot = &mut self.entities.ejector_mut(id).expect("ejector").slots[slot_index];
            slot.cached_target_entity = target_entity;
            slot.cached_belt_path = belt_path;
            slot.cached_dest_slot = dest_slot.map(|s| u8::try_from(s).expect("few acceptor slots"));
        }
    }

    /// `ItemEjectorSystem.update()`.
    pub(crate) fn ejector_update(&mut self) {
        if let Some(area) = self.ejector_stale_area.take() {
            self.ejector_recompute_area(area);
        }
        self.belts.forget_gone();
        let progress_growth = 2.0 * self.tickrate.delta_seconds;
        let belt_base_speed = self.improvements.belt_base_speed();
        let belt_progress_per_tick = self.belt_progress_per_tick();

        // Rows don't move during the update: entities only come and go
        // through placement and removal.
        let step = progress_growth * belt_base_speed * ITEM_SPACING_ON_BELTS;
        for row in 0..self.entities.ejectors.len() {
            let num_slots = self.entities.ejectors.at(row).1.slots.len();
            for j in 0..num_slots {
                let slot = &mut self.entities.ejectors.at_mut(row).1.slots[j];
                let Some(item) = slot.item else { continue };
                slot.progress = f64::min(1.0, slot.progress + step);
                if slot.progress < 1.0 {
                    continue;
                }
                let (belt_path, dest_slot, target, refused_in) = (
                    slot.cached_belt_path,
                    slot.cached_dest_slot.map(usize::from),
                    slot.cached_target_entity,
                    slot.refused_in_sleep.0,
                );

                let accepted = if let Some(path) = belt_path {
                    // Always ends this slot's turn, accepted or not. A
                    // refusal leaves the path as it was, asleep or not, so a
                    // path that refused and has slept untouched since would
                    // refuse again.
                    let sleep = self.belts.sleep_of(path);
                    if sleep != 0 && sleep == refused_in {
                        continue;
                    }
                    let accepted = self
                        .belts
                        .get_mut_quiet(path)
                        .try_accept_item(item, belt_progress_per_tick);
                    if accepted {
                        self.belts.wake(path);
                    } else {
                        self.entities.ejectors.at_mut(row).1.slots[j]
                            .refused_in_sleep
                            .0 = sleep;
                    }
                    accepted
                } else if let Some(dest_slot) = dest_slot {
                    let dest = target.expect("dest slot without target entity");
                    let target = self.entities.get(dest).expect("stale ejector target");
                    let can_accept = target
                        .item_acceptor
                        .as_ref()
                        .expect("target has no acceptor")
                        .can_accept_item(dest_slot, &item);
                    // tryPassOverItem: a target with a belt component would go
                    // to its path, but belts have no acceptor slots to match.
                    let accepted = can_accept && self.pass_over_to_building(dest, dest_slot, item);
                    if accepted {
                        let direction = self
                            .entities
                            .get(dest)
                            .expect("target")
                            .item_acceptor
                            .as_ref()
                            .expect("acceptor")
                            .slots[dest_slot]
                            .direction;
                        self.on_item_accepted(dest, dest_slot, direction, item, 0.0);
                    }
                    accepted
                } else {
                    false
                };
                if accepted {
                    let (uid, ejector) = self.entities.ejectors.at_mut(row);
                    ejector.slots[j].item = None;
                    self.wake_building(uid);
                }
            }
        }
    }
}
