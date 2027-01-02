//! Conveyor belts: belt paths and the belt system — the reference
//! implementation.
//!
//! This is a deliberately literal port of upstream `belt_path.js` (`BeltPath`)
//! and `systems/belt.js` (`BeltSystem`): same data layout (items as
//! `[nextDistance, item]` pairs ordered from the path's start to its end,
//! `spacingToFirstItem`, `totalLength`, `numCompressedItemsAfterFirstItem`),
//! same floating point operations in the same order, same quirks. It is the
//! correctness baseline (SPEC §12); optimized transport must reproduce it.
//!
//! Notes on fidelity:
//! - A path's acceptor is bound when the path changes (`onPathChanged`) and is
//!   *not* re-validated per tick, exactly like upstream's closure. The binding
//!   records the target entity; a belt target resolves its path at call time
//!   (upstream reads `targetBeltComp.assignedPath` inside the closure).
//! - A closed loop is one path whose acceptor is the path itself: upstream's
//!   `update()` then calls `tryAcceptItem` on the very array it is iterating
//!   (an `unshift` that shifts indices before the following `pop`). That is
//!   reproduced by operating on the path being updated in place.
//! - `worldBounds` (draw culling) and the item drawing caches are render state
//!   and live outside the simulation.
//! - Pass-over targets: item processors, underground belts and storage.
//!   Filters arrive with the filter building.

use crate::building::{BELT_VARIANT_TO_DIRECTION, MetaBuilding, Variant, code_from_building_data};
use std::collections::VecDeque;

use crate::entity::{Entity, EntityId, EntityManager, PathId};
use crate::geometry::{Direction, TileRect, TileVec, Vec2};
use crate::item::{Item, ItemType};
use crate::map::{BaseMap, Layer};
use crate::world::World;

/// `globalConfig.itemSpacingOnBelts`.
pub const ITEM_SPACING_ON_BELTS: f64 = 0.63;

pub use crate::hub_goals::BELT_SPEED_ITEMS_PER_SECOND;

/// What a path hands its last item to (`boundAcceptor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundAcceptor {
    /// No acceptor: items stop at the end of the path.
    None,
    /// Another belt (possibly of this very path, for loops).
    Belt { target: EntityId },
    /// A building's item acceptor slot (item processor, underground belt or
    /// storage), passed over with `World::pass_over_to_building`.
    Building {
        target: EntityId,
        slot_index: usize,
        filter: Option<ItemType>,
        /// `matchingDirection`, for the consumption animation.
        direction: Direction,
    },
}

impl BoundAcceptor {
    /// The entity the acceptor was bound to.
    pub fn target(&self) -> Option<EntityId> {
        match *self {
            BoundAcceptor::None => None,
            BoundAcceptor::Belt { target } | BoundAcceptor::Building { target, .. } => Some(target),
        }
    }
}

/// A chain of belts moving items as one unit (`BeltPath`).
#[derive(Debug, Clone, PartialEq)]
pub struct BeltPath {
    /// Belt entities from start to end.
    pub entity_path: Vec<EntityId>,
    /// `[nextDistance, item]`: the first entry is nearest the path's start;
    /// `nextDistance` is the gap to the next item (or, for the last item, to
    /// the end of the path).
    pub items: VecDeque<(f64, Item)>,
    /// Distance from the path's start to the first item.
    pub spacing_to_first_item: f64,
    pub total_length: f64,
    pub num_compressed_items_after_first_item: i64,
    pub bound_acceptor: BoundAcceptor,
}

/// `BeltPath.tryAcceptItem` on a path's items and its spacing to the first.
fn accept_into(
    items: &mut VecDeque<(f64, Item)>,
    spacing_to_first_item: &mut f64,
    item: Item,
    belt_progress_per_tick: f64,
) -> bool {
    if *spacing_to_first_item >= ITEM_SPACING_ON_BELTS {
        let max_progress = js_max(0.0, *spacing_to_first_item - ITEM_SPACING_ON_BELTS);
        let initial_progress = js_min(max_progress, belt_progress_per_tick);
        items.push_front((*spacing_to_first_item - initial_progress, item));
        *spacing_to_first_item = initial_progress;
        return true;
    }
    false
}

/// Computes the belt length of every entity in `ids`.
fn belt_length(entities: &EntityManager, id: EntityId) -> f64 {
    entities.belt(id).effective_length_tiles()
}

