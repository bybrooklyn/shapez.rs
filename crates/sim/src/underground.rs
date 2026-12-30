//! Underground belts (tunnels): `systems/underground_belt.js` and the
//! placement logic of `buildings/underground_belt.js`.
//!
//! A sender (entrance) takes one item at a time from the belt behind it and
//! looks ahead for a matching receiver (exit) within range. Items enter the
//! receiver's queue with the in-game time at which they arrive, and the
//! receiver ejects them once that time has passed. The link is cached and
//! dropped whenever an underground belt within 9 tiles is added or removed.

use crate::building::Variant;
use crate::entity::{EntityId, EntityManager, UNDERGROUND_BELT_MAX_TILES_BY_TIER, UndergroundMode};
use crate::geometry::{Direction, Rotation, TileRect, TileVec};
use crate::map::{BaseMap, Layer};
use crate::world::World;

/// The stale-area margin of the underground belt system: the longest tunnel
/// (`undergroundBeltMaxTilesByTier` of the last tier).
pub const UNDERGROUND_STALE_TILES_AROUND: i32 =
    UNDERGROUND_BELT_MAX_TILES_BY_TIER[UNDERGROUND_BELT_MAX_TILES_BY_TIER.len() - 1];

/// `enumUndergroundBeltVariantToTier`.
pub fn variant_tier(variant: Variant) -> u8 {
    if variant == Variant::Tier2 { 1 } else { 0 }
}

/// `MetaUndergroundBeltBuilding.computeOptimalDirectionAndRotationVariantAtTile`:
/// becomes a receiver facing back at an unpaired sender ahead (opposite
/// rotation), or a sender in front of a receiver ahead (same rotation).
pub fn underground_optimal_direction(
    map: &BaseMap,
    entities: &EntityManager,
    tile: TileVec,
    rotation: Rotation,
    variant: Variant,
) -> (Rotation, u8) {
    let search_vector = rotation.to_direction().to_vector();
    let tier = variant_tier(variant);
    let target_rotation = rotation.plus(Rotation::R180);
    let target_sender_rotation = rotation;
    let mut tile = tile;
    for _ in 1..=UNDERGROUND_BELT_MAX_TILES_BY_TIER[tier as usize] {
        tile = tile + search_vector;
        let Some(id) = map.layer_content_xy(tile.x, tile.y, Layer::Regular) else {
            continue;
        };
        let contents = entities
            .get(id)
            .expect("map references unregistered entity");
        let Some(ub) = &contents.underground_belt else {
            continue;
        };
        if ub.tier != tier {
            continue;
        }
        let r = contents.static_map.rotation;
        if r == target_rotation {
            if ub.mode != UndergroundMode::Sender {
                break;
            }
            return (target_rotation, 1);
        } else if r == target_sender_rotation {
            if ub.mode == UndergroundMode::Receiver {
                return (rotation, 0);
            }
            break;
        }
    }
    (rotation, 0)
}

impl World {
    /// The underground belt system's entity-signal checker.
    pub(crate) fn underground_on_entity_signal(&mut self, entity: &crate::entity::Entity) {
        self.underground_stale_area.on_entity_signal(
            entity,
            entity.underground_belt.is_some(),
            UNDERGROUND_STALE_TILES_AROUND,
        );
    }

    /// `UndergroundBeltSystem.recomputeArea(area)`: forgets the links of
    /// every underground belt in the area.
    fn underground_recompute_area(&mut self, area: TileRect) {
        for x in area.x..area.right() {
            for y in area.y..area.bottom() {
                for id in self.map.layers_contents_multiple_xy(x, y) {
                    if let Some(ub) = self
                        .entities
                        .get_mut(id)
                        .and_then(|e| e.underground_belt.as_mut())
                    {
                        ub.cached_linked_entity = None;
                    }
                }
            }
        }
    }

    /// `UndergroundBeltSystem.update()`.
    pub(crate) fn underground_update(&mut self) {
        if let Some(area) = self.underground_stale_area.take() {
            self.underground_recompute_area(area);
        }
        let now = self.time.now();
        // Entities only come and go through placement and removal, never
        // during an update, so the list holds still.
        for i in 0..self
            .entities
            .with(crate::entity::Component::UndergroundBelt)
            .len()
        {
            let id = self
                .entities
                .with(crate::entity::Component::UndergroundBelt)[i];
            let mode = self
                .entities
                .get(id)
                .expect("listed")
                .underground_belt
                .as_ref()
                .expect("listed")
                .mode;
            match mode {
                UndergroundMode::Sender => self.underground_handle_sender(id),
                UndergroundMode::Receiver => self.underground_handle_receiver(id, now),
            }
        }
    }

    /// `findReceiverForSender(entity)`.
    fn underground_find_receiver_for_sender(&self, id: EntityId) -> (Option<EntityId>, i32) {
        let entity = self.entities.get(id).expect("listed");
        let static_comp = &entity.static_map;
        let tier = entity.underground_belt.as_ref().expect("listed").tier;
        let search_direction = static_comp.local_direction_to_world(Direction::Top);
        let search_vector = search_direction.to_vector();
        let target_rotation = search_direction.to_angle();
        let mut current = static_comp.origin;
        for search_offset in 0..UNDERGROUND_BELT_MAX_TILES_BY_TIER[tier as usize] {
            current = current + search_vector;
            let Some(rid) = self
                .map
                .layer_content_xy(current.x, current.y, Layer::Regular)
            else {
                continue;
            };
            let receiver = self
                .entities
                .get(rid)
                .expect("map references unregistered entity");
            let Some(rub) = &receiver.underground_belt else {
                continue;
            };
            if rub.tier != tier {
                continue;
            }
            if receiver.static_map.rotation != target_rotation {
                continue;
            }
            if rub.mode != UndergroundMode::Receiver {
                break;
            }
            return (Some(rid), search_offset);
        }
        (None, 0)
    }

