//! Entities, their components and the entity manager.
//!
//! Ports upstream `entity.js`, `entity_manager.ts` and the logic of the
//! components ported so far: `StaticMapEntity`, `Belt`, `ItemAcceptor`,
//! `ItemEjector`, `Storage`, `UndergroundBelt`, `Miner` and `ItemProcessor`
//! (defined in `item_processor.rs`). Wired pins come with wires.
//!
//! Storage model (ROADMAP decision "specialized storage vs. ECS"): for the
//! reference implementation every entity is a struct with one optional field
//! per component. That mirrors upstream's `entity.components.X` lookups 1:1
//! and keeps the port easy to audit. A packed/SoA layout is a later,
//! measured optimization (PERFORMANCE.md) that must keep these semantics.
//!
//! Entity ids are upstream's uids: they start at 10000 and increase by one per
//! registration (`EntityManager.nextUid`), so saves and fixtures line up.

use std::collections::BTreeMap;

use crate::building::{BuildingCode, building_data};
use crate::geometry::{Direction, Rotation, TileRect, TileVec, Vec2};
use crate::item::{Item, ItemType};
use crate::item_processor::ItemProcessor;
use crate::map::Layer;

/// An entity's uid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityId(pub u64);

/// `StaticMapEntityComponent`: placement on the tile grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaticMapEntity {
    pub origin: TileVec,
    pub rotation: Rotation,
    pub original_rotation: Rotation,
    /// See `building_codes.js`.
    pub code: BuildingCode,
}

impl StaticMapEntity {
    /// `getTileSize()` (from the building code).
    pub fn tile_size(&self) -> TileVec {
        building_data(self.code).tile_size
    }

    /// `getTileSpaceBounds()`.
    pub fn tile_space_bounds(&self) -> TileRect {
        let size = self.tile_size();
        let o = self.origin;
        match self.rotation {
            Rotation::R0 => TileRect::new(o.x, o.y, size.x, size.y),
            Rotation::R90 => TileRect::new(o.x - size.y + 1, o.y, size.y, size.x),
            Rotation::R180 => TileRect::new(o.x - size.x + 1, o.y - size.y + 1, size.x, size.y),
            Rotation::R270 => TileRect::new(o.x, o.y - size.x + 1, size.y, size.x),
        }
    }

    /// `localDirectionToWorld`.
    pub fn local_direction_to_world(&self, direction: Direction) -> Direction {
        direction.rotated(self.rotation)
    }

    /// `worldDirectionToLocal`.
    pub fn world_direction_to_local(&self, direction: Direction) -> Direction {
        direction.rotated(self.rotation.inverse())
    }

    /// `localTileToWorld`.
    pub fn local_tile_to_world(&self, local: TileVec) -> TileVec {
        local.rotated(self.rotation) + self.origin
    }

    /// `localTileToWorld` for fractional positions (belt item positions).
    pub fn local_pos_to_world(&self, local: Vec2) -> Vec2 {
        let r = local.rotated(self.rotation);
        Vec2::new(r.x + self.origin.x as f64, r.y + self.origin.y as f64)
    }

    /// `worldToLocalTile`.
    pub fn world_to_local_tile(&self, world: TileVec) -> TileVec {
        (world - self.origin).rotated(self.rotation.inverse())
    }
}

/// `curvedBeltLength` (`Math.PI / 4`, rounded upstream to 0.78).
pub const CURVED_BELT_LENGTH: f64 = 0.78;

/// Identifier of a belt path (generational index into the belt system's slab).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PathId {
    pub index: u32,
    pub generation: u32,
}

/// `BeltComponent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeltComponent {
    /// Local output direction: top (straight), left or right (curves).
    pub direction: Direction,
    pub assigned_path: Option<PathId>,
}

impl BeltComponent {
    /// `getEffectiveLengthTiles()`.
    pub fn effective_length_tiles(&self) -> f64 {
        if self.direction == Direction::Top {
            1.0
        } else {
            CURVED_BELT_LENGTH
        }
    }

    /// `transformBeltToLocalSpace(progress)`.
    pub fn transform_belt_to_local_space(&self, progress: f64) -> Vec2 {
        match self.direction {
            Direction::Top => Vec2::new(0.0, 0.5 - progress),
            Direction::Right => {
                let arc = (progress / CURVED_BELT_LENGTH) * 0.5 * std::f64::consts::PI;
                Vec2::new(0.5 - 0.5 * arc.cos(), 0.5 - 0.5 * arc.sin())
            }
            Direction::Left => {
                let arc = (progress / CURVED_BELT_LENGTH) * 0.5 * std::f64::consts::PI;
                Vec2::new(-0.5 + 0.5 * arc.cos(), 0.5 - 0.5 * arc.sin())
            }
            Direction::Bottom => panic!("Invalid belt direction: bottom"),
        }
    }
}