/// `computeAcceptingEntityAndSlot()` for a path whose last belt is `last`.
fn compute_accepting_entity_and_slot(
    map: &BaseMap,
    entities: &EntityManager,
    last: EntityId,
) -> BoundAcceptor {
    let last_entity = entities.get(last).expect("path end is not registered");
    let last_static = &last_entity.static_map;
    let last_belt = last_entity.belt.as_ref().expect("path end is not a belt");

    let eject_slot_ws_tile = last_static.local_tile_to_world(TileVec::new(0, 0));
    let eject_slot_ws_direction = last_static.local_direction_to_world(last_belt.direction);
    let eject_slot_target_ws_tile = eject_slot_ws_tile + eject_slot_ws_direction.to_vector();

    let Some(target_id) = map.layer_content_xy(
        eject_slot_target_ws_tile.x,
        eject_slot_target_ws_tile.y,
        Layer::Regular,
    ) else {
        return BoundAcceptor::None;
    };
    let target = entities
        .get(target_id)
        .expect("map references unregistered entity");
    let target_static = &target.static_map;

    if target.belt.is_some() {
        let belt_accepting_direction = target_static.local_direction_to_world(Direction::Top);
        if eject_slot_ws_direction == belt_accepting_direction {
            return BoundAcceptor::Belt { target: target_id };
        }
    }

    let Some(acceptor) = &target.item_acceptor else {
        return BoundAcceptor::None;
    };
    let ejecting_direction = target_static.world_direction_to_local(eject_slot_ws_direction);
    let Some(slot_index) = acceptor.find_matching_slot(
        target_static.world_to_local_tile(eject_slot_target_ws_tile),
        ejecting_direction,
    ) else {
        return BoundAcceptor::None;
    };

    // computePassOverFunctionWithoutBelts: ItemProcessor, UndergroundBelt,
    // Storage, Filter (in that order). The components can't change without
    // this binding being recomputed, so the dispatch happens at call time.
    if World::has_pass_over(entities, target_id) {
        return BoundAcceptor::Building {
            target: target_id,
            slot_index,
            filter: acceptor.slots[slot_index].filter,
            direction: ejecting_direction.inverted(),
        };
    }
    BoundAcceptor::None
}

impl BeltPath {
    /// `new BeltPath(root, entityPath)` minus the `assignedPath` write-back,
    /// which the caller does once the path has an id (see
    /// [`World::belt_create_path`]).
    fn new_unassigned(
        entity_path: Vec<EntityId>,
        map: &BaseMap,
        entities: &EntityManager,
    ) -> BeltPath {
        assert!(!entity_path.is_empty(), "invalid entity path");
        let mut path = BeltPath {
            entity_path,
            items: VecDeque::new(),
            spacing_to_first_item: 0.0,
            total_length: 0.0,
            num_compressed_items_after_first_item: 0,
            bound_acceptor: BoundAcceptor::None,
        };
        // init(computeSpacing = true)
        path.on_path_changed(map, entities);
        path.total_length = path.compute_total_length(entities);
        path.spacing_to_first_item = path.total_length;
        path
    }

    /// `clearAllItems()`.
    pub fn clear_all_items(&mut self) {
        self.items.clear();
        self.spacing_to_first_item = self.total_length;
        self.num_compressed_items_after_first_item = 0;
    }

    /// `canAcceptItem()`.
    pub fn can_accept_item(&self) -> bool {
        self.spacing_to_first_item >= ITEM_SPACING_ON_BELTS
    }

    /// `tryAcceptItem(item)`. `belt_progress_per_tick` is
    /// `beltBaseSpeed * deltaSeconds * itemSpacingOnBelts`.
    pub fn try_accept_item(&mut self, item: Item, belt_progress_per_tick: f64) -> bool {
        accept_into(
            &mut self.items,
            &mut self.spacing_to_first_item,
            item,
            belt_progress_per_tick,
        )
    }

    /// `onPathChanged()` / `onSurroundingsChanged()`.
    pub fn on_path_changed(&mut self, map: &BaseMap, entities: &EntityManager) {
        let last = *self.entity_path.last().expect("empty belt path");
        self.bound_acceptor = compute_accepting_entity_and_slot(map, entities, last);
        self.num_compressed_items_after_first_item = 0;
    }

    /// `isStartEntity(entity)`.
    pub fn is_start_entity(&self, entity: EntityId) -> bool {
        self.entity_path.first() == Some(&entity)
    }

    /// `isEndEntity(entity)`.
    pub fn is_end_entity(&self, entity: EntityId) -> bool {
        self.entity_path.last() == Some(&entity)
    }

    /// `computeTotalLength()`.
    pub fn compute_total_length(&self, entities: &EntityManager) -> f64 {
        let mut length = 0.0;
        for &id in &self.entity_path {
            length += belt_length(entities, id);
        }
        length
    }

    /// `extendOnEnd(entity)`.
    fn extend_on_end(
        &mut self,
        self_id: PathId,
        entity: EntityId,
        map: &BaseMap,
        entities: &mut EntityManager,
    ) {
        self.entity_path.push(entity);
        self.on_path_changed(map, entities);

        let additional_length = belt_length(entities, entity);
        self.total_length += additional_length;

        if self.items.is_empty() {
            self.spacing_to_first_item = self.total_length;
        } else {
            let last = self.items.len() - 1;
            self.items[last].0 += additional_length;
        }
        entities.belt_mut(entity).assigned_path = Some(self_id);
    }

    /// `extendOnBeginning(entity)`.
    fn extend_on_beginning(
        &mut self,
        self_id: PathId,
        entity: EntityId,
        map: &BaseMap,
        entities: &mut EntityManager,
    ) {
        let length = belt_length(entities, entity);
        self.total_length += length;
        self.spacing_to_first_item += length;
        entities.belt_mut(entity).assigned_path = Some(self_id);
        self.entity_path.insert(0, entity);
        self.on_path_changed(map, entities);
    }

