//! The item ejector system (`systems/item_ejector.js`) and the shared
//! "hand an item to a building" logic, plus upstream's stale-area tracking
//! (`core/stale_area_detector.js`).
//!
//! Every ejector slot remembers what it ejects into: a belt path, or another
//! building's acceptor slot. Those caches are rebuilt lazily: entity signals
//! mark a rectangle as stale, and the system recomputes the slots of every
//! ejector in that rectangle at the start of its next update.

use crate::belt::ITEM_SPACING_ON_BELTS;
use crate::entity::{Entity, EntityId, PathId};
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

const MAX_READY: usize = crate::entity::ItemEjector::MAX_SLOTS;

/// A slot whose item reached the end this tick, and where it goes.
#[derive(Clone, Copy)]
struct Ready {
    slot: usize,
    item: Item,
    belt_path: Option<PathId>,
    dest_slot: Option<usize>,
    target: Option<EntityId>,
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
        let entity = self
            .entities
            .get_mut(receiver)
            .expect("pass-over target is not registered");
        if let Some(processor) = entity.item_processor.as_mut() {
            let wire_inputs = self.wires.truthy_inputs(entity.wired_pins.as_ref());
            if !processor.check_requirements(&item, slot_index, wire_inputs) {
                return false;
            }
            return processor.try_take_item(item, slot_index);
        }
        if let Some(underground) = entity.underground_belt.as_mut() {
            return underground.try_accept_external_item(item);
        }
        if let Some(storage) = entity.storage.as_mut() {
            if storage.can_accept_item(&item) {
                storage.take_item(item);
                return true;
            }
            return false;
        }
        if entity.filter.is_some() {
            return self.filter_try_accept(receiver, item);
        }
        false
    }

    /// Whether a building can be handed items by pass-over at all (the
    /// `passOver` function upstream builds is not undefined).
    pub(crate) fn has_pass_over(entity: &Entity) -> bool {
        entity.item_processor.is_some()
            || entity.underground_belt.is_some()
            || entity.storage.is_some()
            || entity.filter.is_some()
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
                let has_ejector = self
                    .entities
                    .get(id)
                    .is_some_and(|e| e.item_ejector.is_some());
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
        let num_slots = entity.item_ejector.as_ref().expect("ejector").slots.len();
        for slot_index in 0..num_slots {
            let slot = self
                .entities
                .get(id)
                .expect("listed")
                .item_ejector
                .as_ref()
                .expect("ejector")
                .slots[slot_index];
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
            let slot = &mut self
                .entities
                .get_mut(id)
                .expect("listed")
                .item_ejector
                .as_mut()
                .expect("ejector")
                .slots[slot_index];
            slot.cached_target_entity = target_entity;
            slot.cached_belt_path = belt_path;
            slot.cached_dest_slot = dest_slot;
        }
    }

    /// `ItemEjectorSystem.update()`.
    pub(crate) fn ejector_update(&mut self) {
        if let Some(area) = self.ejector_stale_area.take() {
            self.ejector_recompute_area(area);
        }
        let progress_growth = 2.0 * self.tickrate.delta_seconds;
        let belt_base_speed = self.improvements.belt_base_speed();
        let belt_progress_per_tick = self.belt_progress_per_tick();

        // Entities only come and go through placement and removal, never
        // during an update, so the list holds still. Each slot's progress
        // depends on itself alone, so every slot of an ejector moves on
        // first, then the ones that reached the end hand over in slot
        // order, as upstream's single loop does.
        for i in 0..self
            .entities
            .with(crate::entity::Component::ItemEjector)
            .len()
        {
            let id = self.entities.with(crate::entity::Component::ItemEjector)[i];
            // The slots that reached the end, and what each hands over.
            let mut ready = [None; MAX_READY];
            let mut n_ready = 0;
            {
                let ejector = self
                    .entities
                    .get_mut(id)
                    .expect("listed")
                    .item_ejector
                    .as_mut()
                    .expect("listed");
                for (j, slot) in ejector.slots.iter_mut().enumerate() {
                    let Some(item) = slot.item else { continue };
                    slot.progress = f64::min(
                        1.0,
                        slot.progress + progress_growth * belt_base_speed * ITEM_SPACING_ON_BELTS,
                    );
                    if slot.progress >= 1.0 {
                        ready[n_ready] = Some(Ready {
                            slot: j,
                            item,
                            belt_path: slot.cached_belt_path,
                            dest_slot: slot.cached_dest_slot,
                            target: slot.cached_target_entity,
                        });
                        n_ready += 1;
                    }
                }
            }
            for r in ready[..n_ready].iter().flatten() {
                let (j, item) = (r.slot, r.item);

                let accepted = if let Some(path) = r.belt_path {
                    // Always ends this slot's turn, accepted or not. A
                    // refusal leaves the path as it was, asleep or not.
                    let accepted = self
                        .belts
                        .get_mut_quiet(path)
                        .try_accept_item(item, belt_progress_per_tick);
                    if accepted {
                        self.belts.wake(path);
                    }
                    accepted
                } else if let Some(dest_slot) = r.dest_slot {
                    let dest = r.target.expect("dest slot without target entity");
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
                    self.entities
                        .get_mut(id)
                        .expect("listed")
                        .item_ejector
                        .as_mut()
                        .expect("listed")
                        .slots[j]
                        .item = None;
                }
            }
        }
    }
}