/// An item acceptor / ejector slot position + direction (local space).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotPos {
    pub pos: TileVec,
    pub direction: Direction,
}

/// `FAKE_BELT_ACCEPTOR_SLOT`.
pub const FAKE_BELT_ACCEPTOR_SLOT: SlotPos = SlotPos {
    pos: TileVec::new(0, 0),
    direction: Direction::Bottom,
};

impl BeltComponent {
    /// `getFakeAcceptorSlot()`.
    pub fn fake_acceptor_slot(&self) -> SlotPos {
        FAKE_BELT_ACCEPTOR_SLOT
    }

    /// `getFakeEjectorSlot()`.
    pub fn fake_ejector_slot(&self) -> SlotPos {
        SlotPos {
            pos: TileVec::new(0, 0),
            direction: self.direction,
        }
    }
}

/// An `ItemAcceptorComponent` slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcceptorSlot {
    pub pos: TileVec,
    /// The direction items are accepted *from* (local).
    pub direction: Direction,
    /// Which item type to accept (`slot.filter`); `None` accepts all.
    pub filter: Option<ItemType>,
}

/// `ItemAcceptorComponent` (its consumption animations live in
/// [`crate::acceptor_anim`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItemAcceptor {
    pub slots: Vec<AcceptorSlot>,
}

impl ItemAcceptor {
    /// `canAcceptItem(slotIndex, item)`.
    pub fn can_accept_item(&self, slot_index: usize, item: &Item) -> bool {
        match self.slots[slot_index].filter {
            None => true,
            Some(f) => f == item.item_type(),
        }
    }

    /// `findMatchingSlot(targetLocalTile, fromLocalDirection)`: returns the slot
    /// index.
    pub fn find_matching_slot(
        &self,
        target_local_tile: TileVec,
        from_local_direction: Direction,
    ) -> Option<usize> {
        let desired = from_local_direction.inverted();
        self.slots
            .iter()
            .position(|s| s.pos == target_local_tile && s.direction == desired)
    }
}

/// One `ItemEjectorComponent` slot: its layout plus the ejection state the
/// item ejector system keeps on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EjectorSlot {
    pub pos: TileVec,
    pub direction: Direction,
    /// The item waiting in (or moving out of) the slot.
    pub item: Option<Item>,
    /// How far the item has moved out of the building, 0..=1.
    pub progress: f64,
    /// The acceptor slot index of `cached_target_entity` (`cachedDestSlot`).
    pub cached_dest_slot: Option<usize>,
    /// The entity the slot ejects into (`cachedTargetEntity`).
    pub cached_target_entity: Option<EntityId>,
    /// The belt path the slot ejects into (`cachedBeltPath`).
    pub cached_belt_path: Option<PathId>,
    /// What the slot ejected last (`lastItem`), for the shape tooltip.
    /// Not saved.
    pub last_item: Option<Item>,
}

/// `ItemEjectorComponent`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ItemEjector {
    pub slots: Vec<EjectorSlot>,
}

impl ItemEjector {
    /// `new ItemEjectorComponent({ slots })`.
    pub fn new(layout: &[SlotPos]) -> ItemEjector {
        let mut e = ItemEjector::default();
        e.set_slots(layout);
        e
    }

    /// `setSlots(slots)`: replaces the layout and resets all slot state.
    pub fn set_slots(&mut self, layout: &[SlotPos]) {
        self.slots = layout
            .iter()
            .map(|s| EjectorSlot {
                pos: s.pos,
                direction: s.direction,
                item: None,
                progress: 0.0,
                cached_dest_slot: None,
                cached_target_entity: None,
                cached_belt_path: None,
                last_item: None,
            })
            .collect();
    }

    /// The slot layout.
    pub fn layout(&self) -> Vec<SlotPos> {
        self.slots
            .iter()
            .map(|s| SlotPos {
                pos: s.pos,
                direction: s.direction,
            })
            .collect()
    }

    /// `canEjectOnSlot(slotIndex)`.
    pub fn can_eject_on_slot(&self, slot_index: usize) -> bool {
        self.slots[slot_index].item.is_none()
    }