    /// `deleteEntityOnEnd(entity)`. `entity_length` is the removed belt's
    /// effective length (the entity may already be unregistered).
    fn delete_entity_on_end(
        &mut self,
        entity: EntityId,
        entity_length: f64,
        map: &BaseMap,
        entities: &EntityManager,
    ) {
        assert!(self.is_end_entity(entity), "Not actually the last entity");
        self.total_length -= entity_length;
        self.entity_path.pop();
        self.on_path_changed(map, entities);

        if self.items.is_empty() {
            self.spacing_to_first_item = self.total_length;
            return;
        }
        let mut item_offset = self.spacing_to_first_item;
        let mut last_item_offset = item_offset;
        let mut i = 0usize;
        while i < self.items.len() {
            if item_offset >= self.total_length {
                self.items.remove(i);
                continue;
            }
            last_item_offset = item_offset;
            item_offset += self.items[i].0;
            i += 1;
        }
        if !self.items.is_empty() {
            let last_distance = self.total_length - last_item_offset;
            assert!(
                last_distance >= 0.0,
                "Last item distance mismatch: {last_distance}"
            );
            let last = self.items.len() - 1;
            self.items[last].0 = last_distance;
        } else {
            self.spacing_to_first_item = self.total_length;
        }
    }

    /// `deleteEntityOnStart(entity)`.
    fn delete_entity_on_start(
        &mut self,
        entity: EntityId,
        belt_length: f64,
        map: &BaseMap,
        entities: &EntityManager,
    ) {
        assert!(
            self.is_start_entity(entity),
            "Not actually the start entity"
        );
        self.total_length -= belt_length;
        self.entity_path.remove(0);
        self.on_path_changed(map, entities);

        if self.items.is_empty() {
            self.spacing_to_first_item = self.total_length;
            return;
        }
        if self.spacing_to_first_item >= belt_length {
            self.spacing_to_first_item -= belt_length;
            return;
        }
        // Drop the items on the removed belt (upstream: splice + `i -= 1` in a
        // loop that stops at the first kept item, so always index 0).
        let mut item_offset = self.spacing_to_first_item;
        while !self.items.is_empty() && item_offset <= belt_length {
            let (distance, _) = self.items.pop_front().expect("not empty");
            item_offset += distance;
        }
        if !self.items.is_empty() {
            self.spacing_to_first_item = item_offset - belt_length;
            assert!(
                self.spacing_to_first_item >= 0.0,
                "Invalid spacing after delete on start"
            );
        } else {
            self.spacing_to_first_item = self.total_length;
        }
    }

    /// `extendByPath(otherPath)`: appends `other`'s belts and items. The
    /// caller removes `other` from the system.
    fn extend_by_path(
        &mut self,
        self_id: PathId,
        other: &BeltPath,
        map: &BaseMap,
        entities: &mut EntityManager,
    ) {
        let old_length = self.total_length;
        for &id in &other.entity_path {
            self.entity_path.push(id);
            let belt = entities.belt_mut(id);
            belt.assigned_path = Some(self_id);
            self.total_length += belt.effective_length_tiles();
        }
        if let Some(last) = self.items.back_mut() {
            last.0 += other.spacing_to_first_item;
        } else {
            self.spacing_to_first_item = old_length + other.spacing_to_first_item;
        }
        for &(distance, item) in &other.items {
            self.items.push_back((distance, item));
        }
        self.on_path_changed(map, entities);
    }

    /// `computePositionFromProgress(progress)`: world tile-space position of
    /// a point `progress` tiles along the path.
    pub fn compute_position_from_progress(&self, entities: &EntityManager, progress: f64) -> Vec2 {
        let mut current_length = 0.0;
        for (i, &id) in self.entity_path.iter().enumerate() {
            let entity = entities.get(id).expect("path entity not registered");
            let belt = entity.belt.as_ref().expect("path entity is not a belt");
            let local_length = belt.effective_length_tiles();
            if current_length + local_length >= progress || i == self.entity_path.len() - 1 {
                let local_progress = js_min(1.0, progress - current_length);
                let local_space = belt.transform_belt_to_local_space(local_progress);
                return entity.static_map.local_pos_to_world(local_space);
            }
            current_length += local_length;
        }
        unreachable!("invalid progress: {progress} (max: {})", self.total_length)
    }
}

/// `Math.min(a, b)` for the non-NaN values belts deal with.
fn js_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `Math.max(a, b)` for the non-NaN values belts deal with.
fn js_max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