    /// `handleSender(entity)`.
    fn underground_handle_sender(&mut self, id: EntityId) {
        let cached = self
            .entities
            .get(id)
            .expect("listed")
            .underground_belt
            .as_ref()
            .expect("listed")
            .cached_linked_entity;
        let (receiver, distance) = match cached {
            Some(c) => c,
            None => {
                let c = self.underground_find_receiver_for_sender(id);
                self.entities
                    .get_mut(id)
                    .expect("listed")
                    .underground_belt
                    .as_mut()
                    .expect("listed")
                    .cached_linked_entity = Some(c);
                c
            }
        };
        let Some(receiver) = receiver else {
            return;
        };
        let pending = self
            .entities
            .get(id)
            .expect("listed")
            .underground_belt
            .as_ref()
            .expect("listed")
            .pending_items
            .clone();
        if let Some(&(item, _)) = pending.first() {
            assert!(pending.len() == 1, "more than 1 pending");
            let speed = self.improvements.underground_belt_base_speed();
            let now = self.time.now();
            let accepted = self
                .entities
                .get_mut(receiver)
                .expect("stale tunnel link")
                .underground_belt
                .as_mut()
                .expect("tunnel link to a non-tunnel")
                .try_accept_tunneled_item(item, distance, speed, now);
            if accepted {
                // fastArrayDelete(pendingItems, 0) on a one-element array.
                self.entities
                    .get_mut(id)
                    .expect("listed")
                    .underground_belt
                    .as_mut()
                    .expect("listed")
                    .pending_items
                    .remove(0);
            }
        }
    }

    /// `handleReceiver(entity, now)`.
    fn underground_handle_receiver(&mut self, id: EntityId, now: f64) {
        let crate::entity::PartsMut {
            entity,
            item_ejector,
            ..
        } = self.entities.parts_mut(id).expect("listed");
        let ub = entity.underground_belt.as_mut().expect("listed");
        let Some(&(item, time)) = ub.pending_items.first() else {
            return;
        };
        if now > time {
            let ejector = item_ejector.expect("receiver has an ejector");
            if let Some(slot) = ejector.first_free_slot() {
                if ejector.try_eject(slot, item) {
                    ub.pending_items.remove(0);
                }
            }
        }
    }

    /// `UndergroundBeltSystem.onEntityManuallyPlaced(entity)` (tunnel smart
    /// placement, on by default): placing a receiver behind a matching
    /// sender removes the straight belts between them, and removes
    /// sender/receiver pairs of the same tier nested in between.
    pub(crate) fn underground_on_entity_manually_placed(&mut self, id: EntityId) {
        if !self.enable_tunnel_smartplace {
            return;
        }
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        let Some(ub) = &entity.underground_belt else {
            return;
        };
        if ub.mode != UndergroundMode::Receiver {
            return;
        }
        let tier = ub.tier;
        let layer = entity.layer;
        let tile = entity.static_map.origin;
        let direction = entity.static_map.rotation.to_direction();
        let offset = direction.inverted().to_vector();
        let range = UNDERGROUND_BELT_MAX_TILES_BY_TIER[tier as usize];

        let content = |w: &World, pos: TileVec| w.map.layer_content_xy(pos.x, pos.y, layer);

        let mut matching_entrance_range = None;
        let mut current = tile;
        for i in 0..range {
            current = current + offset;
            let Some(cid) = content(self, current) else {
                continue;
            };
            let c = self
                .entities
                .get(cid)
                .expect("map references unregistered entity");
            if let Some(cub) = &c.underground_belt {
                if cub.tier == tier
                    && cub.mode == UndergroundMode::Sender
                    && c.static_map.rotation.to_direction() == direction
                {
                    matching_entrance_range = Some(i);
                }
            }
        }
        let Some(entrance_range) = matching_entrance_range else {
            return;
        };

        let mut current = tile;
        let mut all_belts_match = true;
        for _ in 0..entrance_range {
            current = current + offset;
            let Some(cid) = content(self, current) else {
                all_belts_match = false;
                break;
            };
            let c = self
                .entities
                .get(cid)
                .expect("map references unregistered entity");
            let Some(belt) = &c.belt else {
                all_belts_match = false;
                break;
            };
            if belt.direction != Direction::Top || c.static_map.rotation.to_direction() != direction
            {
                all_belts_match = false;
                break;
            }
        }

        let mut current = tile;
        if all_belts_match {
            for _ in 0..entrance_range {
                current = current + offset;
                let cid = content(self, current).expect("Invalid smart underground belt logic");
                self.try_delete_building(cid);
            }
        }

        let mut current = tile + offset;
        for _ in 0..entrance_range.saturating_sub(1) {
            let pos_before = current;
            current = current + offset;
            let (Some(before), Some(after)) = (content(self, pos_before), content(self, current))
            else {
                continue;
            };
            let eb = self.entities.get(before).expect("registered");
            let ea = self.entities.get(after).expect("registered");
            let (Some(ub_before), Some(ub_after)) = (&eb.underground_belt, &ea.underground_belt)
            else {
                continue;
            };
            if ub_before.tier != ub_after.tier || ub_before.tier != tier {
                continue;
            }
            if ub_before.mode != UndergroundMode::Sender
                || ub_after.mode != UndergroundMode::Receiver
            {
                continue;
            }
            if eb.static_map.rotation.to_direction() != direction
                || ea.static_map.rotation.to_direction() != direction
            {
                continue;
            }
            self.try_delete_building(before);
            self.try_delete_building(after);
        }
    }
}
