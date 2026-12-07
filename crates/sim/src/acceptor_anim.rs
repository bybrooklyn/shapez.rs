//! `ItemAcceptorComponent.itemConsumptionAnimations` and
//! `ItemAcceptorSystem.update`: an item handed to a building keeps sliding
//! half a tile into it, so it doesn't pop off the belt. Render state only
//! (upstream doesn't save it); kept beside the entities so the components
//! stay plain data.

use std::collections::HashMap;

use crate::belt::ITEM_SPACING_ON_BELTS;
use crate::entity::EntityId;
use crate::geometry::Direction;
use crate::item::Item;
use crate::world::World;

/// One entry of `itemConsumptionAnimations`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConsumptionAnimation {
    pub item: Item,
    pub slot_index: usize,
    /// Upstream passes the acceptor slot's local direction from an ejector
    /// and the inverted local ejecting direction from a belt (the same).
    pub direction: Direction,
    pub anim_progress: f64,
}

/// Every acceptor's animations, by entity, plus the ticks the overview
/// held back.
#[derive(Debug, Clone, Default)]
pub struct AcceptorAnimations {
    pub by_entity: HashMap<EntityId, Vec<ConsumptionAnimation>, crate::entity::BuildUidHasher>,
    /// `accumulatedTicksWhileInMapOverview`.
    pub accumulated_ticks_in_overview: u32,
}

impl World {
    /// `onItemAccepted(slotIndex, direction, item, remainingProgress)`,
    /// unless belts are simplified.
    pub(crate) fn on_item_accepted(
        &mut self,
        target: EntityId,
        slot_index: usize,
        direction: Direction,
        item: Item,
        remaining_progress: f64,
    ) {
        if self.simplified_belts {
            return;
        }
        self.acceptor_animations
            .by_entity
            .entry(target)
            .or_default()
            .push(ConsumptionAnimation {
                item,
                slot_index,
                direction,
                anim_progress: (remaining_progress * 2.0).min(1.0),
            });
    }

    /// `ItemAcceptorSystem.update()`: runs before the belts.
    pub(crate) fn acceptor_update(&mut self) {
        if self.simplified_belts {
            return;
        }
        let anims = &mut self.acceptor_animations;
        if self.map_overview_active {
            anims.accumulated_ticks_in_overview += 1;
            return;
        }
        let ticks = 1 + anims.accumulated_ticks_in_overview;
        // `* 2` because it's only half a tile.
        let progress = self.tickrate.delta_seconds
            * 2.0
            * self.improvements.belt_base_speed()
            * ITEM_SPACING_ON_BELTS
            * ticks as f64;
        anims.accumulated_ticks_in_overview = 0;
        let entities = &self.entities;
        anims.by_entity.retain(|&id, list| {
            // A removed building takes its component, and its animations.
            if entities.get(id).is_none() {
                return false;
            }
            // `fastArrayDelete`: the last entry takes the finished one's place.
            let mut i = 0;
            while i < list.len() {
                list[i].anim_progress += progress;
                if list[i].anim_progress > 1.0 {
                    list.swap_remove(i);
                } else {
                    i += 1;
                }
            }
            !list.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub_goals::Improvements;

    #[test]
    fn animations_run_half_a_tile_at_belt_speed_and_wait_in_the_overview() {
        let mut world = World::new_game(1, 60.0, Improvements::default());
        let id = world.entities.iter().next().expect("the hub").uid;
        let item = Item::Shape(crate::shape::Shape::parse("CuCuCuCu").unwrap());
        world.on_item_accepted(id, 0, Direction::Bottom, item, 0.0);
        let step = world.tickrate.delta_seconds * 2.0 * world.improvements.belt_base_speed() * 0.63;
        world.acceptor_update();
        let anim = world.acceptor_animations.by_entity[&id][0];
        assert!((anim.anim_progress - step).abs() < 1e-12);

        world.map_overview_active = true;
        world.acceptor_update();
        world.acceptor_update();
        assert!((world.acceptor_animations.by_entity[&id][0].anim_progress - step).abs() < 1e-12);
        world.map_overview_active = false;
        world.acceptor_update();
        let anim = world.acceptor_animations.by_entity[&id][0];
        assert!((anim.anim_progress - 4.0 * step).abs() < 1e-12);

        while world.acceptor_animations.by_entity.contains_key(&id) {
            world.acceptor_update();
        }
        world.simplified_belts = true;
        world.on_item_accepted(id, 0, Direction::Bottom, item, 0.0);
        assert!(world.acceptor_animations.by_entity.is_empty());
    }
}