/// The belt system's path storage (`BeltSystem.beltPaths`).
///
/// Paths live in a generational slab so that belts can refer to them by
/// [`PathId`]; `order` is upstream's `beltPaths` array, whose order
/// determines the update order and is maintained with the same push /
/// swap-remove operations. Generations make a stale id (upstream: a reference
/// to a detached path object) harmless instead of aliasing a newer path.
#[derive(Debug, Clone, Default)]
pub struct BeltSystem {
    slab: Vec<(u32, Option<BeltPath>)>,
    free: Vec<u32>,
    order: Vec<PathId>,
    /// Per slab entry: whether the path sleeps. A path sleeps when its
    /// update changed nothing because the processor it hands to refused
    /// the item (by its slot alone), or nothing takes from it: the next
    /// update would change nothing either, until the processor empties its
    /// inputs (it wakes the paths waiting on it, see
    /// [`ItemProcessor::waiting`](crate::item_processor::ItemProcessor::waiting))
    /// or the path itself changes (any mutable access wakes it). Skipping
    /// its updates changes nothing upstream would see.
    ///
    /// 0 for an awake path; a sleeping one holds a number no other sleep
    /// had, so that whoever saw the path asleep can tell later whether it
    /// has slept through since (see [`BeltSystem::sleep_of`]).
    asleep: Vec<u64>,
    /// The number of the last sleep begun.
    last_sleep: u64,
    /// The paths that went since the ejectors last looked up what is in
    /// front of them, and the `spacing_to_first_item` they went with.
    /// Until the next tick an ejector may still name such a path, and
    /// drawing one reads it (upstream's ejectors hold on to the path object).
    gone: Vec<(PathId, f64)>,
}

impl BeltSystem {
    pub fn new() -> BeltSystem {
        BeltSystem::default()
    }

    /// Path ids in upstream `beltPaths` order.
    pub fn path_ids(&self) -> &[PathId] {
        &self.order
    }

    /// Paths in upstream `beltPaths` order.
    pub fn paths(&self) -> impl Iterator<Item = &BeltPath> {
        self.order.iter().map(|id| self.get(*id))
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    fn slot(&self, id: PathId) -> &Option<BeltPath> {
        let (generation, slot) = &self.slab[id.index as usize];
        assert_eq!(*generation, id.generation, "stale belt path id");
        slot
    }

    fn slot_mut(&mut self, id: PathId) -> &mut Option<BeltPath> {
        let (generation, slot) = &mut self.slab[id.index as usize];
        assert_eq!(*generation, id.generation, "stale belt path id");
        slot
    }

    pub fn get(&self, id: PathId) -> &BeltPath {
        self.slot(id).as_ref().expect("belt path is checked out")
    }

    /// `slot.cachedBeltPath.spacingToFirstItem`, which drawing an ejector
    /// reads. After an edit and before the next tick that path may be gone:
    /// then this is what it was last.
    pub fn spacing_at_ejector(&self, cached: PathId) -> f64 {
        if self.exists(cached) {
            return self.get(cached).spacing_to_first_item;
        }
        let gone = self.gone.iter().rev().find(|(id, _)| *id == cached);
        gone.expect("the ejectors looked since this path went").1
    }

    /// Every ejector beside an edit has looked up its belt path again.
    pub(crate) fn forget_gone(&mut self) {
        self.gone.clear();
    }

    pub fn get_mut(&mut self, id: PathId) -> &mut BeltPath {
        self.wake(id);
        self.get_mut_quiet(id)
    }

    /// [`BeltSystem::get_mut`] without waking the path: for a change the
    /// caller makes only if it wakes the path itself.
    pub(crate) fn get_mut_quiet(&mut self, id: PathId) -> &mut BeltPath {
        self.slot_mut(id)
            .as_mut()
            .expect("belt path is checked out")
    }

    /// The path's next update can't be skipped.
    #[inline]
    pub fn wake(&mut self, id: PathId) {
        self.asleep[id.index as usize] = 0;
    }

    #[inline]
    fn is_asleep(&self, id: PathId) -> bool {
        self.asleep[id.index as usize] != 0
    }

    /// The number of the sleep path `id` is in, 0 if awake. While it stays
    /// the same, nothing has changed the path.
    #[inline]
    pub fn sleep_of(&self, id: PathId) -> u64 {
        self.asleep[id.index as usize]
    }

    fn put_to_sleep(&mut self, id: PathId) {
        self.last_sleep += 1;
        self.asleep[id.index as usize] = self.last_sleep;
    }

    /// Whether `id` names a live path (checked out or not).
    fn exists(&self, id: PathId) -> bool {
        self.slab
            .get(id.index as usize)
            .is_some_and(|(g, _)| *g == id.generation)
    }

    /// Reserves an id for a path that is not yet in `beltPaths`.
    fn alloc(&mut self) -> PathId {
        if let Some(index) = self.free.pop() {
            PathId {
                index,
                generation: self.slab[index as usize].0,
            }
        } else {
            self.slab.push((0, None));
            self.asleep.push(0);
            PathId {
                index: self.slab.len() as u32 - 1,
                generation: 0,
            }
        }
    }

    fn take(&mut self, id: PathId) -> BeltPath {
        self.wake(id);
        self.slot_mut(id).take().expect("belt path is checked out")
    }

    fn put(&mut self, id: PathId, path: BeltPath) {
        let slot = self.slot_mut(id);
        debug_assert!(slot.is_none());
        *slot = Some(path);
    }

    /// `fastArrayDeleteValue(this.beltPaths, path)` + retiring the id.
    fn delete(&mut self, id: PathId) {
        let index = self
            .order
            .iter()
            .position(|p| *p == id)
            .expect("path not in beltPaths");
        self.order.swap_remove(index);
        let spacing = self.get(id).spacing_to_first_item;
        self.gone.push((id, spacing));
        let entry = &mut self.slab[id.index as usize];
        entry.0 = entry.0.wrapping_add(1);
        entry.1 = None;
        self.asleep[id.index as usize] = 0;
        self.free.push(id.index);
    }
}

impl World {
    /// `beltBaseSpeed * deltaSeconds * itemSpacingOnBelts`: how far (in
    /// tiles) belt items travel per tick.
    pub fn belt_progress_per_tick(&self) -> f64 {
        self.improvements.belt_base_speed() * self.tickrate.delta_seconds * ITEM_SPACING_ON_BELTS
    }