    /// `getFirstFreeSlot()`.
    pub fn first_free_slot(&self) -> Option<usize> {
        (0..self.slots.len()).find(|&i| self.can_eject_on_slot(i))
    }

    /// `tryEject(slotIndex, item)`.
    pub fn try_eject(&mut self, slot_index: usize, item: Item) -> bool {
        if !self.can_eject_on_slot(slot_index) {
            return false;
        }
        let slot = &mut self.slots[slot_index];
        slot.item = Some(item);
        slot.last_item = Some(item);
        slot.progress = 0.0;
        true
    }
}

/// `enumUndergroundBeltMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UndergroundMode {
    /// The entrance: takes items from a belt.
    Sender,
    /// The exit: ejects items onto a belt.
    Receiver,
}

impl UndergroundMode {
    pub fn name(self) -> &'static str {
        match self {
            UndergroundMode::Sender => "sender",
            UndergroundMode::Receiver => "receiver",
        }
    }
}

/// `globalConfig.undergroundBeltMaxTilesByTier`.
pub const UNDERGROUND_BELT_MAX_TILES_BY_TIER: [i32; 2] = [5, 9];

/// `UndergroundBeltComponent`.
#[derive(Debug, Clone, PartialEq)]
pub struct UndergroundBelt {
    pub mode: UndergroundMode,
    /// 0 for the regular tunnel, 1 for tier 2.
    pub tier: u8,
    /// `cachedLinkedEntity`: `None` while unknown, else the receiver found
    /// (if any) and its distance.
    pub cached_linked_entity: Option<(Option<EntityId>, i32)>,
    /// `pendingItems`: `[item, time]`. A sender holds at most one item (time
    /// unused); a receiver holds the items in the tunnel and the in-game time
    /// at which each reaches the exit.
    pub pending_items: Vec<(Item, f64)>,
}

impl UndergroundBelt {
    pub fn new() -> UndergroundBelt {
        UndergroundBelt {
            mode: UndergroundMode::Sender,
            tier: 0,
            cached_linked_entity: None,
            pending_items: Vec::new(),
        }
    }

    /// `tryAcceptExternalItem(item, beltSpeed)`.
    pub fn try_accept_external_item(&mut self, item: Item) -> bool {
        if self.mode != UndergroundMode::Sender || !self.pending_items.is_empty() {
            return false;
        }
        self.pending_items.push((item, 0.0));
        true
    }

    /// `tryAcceptTunneledItem(item, travelDistance, beltSpeed, now)`.
    pub fn try_accept_tunneled_item(
        &mut self,
        item: Item,
        travel_distance: i32,
        belt_speed: f64,
        now: f64,
    ) -> bool {
        if self.mode != UndergroundMode::Receiver {
            return false;
        }
        let max_items_in_tunnel =
            (2.0 + travel_distance as f64) / crate::belt::ITEM_SPACING_ON_BELTS;
        if self.pending_items.len() as f64 >= max_items_in_tunnel {
            return false;
        }
        let travel_duration =
            (travel_distance as f64 + 1.5) / belt_speed / crate::belt::ITEM_SPACING_ON_BELTS;
        self.pending_items.push((item, now + travel_duration));
        true
    }
}

impl Default for UndergroundBelt {
    fn default() -> Self {
        UndergroundBelt::new()
    }
}

/// `chainBufferSize` in components/miner.js.
pub const MINER_CHAIN_BUFFER_SIZE: usize = 6;

/// `MinerComponent.cachedChainedMiner`: upstream's `null | false | Entity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainedMiner {
    /// `null`: not looked up yet.
    Unknown,
    /// `false`: there is no chained miner in front.
    NoChain,
    /// The chainable miner this one passes its items to.
    Miner(EntityId),
}

/// `MinerComponent`.
#[derive(Debug, Clone, PartialEq)]
pub struct Miner {
    pub chainable: bool,
    pub last_mining_time: f64,
    /// The resource under the miner, once looked up.
    pub cached_mined_item: Option<Item>,
    pub cached_chained_miner: ChainedMiner,
    /// Items handed over by a chained miner behind this one.
    pub item_chain_buffer: Vec<Item>,
}

impl Miner {
    pub fn new(chainable: bool) -> Miner {
        Miner {
            chainable,
            last_mining_time: 0.0,
            cached_mined_item: None,
            cached_chained_miner: ChainedMiner::Unknown,
            item_chain_buffer: Vec::new(),
        }
    }

