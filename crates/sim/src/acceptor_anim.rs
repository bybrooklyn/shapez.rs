//! `ItemAcceptorComponent.itemConsumptionAnimations` and
//! `ItemAcceptorSystem.update`: an item handed to a building keeps sliding
//! half a tile into it, so it doesn't pop off the belt. Render state only
//! (upstream doesn't save it); kept beside the entities so the components
//! stay plain data.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::belt::ITEM_SPACING_ON_BELTS;
use crate::entity::{EntityId, UidIndex};
use crate::geometry::Direction;
use crate::inline_vec::{Blank, InlineVec};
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
    /// The animation clock ([`AcceptorAnimations::clock`]) at which its
    /// progress was 0.
    pub started: f64,
}

impl Blank for ConsumptionAnimation {
    const BLANK: ConsumptionAnimation = ConsumptionAnimation {
        item: Item::Boolean(false),
        slot_index: 0,
        direction: Direction::Top,
        started: 0.0,
    };
}

/// One building's animations, in upstream's order: the first few in
/// place, any more after them.
#[derive(Debug, Clone, Default)]
struct AnimList {
    first: InlineVec<ConsumptionAnimation, 4>,
    more: Vec<ConsumptionAnimation>,
}

impl AnimList {
    fn len(&self) -> usize {
        self.first.len() + self.more.len()
    }

    fn get(&self, i: usize) -> &ConsumptionAnimation {
        match self.first.get(i) {
            Some(a) => a,
            None => &self.more[i - self.first.len()],
        }
    }

    fn push(&mut self, anim: ConsumptionAnimation) {
        if self.more.is_empty() && self.first.len() < 4 {
            self.first.push(anim);
        } else {
            self.more.push(anim);
        }
    }

    /// `Vec::swap_remove` over the whole list.
    fn swap_remove(&mut self, i: usize) {
        let last = if self.more.is_empty() {
            self.first.remove(self.first.len() - 1)
        } else {
            self.more.pop().expect("not empty")
        };
        if i < self.len() {
            match self.first.get_mut(i) {
                Some(a) => *a = last,
                None => {
                    let n = self.first.len();
                    self.more[i - n] = last;
                }
            }
        }
    }

    fn iter(&self) -> impl Iterator<Item = &ConsumptionAnimation> {
        self.first.iter().chain(&self.more)
    }

    fn clear(&mut self) {
        self.first.clear();
        self.more.clear();
    }
}

impl ConsumptionAnimation {
    /// `animProgress`, 0..=1, at animation clock `clock`.
    pub fn anim_progress(&self, clock: f64) -> f64 {
        clock - self.started
    }
}

/// Every acceptor's animations, by entity, plus the ticks the overview
/// held back.
///
/// Upstream adds each tick's progress to every animation. Every animation
/// moves at the same rate, so here one clock moves instead and each
/// animation keeps the clock time it started at; the update then only
/// visits the buildings whose oldest animation ran out, found in a heap
/// ordered by start time.
#[derive(Debug, Clone, Default)]
pub struct AcceptorAnimations {
    /// Each building's list, found by uid (lists are kept for reuse once a
    /// building has had one).
    lists: Vec<AnimList>,
    list_of: UidIndex,
    /// Lists freed by removed buildings.
    free: Vec<u32>,
    /// `accumulatedTicksWhileInMapOverview`.
    pub accumulated_ticks_in_overview: u32,
    /// The progress every animation has made since the game started.
    pub clock: f64,
    /// Each animation's start, with its building, earliest first.
    starts: BinaryHeap<Reverse<Start>>,
}

/// An animation's start clock and building, ordered by start.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Start(f64, EntityId);

impl Eq for Start {}

impl PartialOrd for Start {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Start {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0).then(self.1.cmp(&other.1))
    }
}

impl AcceptorAnimations {
    /// The building's animations with their progress now.
    pub fn of(&self, id: EntityId) -> impl Iterator<Item = (f64, &ConsumptionAnimation)> {
        let clock = self.clock;
        self.list_of
            .get(id)
            .map(|l| &self.lists[l as usize])
            .into_iter()
            .flat_map(AnimList::iter)
            .map(move |a| (a.anim_progress(clock), a))
    }

    /// The buildings that have had an animation (some may have none now).
    pub fn buildings(&self) -> Vec<EntityId> {
        self.list_of.uids()
    }

    /// A removed building takes its component, and its animations.
    pub(crate) fn remove(&mut self, id: EntityId) {
        if let Some(l) = self.list_of.remove(id) {
            self.lists[l as usize].clear();
            self.free.push(l);
        }
    }

    fn list_mut(&mut self, id: EntityId) -> &mut AnimList {
        let l = match self.list_of.get(id) {
            Some(l) => l,
            None => {
                let l = match self.free.pop() {
                    Some(l) => l,
                    None => {
                        self.lists.push(AnimList::default());
                        self.lists.len() as u32 - 1
                    }
                };
                self.list_of.insert(id, l);
                l
            }
        };
        &mut self.lists[l as usize]
    }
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
        let anims = &mut self.acceptor_animations;
        let started = anims.clock - (remaining_progress * 2.0).min(1.0);
        anims.list_mut(target).push(ConsumptionAnimation {
            item,
            slot_index,
            direction,
            started,
        });
        anims.starts.push(Reverse(Start(started, target)));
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
        anims.clock += progress;
        let clock = anims.clock;
        // The buildings with an animation past its end: upstream's loop over
        // their list, which leaves every other list as it was.
        while let Some(&Reverse(Start(started, id))) = anims.starts.peek() {
            if clock - started <= 1.0 {
                break;
            }
            anims.starts.pop();
            // A removed building's list went with it.
            let Some(l) = anims.list_of.get(id) else {
                continue;
            };
            let list = &mut anims.lists[l as usize];
            // `fastArrayDelete`: the last entry takes the finished one's place.
            let mut i = 0;
            while i < list.len() {
                if list.get(i).anim_progress(clock) > 1.0 {
                    list.swap_remove(i);
                } else {
                    i += 1;
                }
            }
            // An emptied list stays, to be reused by the building's next
            // animation (upstream drops the property; nothing reads it).
        }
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
        let progress = |w: &World| w.acceptor_animations.of(id).next().unwrap().0;
        assert!((progress(&world) - step).abs() < 1e-12);

        world.map_overview_active = true;
        world.acceptor_update();
        world.acceptor_update();
        assert!((progress(&world) - step).abs() < 1e-12);
        world.map_overview_active = false;
        world.acceptor_update();
        assert!((progress(&world) - 4.0 * step).abs() < 1e-12);

        while world.acceptor_animations.of(id).next().is_some() {
            world.acceptor_update();
        }
        world.simplified_belts = true;
        world.on_item_accepted(id, 0, Direction::Bottom, item, 0.0);
        assert!(world.acceptor_animations.of(id).next().is_none());
    }
}