    /// `new BeltPath(root, entities)`: builds the path, assigns it to its
    /// belts and returns its id (not yet pushed to `beltPaths`).
    fn belt_create_path(&mut self, entity_path: Vec<EntityId>) -> PathId {
        let path = BeltPath::new_unassigned(entity_path, &self.map, &self.entities);
        let id = self.belts.alloc();
        for &e in &path.entity_path {
            self.entities.belt_mut(e).assigned_path = Some(id);
        }
        self.belts.put(id, path);
        id
    }

    /// `BeltPath.fromSerialized(root, data)` + pushing it to `beltPaths`:
    /// a saved path with its items and spacing (`init(false)` keeps the
    /// saved spacing; the bound acceptor and length are recomputed).
    pub(crate) fn belt_restore_path(
        &mut self,
        entity_path: Vec<EntityId>,
        items: VecDeque<(f64, Item)>,
        spacing_to_first_item: f64,
    ) {
        let id = self.belt_create_path(entity_path);
        let path = self.belts.slot_mut(id).as_mut().expect("just created");
        path.items = items;
        path.spacing_to_first_item = spacing_to_first_item;
        self.belts.order.push(id);
    }

    /// `findFollowUpEntity(entity)`.
    pub fn belt_find_follow_up_entity(&self, entity: EntityId) -> Option<EntityId> {
        let e = self.entities.get(entity)?;
        let static_comp = &e.static_map;
        let belt = e.belt.as_ref()?;
        let follow_up_direction = static_comp.local_direction_to_world(belt.direction);
        let follow_up_tile = static_comp.origin + follow_up_direction.to_vector();
        let follow_up = self
            .map
            .layer_content_xy(follow_up_tile.x, follow_up_tile.y, e.layer)?;
        let f = self.entities.get(follow_up)?;
        if f.belt.is_some()
            && f.static_map.local_direction_to_world(Direction::Top) == follow_up_direction
        {
            return Some(follow_up);
        }
        None
    }

    /// `findSupplyingEntity(entity)`.
    pub fn belt_find_supplying_entity(&self, entity: EntityId) -> Option<EntityId> {
        let e = self.entities.get(entity)?;
        let static_comp = &e.static_map;
        let supply_direction = static_comp.local_direction_to_world(Direction::Bottom);
        let supply_tile = static_comp.origin + supply_direction.to_vector();
        let supply = self
            .map
            .layer_content_xy(supply_tile.x, supply_tile.y, e.layer)?;
        let s = self.entities.get(supply)?;
        let supply_belt = s.belt.as_ref()?;
        let other_direction = s
            .static_map
            .local_direction_to_world(supply_belt.direction.inverted());
        if other_direction == supply_direction {
            return Some(supply);
        }
        None
    }

    /// `addEntityToPaths(entity)`.
    pub(crate) fn belt_add_entity_to_paths(&mut self, entity: EntityId) {
        let from_entity = self.belt_find_supplying_entity(entity);
        let to_entity = self.belt_find_follow_up_entity(entity);

        if let Some(from_entity) = from_entity {
            let from_path = self
                .entities
                .belt(from_entity)
                .assigned_path
                .expect("supplier has no path");
            let mut path = self.belts.take(from_path);
            path.extend_on_end(from_path, entity, &self.map, &mut self.entities);
            self.belts.put(from_path, path);

            if let Some(to_entity) = to_entity {
                let to_path = self
                    .entities
                    .belt(to_entity)
                    .assigned_path
                    .expect("follow-up has no path");
                if from_path != to_path {
                    let other = self.belts.take(to_path);
                    let mut path = self.belts.take(from_path);
                    path.extend_by_path(from_path, &other, &self.map, &mut self.entities);
                    self.belts.put(from_path, path);
                    self.belts.put(to_path, other);
                    self.belts.delete(to_path);
                }
                // Otherwise this belt closed a loop: nothing more to do.
            }
        } else if let Some(to_entity) = to_entity {
            let to_path = self
                .entities
                .belt(to_entity)
                .assigned_path
                .expect("follow-up has no path");
            let mut path = self.belts.take(to_path);
            path.extend_on_beginning(to_path, entity, &self.map, &mut self.entities);
            self.belts.put(to_path, path);
        } else {
            let id = self.belt_create_path(vec![entity]);
            self.belts.order.push(id);
        }
    }