    /// `tryAcceptChainedItem(item)` (upstream's check lets the buffer reach
    /// seven items).
    pub fn try_accept_chained_item(&mut self, item: Item) -> bool {
        if self.item_chain_buffer.len() > MINER_CHAIN_BUFFER_SIZE {
            return false;
        }
        self.item_chain_buffer.push(item);
        true
    }
}

/// `StorageComponent`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Storage {
    pub maximum_storage: f64,
    pub stored_item: Option<Item>,
    pub stored_count: u64,
    /// `overlayOpacity`: the stored-item overlay fades in and out so it
    /// doesn't flicker. Render-only state, not saved (upstream doesn't
    /// serialize it either).
    pub overlay_opacity: f64,
}

impl Storage {
    pub fn new(maximum_storage: f64) -> Storage {
        Storage {
            maximum_storage,
            stored_item: None,
            stored_count: 0,
            overlay_opacity: 0.0,
        }
    }

    /// `canAcceptItem(item)`.
    pub fn can_accept_item(&self, item: &Item) -> bool {
        if self.stored_count as f64 >= self.maximum_storage {
            return false;
        }
        let stored = match self.stored_item {
            Some(s) if self.stored_count != 0 => s,
            _ => return true,
        };
        if item.item_type() != stored.item_type() {
            return false;
        }
        match (stored, item) {
            (Item::Color(a), Item::Color(b)) => a == *b,
            (Item::Shape(a), Item::Shape(b)) => a.to_short_key() == b.to_short_key(),
            // Upstream falls through to `return false` for booleans.
            _ => false,
        }
    }

    /// `getIsFull()`.
    pub fn is_full(&self) -> bool {
        self.stored_count as f64 >= self.maximum_storage
    }

    /// `takeItem(item)`.
    pub fn take_item(&mut self, item: Item) {
        self.stored_item = Some(item);
        self.stored_count += 1;
    }
}

/// An entity: a uid, a layer and its components.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub uid: EntityId,
    pub layer: Layer,
    pub static_map: StaticMapEntity,
    pub belt: Option<BeltComponent>,
    pub item_acceptor: Option<ItemAcceptor>,
    pub item_ejector: Option<ItemEjector>,
    pub storage: Option<Storage>,
    pub underground_belt: Option<UndergroundBelt>,
    pub miner: Option<Miner>,
    pub item_processor: Option<ItemProcessor>,
    /// `HubComponent` (a marker; the hub system feeds the current goal to
    /// its wire output).
    pub hub: bool,
    /// `WiredPinsComponent`: the building's wire pins and what they emit.
    pub wired_pins: Option<crate::wires::WiredPins>,
    /// `WireComponent`.
    pub wire: Option<crate::wires::Wire>,
    /// `WireTunnelComponent`.
    pub wire_tunnel: Option<crate::wires::WireTunnel>,
    /// `ConstantSignalComponent`: the signal (`null` when none is set).
    pub constant_signal: Option<Option<Item>>,
    /// `LeverComponent`: whether it is on.
    pub lever: Option<bool>,
    /// `LogicGateComponent`.
    pub logic_gate: Option<crate::wires::LogicGateType>,
    /// `BeltReaderComponent`.
    pub belt_reader: Option<crate::wires::BeltReader>,
    /// `FilterComponent`.
    pub filter: Option<crate::wires::Filter>,
    /// `DisplayComponent` (a marker).
    pub display: bool,
    /// `GoalAcceptorComponent` (puzzles).
    pub goal_acceptor: Option<crate::puzzle::GoalAcceptor>,
    /// `ItemProducerComponent` (a marker: item and constant producers).
    pub item_producer: bool,
}

/// `EntityManager`: owns all registered entities.
///
/// Upstream keeps entities in a `Map<uid, Entity>` (insertion order) and
/// per-component `Set`s (insertion order). Because uids are allocated in
/// increasing order at registration, uid order equals insertion order, so a
/// `BTreeMap` reproduces upstream iteration order.
#[derive(Debug, Clone)]
pub struct EntityManager {
    entities: BTreeMap<EntityId, Entity>,
    next_uid: u64,
}

impl Default for EntityManager {
    fn default() -> Self {
        EntityManager {
            entities: BTreeMap::new(),
            next_uid: 10000,
        }
    }
}

impl EntityManager {
    pub fn new() -> EntityManager {
        EntityManager::default()
    }

    /// `nextUid` (persisted in saves).
    pub fn next_uid(&self) -> u64 {
        self.next_uid
    }

    /// Sets `nextUid` (when loading a savegame).
    pub(crate) fn set_next_uid(&mut self, next_uid: u64) {
        self.next_uid = next_uid;
    }