    /// `deleteEntityFromPath(path, entity)`. `entity` may already be
    /// unregistered (when called for a destroyed entity), so its belt length
    /// comes from the passed component.
    fn belt_delete_entity_from_path(
        &mut self,
        path_id: PathId,
        entity: EntityId,
        entity_length: f64,
    ) {
        if self.belts.get(path_id).entity_path.len() == 1 {
            self.belts.delete(path_id);
            return;
        }
        let mut path = self.belts.take(path_id);
        if path.is_start_entity(entity) {
            path.delete_entity_on_start(entity, entity_length, &self.map, &self.entities);
            self.belts.put(path_id, path);
        } else if path.is_end_entity(entity) {
            path.delete_entity_on_end(entity, entity_length, &self.map, &self.entities);
            self.belts.put(path_id, path);
        } else {
            // deleteEntityOnPathSplitIntoTwo(entity)
            if let Some(b) = self.entities.get_mut(entity).and_then(|e| e.belt.as_mut()) {
                b.assigned_path = None;
            }
            let index = path
                .entity_path
                .iter()
                .position(|e| *e == entity)
                .expect("Entity not contained for split");
            assert!(
                index != 0 && index != path.entity_path.len() - 1,
                "split at path end"
            );

            let mut first_path_length = 0.0;
            for &other in &path.entity_path[..index] {
                first_path_length += belt_length(&self.entities, other);
            }
            let second_path_start = first_path_length + entity_length;
            let second_entities: Vec<EntityId> = path.entity_path.split_off(index + 1);
            path.entity_path.pop();

            let second_id = self.belt_create_path(second_entities);
            let mut second = self.belts.take(second_id);

            let mut item_pos = path.spacing_to_first_item;
            let mut i = 0usize;
            while i < path.items.len() {
                let (distance_to_next, item) = path.items[i];
                if item_pos >= first_path_length {
                    path.items.remove(i);
                    if item_pos >= second_path_start {
                        second.items.push_back((distance_to_next, item));
                        if second.items.len() == 1 {
                            second.spacing_to_first_item = item_pos - second_path_start;
                        }
                    }
                    // else: the item was on the removed belt and is lost.
                    item_pos += distance_to_next;
                    continue;
                }
                let clamped = js_min(item_pos + distance_to_next, first_path_length) - item_pos;
                if clamped < distance_to_next {
                    path.items[i].0 = clamped;
                }
                item_pos += distance_to_next;
                i += 1;
            }

            path.total_length = first_path_length;
            if path.items.is_empty() {
                path.spacing_to_first_item = path.total_length;
            }
            path.on_path_changed(&self.map, &self.entities);
            second.on_path_changed(&self.map, &self.entities);

            self.belts.put(path_id, path);
            self.belts.put(second_id, second);
            self.belts.order.push(second_id);
        }
        if let Some(b) = self.entities.get_mut(entity).and_then(|e| e.belt.as_mut()) {
            b.assigned_path = None;
        }
    }

    /// `BeltSystem.onEntityAdded(entity)`.
    pub(crate) fn belt_on_entity_added(&mut self, entity: EntityId) {
        if !self.game_initialized {
            return;
        }
        if self.entities.get(entity).is_some_and(|e| e.belt.is_some()) {
            self.belt_add_entity_to_paths(entity);
        }
    }

    /// `BeltSystem.onEntityDestroyed(entity)`; `entity` is already unregistered.
    pub(crate) fn belt_on_entity_destroyed(&mut self, entity: &Entity) {
        if !self.game_initialized {
            return;
        }
        let Some(belt) = &entity.belt else {
            return;
        };
        let path = belt
            .assigned_path
            .expect("Entity has no belt path assigned");
        self.belt_delete_entity_from_path(path, entity.uid, belt.effective_length_tiles());
    }

    /// `updateSurroundingBeltPlacement(entity)`: re-orients belts around the
    /// entity's bounds and rebinds the acceptors of affected paths.
    pub(crate) fn belt_update_surrounding_placement(&mut self, original_rect: TileRect) {
        if !self.game_initialized {
            return;
        }
        let affected_area = original_rect.expanded_in_all_directions(1);
        let mut changed_paths: Vec<PathId> = Vec::new();

        for x in affected_area.x..affected_area.right() {
            for y in affected_area.y..affected_area.bottom() {
                if original_rect.contains_point(x, y) {
                    continue;
                }
                for target in self.map.layers_contents_multiple_xy(x, y) {
                    let Some(target_entity) = self.entities.get(target) else {
                        continue;
                    };
                    let Some(target_belt) = target_entity.belt else {
                        continue;
                    };
                    let target_static = target_entity.static_map;

                    let (rotation, rotation_variant) = MetaBuilding::Belt
                        .compute_optimal_direction_and_rotation_variant_at_tile(
                            &self.map,
                            &self.entities,
                            TileVec::new(x, y),
                            target_static.original_rotation,
                            Variant::Default,
                        );
                    let new_direction = BELT_VARIANT_TO_DIRECTION[rotation_variant as usize];

                    if !self.immutable_operation_running
                        && (target_static.rotation != rotation
                            || new_direction != target_belt.direction)
                    {
                        let original_path = target_belt.assigned_path.expect("belt has no path");
                        self.belt_delete_entity_from_path(
                            original_path,
                            target,
                            target_belt.effective_length_tiles(),
                        );
                        {
                            let e = self.entities.get_mut(target).expect("target vanished");
                            e.static_map.rotation = rotation;
                            MetaBuilding::Belt.update_variants(
                                crate::entity::PartsMut::entity_only(e),
                                rotation_variant,
                                Variant::Default,
                            );
                            e.static_map.code = code_from_building_data(
                                MetaBuilding::Belt,
                                Variant::Default,
                                rotation_variant,
                            );
                        }
                        self.map.building_changed(x, y);
                        // originalPath.onPathChanged(): a path removed because it
                        // only held this belt is detached and nothing observes it.
                        if self.belts.exists(original_path) {
                            let mut p = self.belts.take(original_path);
                            p.on_path_changed(&self.map, &self.entities);
                            self.belts.put(original_path, p);
                        }
                        self.belt_add_entity_to_paths(target);
                        // "Make sure the chunks know about the update".
                        self.on_entity_changed(target);
                    }
                    if let Some(p) = self.entities.belt(target).assigned_path {
                        if !changed_paths.contains(&p) {
                            changed_paths.push(p);
                        }
                    }
                }
            }
        }

        for p in changed_paths {
            if self.belts.exists(p) {
                let mut path = self.belts.take(p);
                path.on_path_changed(&self.map, &self.entities);
                self.belts.put(p, path);
            }
        }
    }

    /// `recomputeAllBeltPaths()`: rebuilds every path from the belts on the
    /// map (used for savegames without stored paths). Items are dropped.
    pub fn recompute_all_belt_paths(&mut self) {
        let mut visited = std::collections::HashSet::new();
        let mut result: Vec<Vec<EntityId>> = Vec::new();
        for entity in self.entities.belt_entities() {
            if !visited.insert(entity) {
                continue;
            }
            let mut path = std::collections::VecDeque::from([entity]);
            let mut max_iter = 99999;
            let mut prev = self.belt_find_supplying_entity(entity);
            while let Some(p) = prev {
                max_iter -= 1;
                if max_iter <= 0 || !visited.insert(p) {
                    break;
                }
                path.push_front(p);
                prev = self.belt_find_supplying_entity(p);
            }
            let mut next = self.belt_find_follow_up_entity(entity);
            while let Some(n) = next {
                max_iter -= 1;
                if max_iter <= 0 || !visited.insert(n) {
                    break;
                }
                path.push_back(n);
                next = self.belt_find_follow_up_entity(n);
            }
            result.push(path.into());
        }
        self.belts = BeltSystem::new();
        for entities in result {
            let id = self.belt_create_path(entities);
            self.belts.order.push(id);
        }
    }

    /// `BeltSystem.update()`: advances every path by one tick, in order.
    pub fn belt_update(&mut self) {
        let speed = self.belt_progress_per_tick();
        // Paths only come and go through placement and removal, never
        // during an update, so the order holds still.
        for i in 0..self.belts.order.len() {
            let id = self.belts.order[i];
            if self.belts.is_asleep(id) {
                continue;
            }
            self.belt_update_path(id, speed);
        }
    }

    /// Puts path `id`, whose update changed nothing, to sleep when nothing
    /// can change until its acceptor does: it hands to nothing, or to a
    /// processor that refuses by slot alone (which then wakes it when it
    /// empties its inputs).
    fn belt_sleep_if_stuck(&mut self, id: PathId, acceptor: BoundAcceptor) {
        match acceptor {
            BoundAcceptor::None => {}
            BoundAcceptor::Belt { .. } => return,
            BoundAcceptor::Building { target, .. } => {
                let Some(processor) = self.entities.processor_mut(target) else {
                    return;
                };
                if !processor.accepts_by_slot_alone() {
                    return;
                }
                processor.wait_for_inputs(id);
            }
        }
        self.belts.put_to_sleep(id);
    }

    /// Offers `item` to a bound acceptor. The path being updated (`current`)
    /// lends its items and spacing, so a loop accepting into itself changes
    /// them in place exactly like upstream.
    #[allow(clippy::too_many_arguments)]
    fn belt_call_acceptor(
        &mut self,
        current_items: &mut VecDeque<(f64, Item)>,
        current_spacing: &mut f64,
        current_id: PathId,
        acceptor: BoundAcceptor,
        item: Item,
        belt_progress_per_tick: f64,
        remaining_progress: f64,
    ) -> bool {
        match acceptor {
            BoundAcceptor::None => false,
            BoundAcceptor::Belt { target } => {
                let Some(path) = self
                    .entities
                    .get(target)
                    .and_then(|e| e.belt)
                    .and_then(|b| b.assigned_path)
                else {
                    panic!("belt has no path");
                };
                if path == current_id {
                    accept_into(current_items, current_spacing, item, belt_progress_per_tick)
                } else {
                    let accepted = self
                        .belts
                        .get_mut_quiet(path)
                        .try_accept_item(item, belt_progress_per_tick);
                    if accepted {
                        self.belts.wake(path);
                    }
                    accepted
                }
            }
            BoundAcceptor::Building {
                target,
                slot_index,
                filter,
                direction,
            } => {
                if let Some(f) = filter {
                    if item.item_type() != f {
                        return false;
                    }
                }
                let accepted = self.pass_over_to_building(target, slot_index, item);
                if accepted {
                    self.on_item_accepted(target, slot_index, direction, item, remaining_progress);
                }
                accepted
            }
        }
    }