    /// `generateUid()`.
    pub fn generate_uid(&mut self) -> EntityId {
        let uid = EntityId(self.next_uid);
        self.next_uid += 1;
        uid
    }

    /// `registerEntity(entity, uid)`: stores the entity under `uid`. The caller
    /// dispatches `entityAdded`.
    pub fn register(&mut self, mut entity: Entity, uid: EntityId) {
        assert!(
            !self.entities.contains_key(&uid),
            "Entity uid already taken: {}",
            uid.0
        );
        entity.uid = uid;
        self.entities.insert(uid, entity);
    }

    /// Removes the entity (the `processDestroyList` step); the caller
    /// dispatches `entityDestroyed` with the returned entity.
    pub fn unregister(&mut self, uid: EntityId) -> Option<Entity> {
        self.entities.remove(&uid)
    }

    /// `findByUid(uid, false)`.
    pub fn get(&self, uid: EntityId) -> Option<&Entity> {
        self.entities.get(&uid)
    }

    pub fn get_mut(&mut self, uid: EntityId) -> Option<&mut Entity> {
        self.entities.get_mut(&uid)
    }

    pub fn len(&self) -> usize {
        self.entities.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    /// All entities in upstream iteration order.
    pub fn iter(&self) -> impl Iterator<Item = &Entity> {
        self.entities.values()
    }

    /// All entities in upstream iteration order, mutably.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Entity> {
        self.entities.values_mut()
    }

    /// `getEntitiesWithComponent(BeltComponent)` in upstream order.
    pub fn belt_entities(&self) -> Vec<EntityId> {
        self.entities
            .values()
            .filter(|e| e.belt.is_some())
            .map(|e| e.uid)
            .collect()
    }

    /// The belt component of a registered entity (panics if missing: callers
    /// only ask for entities known to be belts, as upstream does).
    pub fn belt(&self, uid: EntityId) -> &BeltComponent {
        self.entities[&uid]
            .belt
            .as_ref()
            .expect("entity is not a belt")
    }

    pub fn belt_mut(&mut self, uid: EntityId) -> &mut BeltComponent {
        self.entities
            .get_mut(&uid)
            .and_then(|e| e.belt.as_mut())
            .expect("entity is not a belt")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;

    fn sme(x: i32, y: i32, rotation: Rotation, code: u32) -> StaticMapEntity {
        StaticMapEntity {
            origin: TileVec::new(x, y),
            rotation,
            original_rotation: rotation,
            code: BuildingCode(code),
        }
    }

    #[test]
    fn bounds_of_rotated_2x2_storage() {
        // Storage (code 21) is 2x2.
        assert_eq!(
            sme(5, 0, Rotation::R0, 21).tile_space_bounds(),
            TileRect::new(5, 0, 2, 2)
        );
        assert_eq!(
            sme(5, 0, Rotation::R90, 21).tile_space_bounds(),
            TileRect::new(4, 0, 2, 2)
        );
        assert_eq!(
            sme(5, 0, Rotation::R180, 21).tile_space_bounds(),
            TileRect::new(4, -1, 2, 2)
        );
        assert_eq!(
            sme(5, 0, Rotation::R270, 21).tile_space_bounds(),
            TileRect::new(5, -1, 2, 2)
        );
    }

    #[test]
    fn local_world_round_trip() {
        let s = sme(3, -2, Rotation::R270, 21);
        let w = s.local_tile_to_world(TileVec::new(1, 1));
        assert_eq!(w, TileVec::new(4, -3));
        assert_eq!(s.world_to_local_tile(w), TileVec::new(1, 1));
        assert_eq!(
            s.local_direction_to_world(Direction::Bottom),
            Direction::Right
        );
        assert_eq!(
            s.world_direction_to_local(Direction::Right),
            Direction::Bottom
        );
    }

    #[test]
    fn storage_accepts_same_item_until_full() {
        let mut st = Storage::new(2.0);
        let red = Item::Color(Color::Red);
        assert!(st.can_accept_item(&red));
        st.take_item(red);
        assert!(!st.can_accept_item(&Item::Color(Color::Blue)));
        assert!(!st.can_accept_item(&Item::Boolean(true)));
        assert!(st.can_accept_item(&red));
        st.take_item(red);
        assert!(st.is_full());
        assert!(!st.can_accept_item(&red));
        let mut b = Storage::new(10.0);
        b.take_item(Item::Boolean(true));
        assert!(
            !b.can_accept_item(&Item::Boolean(true)),
            "upstream rejects stacking booleans"
        );
    }
}