    /// `BeltPath.update()` for one path. Its items are lent out of the slab
    /// for the update rather than the whole path moved out and back.
    fn belt_update_path(&mut self, id: PathId, belt_speed: f64) {
        self.belts.wake(id);
        let path = self.belts.get_mut_quiet(id);
        let Some(last) = path.items.back_mut() else {
            return;
        };
        // Most often the item at the end moves a whole step and is still
        // short of the end: the loop below would do just this (the step
        // used up at once, nothing handed on, the compressed count as it
        // was), with the same arithmetic.
        if belt_speed > 0.0
            && belt_speed < last.0
            && last.0 - belt_speed >= 1e-7
            && path.num_compressed_items_after_first_item >= 0
        {
            last.0 -= belt_speed;
            path.spacing_to_first_item += belt_speed;
            return;
        }
        let mut items = std::mem::take(&mut path.items);
        let mut spacing = path.spacing_to_first_item;
        let mut compressed = path.num_compressed_items_after_first_item;
        let acceptor = path.bound_acceptor;
        // Whether this update changes the path at all (see `asleep`).
        let compressed_before = compressed;
        let mut changed = false;

        let mut is_first_item_processed = true;
        let mut remaining_velocity = belt_speed;
        let mut last_item_processed: i64 = items.len() as i64 - 1;

        while last_item_processed >= 0 {
            let idx = last_item_processed as usize;
            let minimum_spacing = if last_item_processed == items.len() as i64 - 1 {
                0.0
            } else {
                ITEM_SPACING_ON_BELTS
            };
            let mut clamped_progress = items[idx].0 - minimum_spacing;
            if remaining_velocity < clamped_progress {
                clamped_progress = remaining_velocity;
            }
            if clamped_progress < 0.0 {
                clamped_progress = 0.0;
            }
            remaining_velocity -= clamped_progress;
            items[idx].0 -= clamped_progress;
            spacing += clamped_progress;
            changed |= clamped_progress != 0.0;

            if is_first_item_processed && items[idx].0 < 1e-7 {
                // The velocity lost at the end: the acceptor's animation
                // starts that much later.
                let excess_velocity = belt_speed - clamped_progress;
                let item = items[idx].1;
                if acceptor != BoundAcceptor::None
                    && self.belt_call_acceptor(
                        &mut items,
                        &mut spacing,
                        id,
                        acceptor,
                        item,
                        belt_speed,
                        excess_velocity,
                    )
                {
                    changed = true;
                    items.pop_back();
                    let behind = last_item_processed - 1;
                    if behind >= 0 && (behind as usize) < items.len() && compressed > 0 {
                        let b = behind as usize;
                        let fixup_progress = js_max(0.0, js_min(remaining_velocity, items[b].0));
                        items[b].0 -= fixup_progress;
                        remaining_velocity -= fixup_progress;
                        spacing += fixup_progress;
                    }
                    compressed = (compressed - 1).max(0);
                }
            }

            if is_first_item_processed {
                last_item_processed -= compressed;
            }
            is_first_item_processed = false;
            if remaining_velocity < 1e-7 {
                break;
            }
            last_item_processed -= 1;
        }

        compressed = compressed
            .max(items.len() as i64 - 2 - last_item_processed)
            .max(0);

        if let Some(&(distance, item)) = items.back() {
            if distance == 0.0
                && acceptor != BoundAcceptor::None
                && self.belt_call_acceptor(
                    &mut items,
                    &mut spacing,
                    id,
                    acceptor,
                    item,
                    belt_speed,
                    0.0,
                )
            {
                changed = true;
                items.pop_back();
                compressed = (compressed - 1).max(0);
            }
        }
        changed |= compressed != compressed_before;
        let path = self.belts.get_mut_quiet(id);
        path.items = items;
        path.spacing_to_first_item = spacing;
        path.num_compressed_items_after_first_item = compressed;
        if !changed {
            self.belt_sleep_if_stuck(id, acceptor);
        }
    }

    /// Wakes every belt path, so the next update runs them all: what the
    /// tick did before paths could sleep (tests compare the two).
    pub fn belt_wake_all(&mut self) {
        self.belts.asleep.fill(0);
    }

    /// How many belt paths there are, how many carry items, and how many of
    /// those sleep (for profiling).
    pub fn belt_path_counts(&self) -> (usize, usize, usize) {
        let mut with_items = 0;
        let mut asleep = 0;
        for &id in &self.belts.order {
            if !self.belts.get(id).items.is_empty() {
                with_items += 1;
                if self.belts.is_asleep(id) {
                    asleep += 1;
                }
            }
        }
        (self.belts.order.len(), with_items, asleep)
    }

    /// Debug helper: the path a belt entity belongs to.
    pub fn belt_path_of(&self, entity: EntityId) -> Option<&BeltPath> {
        let id = self.entities.get(entity)?.belt?.assigned_path?;
        self.belts.exists(id).then(|| self.belts.get(id))
    }

    /// Mutable access to the path a belt entity belongs to (for feeding items
    /// in from outside the belt system, as an ejector would).
    pub fn belt_path_of_mut(&mut self, entity: EntityId) -> Option<&mut BeltPath> {
        let id = self.entities.get(entity)?.belt?.assigned_path?;
        if self.belts.exists(id) {
            Some(self.belts.get_mut(id))
        } else {
            None
        }
    }
}
