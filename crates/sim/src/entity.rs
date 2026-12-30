//! Entities, their components and the entity manager.
//!
//! Ports upstream `entity.js`, `entity_manager.ts` and the logic of the
//! components ported so far: `StaticMapEntity`, `Belt`, `ItemAcceptor`,
//! `ItemEjector`, `Storage`, `UndergroundBelt`, `Miner` and `ItemProcessor`
//! (defined in `item_processor.rs`). Wired pins come with wires.
//!
//! Storage model (ROADMAP decision "specialized storage vs. ECS"): every
//! entity is a struct with one optional field per component, which mirrors
//! upstream's `entity.components.X` lookups 1:1. The entity manager keeps
//! them in one uid-ordered array with a list of uids per component, so each
//! system walks only its own entities (PERFORMANCE.md).
//!
//! Entity ids are upstream's uids: they start at 10000 and increase by one per
//! registration (`EntityManager.nextUid`), so saves and fixtures line up.

use std::collections::HashMap;
use std::hash::BuildHasherDefault;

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
/// item ejector system keeps on it. (In declaration order, so what the
/// ejector step reads every tick comes first.)
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct EjectorSlot {
    /// How far the item has moved out of the building, 0..=1.
    pub progress: f64,
    /// The item waiting in (or moving out of) the slot.
    pub item: Option<Item>,
    /// The acceptor slot index of `cached_target_entity` (`cachedDestSlot`).
    pub cached_dest_slot: Option<u8>,
    /// The belt path the slot ejects into (`cachedBeltPath`).
    pub cached_belt_path: Option<PathId>,
    /// The entity the slot ejects into (`cachedTargetEntity`).
    pub cached_target_entity: Option<EntityId>,
    /// The sleep of `cached_belt_path` in which it refused this slot's
    /// item: while that path sleeps on untouched, it would refuse again.
    pub refused_in_sleep: RefusedInSleep,
    pub pos: TileVec,
    pub direction: Direction,
    /// What the slot ejected last (`lastItem`), for the shape tooltip.
    /// Not saved.
    pub last_item: Option<Item>,
}

/// [`EjectorSlot::refused_in_sleep`] (0: none). Bookkeeping that two
/// equal slots may differ in, so it never makes them unequal.
#[derive(Debug, Clone, Copy, Default)]
pub struct RefusedInSleep(pub u64);

impl PartialEq for RefusedInSleep {
    fn eq(&self, _: &RefusedInSleep) -> bool {
        true
    }
}

/// `ItemEjectorComponent`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ItemEjector {
    pub slots: EjectorSlots,
}

/// An ejector's slots, kept in place (no more than
/// [`ItemEjector::MAX_SLOTS`]): the ejector table's rows hold them
/// directly, so the ejector step reads no second allocation. Derefs to a
/// slice of the slots in use.
#[derive(Clone, Copy)]
pub struct EjectorSlots {
    len: u8,
    slots: [EjectorSlot; ItemEjector::MAX_SLOTS],
}

impl EjectorSlots {
    const UNUSED: EjectorSlot = EjectorSlot {
        pos: TileVec { x: 0, y: 0 },
        direction: Direction::Top,
        item: None,
        progress: 0.0,
        cached_dest_slot: None,
        cached_target_entity: None,
        cached_belt_path: None,
        refused_in_sleep: RefusedInSleep(0),
        last_item: None,
    };
}

impl Default for EjectorSlots {
    fn default() -> Self {
        EjectorSlots {
            len: 0,
            slots: [Self::UNUSED; ItemEjector::MAX_SLOTS],
        }
    }
}

impl std::ops::Deref for EjectorSlots {
    type Target = [EjectorSlot];

    #[inline]
    fn deref(&self) -> &[EjectorSlot] {
        &self.slots[..self.len as usize]
    }
}

impl std::ops::DerefMut for EjectorSlots {
    #[inline]
    fn deref_mut(&mut self) -> &mut [EjectorSlot] {
        &mut self.slots[..self.len as usize]
    }
}

impl PartialEq for EjectorSlots {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl std::fmt::Debug for EjectorSlots {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl FromIterator<EjectorSlot> for EjectorSlots {
    fn from_iter<I: IntoIterator<Item = EjectorSlot>>(iter: I) -> Self {
        let mut out = EjectorSlots::default();
        for slot in iter {
            assert!(
                (out.len as usize) < ItemEjector::MAX_SLOTS,
                "an ejector has at most {} slots",
                ItemEjector::MAX_SLOTS
            );
            out.slots[out.len as usize] = slot;
            out.len += 1;
        }
        out
    }
}

impl<'a> IntoIterator for &'a EjectorSlots {
    type Item = &'a EjectorSlot;
    type IntoIter = std::slice::Iter<'a, EjectorSlot>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut EjectorSlots {
    type Item = &'a mut EjectorSlot;
    type IntoIter = std::slice::IterMut<'a, EjectorSlot>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl ItemEjector {
    /// The most slots a building ejects from (the quad cutter's four).
    pub const MAX_SLOTS: usize = 4;

    /// `new ItemEjectorComponent({ slots })`.
    pub fn new(layout: &[SlotPos]) -> ItemEjector {
        let mut e = ItemEjector::default();
        e.set_slots(layout);
        e
    }

    /// `setSlots(slots)`: replaces the layout and resets all slot state.
    pub fn set_slots(&mut self, layout: &[SlotPos]) {
        assert!(
            layout.len() <= Self::MAX_SLOTS,
            "an ejector has at most {} slots",
            Self::MAX_SLOTS
        );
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
                refused_in_sleep: RefusedInSleep(0),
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
    /// What the storage step last wrote to the wired pins (stored item,
    /// full), so it writes only changes. Not state: unknown when made.
    pub pins_written: PinsWritten,
    /// Where its ejector's row was last found.
    pub ejector_row: RowCache,
}

/// Where a building's row in another table was last found: that table's
/// [`Table::generation`] then, and the row. Bookkeeping, so equal to any
/// other.
#[derive(Clone, Copy)]
pub struct RowCache(u64, Option<u32>);

impl std::fmt::Debug for RowCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RowCache")
    }
}

impl Default for RowCache {
    fn default() -> Self {
        RowCache(u64::MAX, None)
    }
}

impl PartialEq for RowCache {
    fn eq(&self, _: &RowCache) -> bool {
        true
    }
}

impl RowCache {
    /// The row, found again with `find` once the table has changed.
    #[inline]
    pub fn get(&mut self, generation: u64, find: impl FnOnce() -> Option<usize>) -> Option<usize> {
        if self.0 != generation {
            self.1 = find().map(|r| r as u32);
            self.0 = generation;
        }
        self.1.map(|r| r as usize)
    }
}

/// The pin values a storage last wrote; equal to any other, since it only
/// saves writes.
#[derive(Debug, Clone, Copy, Default)]
pub struct PinsWritten(pub Option<(Option<Item>, bool)>);

impl PartialEq for PinsWritten {
    fn eq(&self, _: &PinsWritten) -> bool {
        true
    }
}

impl Storage {
    pub fn new(maximum_storage: f64) -> Storage {
        Storage {
            maximum_storage,
            stored_item: None,
            stored_count: 0,
            overlay_opacity: 0.0,
            pins_written: PinsWritten(None),
            ejector_row: RowCache::default(),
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

/// An entity: a uid, a layer and its components, all but the three the
/// tick visits most ([`Building`] has those; the [`EntityManager`] keeps
/// them in dense tables, one per component, in uid order).
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub uid: EntityId,
    pub layer: Layer,
    pub static_map: StaticMapEntity,
    pub belt: Option<BeltComponent>,
    pub item_acceptor: Option<ItemAcceptor>,
    /// `HubComponent` (a marker; the hub system feeds the current goal to
    /// its wire output).
    pub hub: bool,
    /// The wire layer's components and the puzzle goal, apart (see
    /// [`Wiring`]).
    pub wiring: WiringBox,
    /// `DisplayComponent` (a marker).
    pub display: bool,
    /// `ItemProducerComponent` (a marker: item and constant producers).
    pub item_producer: bool,
}

/// The components only wire-layer buildings (and puzzle goals) have, kept
/// in a box of their own: most buildings are belts, which have none of
/// them, so the entity stays small. Read them through the entity's
/// accessors of the same names.
#[derive(Debug, Clone, PartialEq)]
pub struct Wiring {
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
    pub belt_reader: Option<Box<crate::wires::BeltReader>>,
    /// `FilterComponent`.
    pub filter: Option<Box<crate::wires::Filter>>,
    /// `GoalAcceptorComponent` (puzzles).
    pub goal_acceptor: Option<Box<crate::puzzle::GoalAcceptor>>,
}

impl Wiring {
    /// None of the components.
    pub const NONE: Wiring = Wiring {
        wired_pins: None,
        wire: None,
        wire_tunnel: None,
        constant_signal: None,
        lever: None,
        logic_gate: None,
        belt_reader: None,
        filter: None,
        goal_acceptor: None,
    };
}

/// An entity's [`Wiring`], boxed only once it has one of the components.
/// Compares by contents: no box and an empty box are equal.
#[derive(Debug, Clone, Default)]
pub struct WiringBox(Option<Box<Wiring>>);

impl WiringBox {
    #[inline]
    pub fn get(&self) -> &Wiring {
        self.0.as_deref().unwrap_or(&Wiring::NONE)
    }

    #[inline]
    pub fn get_mut(&mut self) -> Option<&mut Wiring> {
        self.0.as_deref_mut()
    }

    /// The box, made if missing (to set a component).
    pub fn make_mut(&mut self) -> &mut Wiring {
        self.0.get_or_insert_with(|| Box::new(Wiring::NONE))
    }
}

impl PartialEq for WiringBox {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

macro_rules! wiring_accessors {
    ($($name:ident, $name_mut:ident, $set:ident: $ty:ty;)*) => {
        impl Entity {
            $(
                #[inline]
                pub fn $name(&self) -> &Option<$ty> {
                    &self.wiring.get().$name
                }

                #[inline]
                pub fn $name_mut(&mut self) -> Option<&mut $ty> {
                    self.wiring.get_mut()?.$name.as_mut()
                }

                /// Sets the component (boxing the wiring parts when
                /// needed).
                pub fn $set(&mut self, value: Option<$ty>) {
                    if value.is_some() || self.wiring.get_mut().is_some() {
                        self.wiring.make_mut().$name = value;
                    }
                }
            )*
        }
    };
}

macro_rules! wiring_copy_accessors {
    ($($name:ident, $name_mut:ident, $set:ident: $ty:ty;)*) => {
        impl Entity {
            $(
                #[inline]
                pub fn $name(&self) -> Option<$ty> {
                    self.wiring.get().$name
                }

                #[inline]
                pub fn $name_mut(&mut self) -> Option<&mut $ty> {
                    self.wiring.get_mut()?.$name.as_mut()
                }

                /// Sets the component (boxing the wiring parts when
                /// needed).
                pub fn $set(&mut self, value: Option<$ty>) {
                    if value.is_some() || self.wiring.get_mut().is_some() {
                        self.wiring.make_mut().$name = value;
                    }
                }
            )*
        }
    };
}

wiring_copy_accessors! {
    constant_signal, constant_signal_mut, set_constant_signal: Option<Item>;
    lever, lever_mut, set_lever: bool;
    logic_gate, logic_gate_mut, set_logic_gate: crate::wires::LogicGateType;
}

wiring_accessors! {
    wired_pins, wired_pins_mut, set_wired_pins: crate::wires::WiredPins;
    wire, wire_mut, set_wire: crate::wires::Wire;
    wire_tunnel, wire_tunnel_mut, set_wire_tunnel: crate::wires::WireTunnel;
    belt_reader, belt_reader_mut, set_belt_reader: Box<crate::wires::BeltReader>;
    filter, filter_mut, set_filter: Box<crate::wires::Filter>;
    goal_acceptor, goal_acceptor_mut, set_goal_acceptor: Box<crate::puzzle::GoalAcceptor>;
}

/// A whole building, as made and as taken apart: an [`Entity`] plus the
/// components the entity manager keeps in its own tables once it's
/// registered. Derefs to the entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Building {
    pub entity: Entity,
    pub item_ejector: Option<ItemEjector>,
    pub item_processor: Option<ItemProcessor>,
    pub storage: Option<Storage>,
    pub underground_belt: Option<UndergroundBelt>,
    pub miner: Option<Miner>,
}

impl Building {
    pub fn new(entity: Entity) -> Building {
        Building {
            entity,
            item_ejector: None,
            item_processor: None,
            storage: None,
            underground_belt: None,
            miner: None,
        }
    }

    /// The building as a registered one is read.
    pub fn as_parts(&self) -> BuildingRef<'_> {
        BuildingRef {
            entity: &self.entity,
            item_ejector: self.item_ejector.as_ref(),
            item_processor: self.item_processor.as_ref(),
            storage: self.storage.as_ref(),
            underground_belt: self.underground_belt.as_ref(),
            miner: self.miner.as_ref(),
        }
    }

    /// Whether the building has the component.
    pub fn has(&self, c: Component) -> bool {
        match c {
            Component::ItemEjector => self.item_ejector.is_some(),
            Component::Storage => self.storage.is_some(),
            Component::ItemProcessor => self.item_processor.is_some(),
            Component::UndergroundBelt => self.underground_belt.is_some(),
            Component::Miner => self.miner.is_some(),
            c => self.entity.has(c),
        }
    }
}

impl std::ops::Deref for Building {
    type Target = Entity;

    fn deref(&self) -> &Entity {
        &self.entity
    }
}

impl std::ops::DerefMut for Building {
    fn deref_mut(&mut self) -> &mut Entity {
        &mut self.entity
    }
}

/// A registered building's entity and its table components, borrowed
/// together for reading (see [`EntityManager::building_ref`]). Derefs to
/// the entity.
#[derive(Debug, Clone, Copy)]
pub struct BuildingRef<'a> {
    pub entity: &'a Entity,
    pub item_ejector: Option<&'a ItemEjector>,
    pub item_processor: Option<&'a ItemProcessor>,
    pub storage: Option<&'a Storage>,
    pub underground_belt: Option<&'a UndergroundBelt>,
    pub miner: Option<&'a Miner>,
}

impl std::ops::Deref for BuildingRef<'_> {
    type Target = Entity;

    fn deref(&self) -> &Entity {
        self.entity
    }
}

/// A registered building's entity and its table components, borrowed
/// together (see [`EntityManager::parts_mut`]).
pub struct PartsMut<'a> {
    pub entity: &'a mut Entity,
    pub item_ejector: Option<&'a mut ItemEjector>,
    pub item_processor: Option<&'a mut ItemProcessor>,
    pub storage: Option<&'a mut Storage>,
    pub underground_belt: Option<&'a mut UndergroundBelt>,
    pub miner: Option<&'a mut Miner>,
}

impl<'a> PartsMut<'a> {
    /// An entity with no table components (belts, wires).
    pub fn entity_only(entity: &'a mut Entity) -> PartsMut<'a> {
        PartsMut {
            entity,
            item_ejector: None,
            item_processor: None,
            storage: None,
            underground_belt: None,
            miner: None,
        }
    }
}

/// The entity manager split into its entities and its tables, so a system
/// can hold a table row and an entity at once (see
/// [`EntityManager::split_mut`]).
pub struct SplitMut<'a> {
    pub entities: EntitiesMut<'a>,
    pub ejectors: &'a mut Table<ItemEjector>,
    pub processors: &'a mut Table<ItemProcessor>,
    pub storages: &'a mut Table<Storage>,
    pub undergrounds: &'a mut Table<UndergroundBelt>,
    pub miners: &'a mut Table<Miner>,
}

/// The entities alone, by uid.
pub struct EntitiesMut<'a> {
    slots: &'a mut [Option<Entity>],
    slot_of: &'a UidIndex,
}

impl EntitiesMut<'_> {
    #[inline]
    pub fn get(&self, uid: EntityId) -> Option<&Entity> {
        self.slots[self.slot_of.get(uid)? as usize].as_ref()
    }

    #[inline]
    pub fn get_mut(&mut self, uid: EntityId) -> Option<&mut Entity> {
        self.slots[self.slot_of.get(uid)? as usize].as_mut()
    }
}

/// One component per entity that has it, in uid order: the values side by
/// side in memory, found by uid through an index. Upstream's systems visit
/// their entities in uid order, so a system walks its table front to back.
#[derive(Clone)]
pub struct Table<T> {
    uids: Vec<EntityId>,
    rows: Vec<T>,
    row_of: UidIndex,
    /// Changes whenever rows come or go, to a number no table has had.
    generation: u64,
}

impl<T: std::fmt::Debug> std::fmt::Debug for Table<T> {
    // (Without the generation, which says nothing of the contents.)
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Table")
            .field("uids", &self.uids)
            .field("rows", &self.rows)
            .field("row_of", &self.row_of)
            .finish()
    }
}

/// A new [`Table::generation`].
fn next_generation() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Table {
            uids: Vec::new(),
            rows: Vec::new(),
            row_of: UidIndex::default(),
            generation: next_generation(),
        }
    }
}

impl<T> Table<T> {
    /// Changes whenever rows come or go: a row found at one generation is
    /// at the same place while it holds.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The uids, ascending.
    #[inline]
    pub fn uids(&self) -> &[EntityId] {
        &self.uids
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[inline]
    pub fn row(&self, uid: EntityId) -> Option<usize> {
        self.row_of.get(uid).map(|r| r as usize)
    }

    /// [`Table::row`] for uids asked in ascending order (walking another
    /// table): moves `cursor` forward instead of looking the uid up, so
    /// the walk reads this table front to back too.
    #[inline]
    pub fn row_after(&self, uid: EntityId, cursor: &mut usize) -> Option<usize> {
        while *cursor < self.uids.len() && self.uids[*cursor] < uid {
            *cursor += 1;
        }
        (self.uids.get(*cursor) == Some(&uid)).then_some(*cursor)
    }

    #[inline]
    pub fn get(&self, uid: EntityId) -> Option<&T> {
        self.row(uid).map(|r| &self.rows[r])
    }

    #[inline]
    pub fn get_mut(&mut self, uid: EntityId) -> Option<&mut T> {
        self.row(uid).map(|r| &mut self.rows[r])
    }

    /// Row `row` and its uid.
    #[inline]
    pub fn at(&self, row: usize) -> (EntityId, &T) {
        (self.uids[row], &self.rows[row])
    }

    /// Row `row` and its uid, mutably.
    #[inline]
    pub fn at_mut(&mut self, row: usize) -> (EntityId, &mut T) {
        (self.uids[row], &mut self.rows[row])
    }

    /// Every row with its uid, in uid order.
    pub fn iter(&self) -> impl Iterator<Item = (EntityId, &T)> {
        self.uids.iter().copied().zip(&self.rows)
    }

    /// Every row with its uid, in uid order, mutably.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (EntityId, &mut T)> {
        self.uids.iter().copied().zip(&mut self.rows)
    }

    fn insert(&mut self, uid: EntityId, value: T) {
        self.generation = next_generation();
        if self.uids.last().is_none_or(|&last| last < uid) {
            self.row_of.insert(uid, self.rows.len() as u32);
            self.uids.push(uid);
            self.rows.push(value);
            return;
        }
        let at = self
            .uids
            .binary_search(&uid)
            .expect_err("a uid is in a table once");
        self.uids.insert(at, uid);
        self.rows.insert(at, value);
        self.renumber_from(at);
    }

    fn remove(&mut self, uid: EntityId) -> Option<T> {
        let row = self.row_of.remove(uid)? as usize;
        self.generation = next_generation();
        self.uids.remove(row);
        let value = self.rows.remove(row);
        self.renumber_from(row);
        Some(value)
    }

    /// Makes room for `n` more rows.
    fn reserve(&mut self, n: usize) {
        self.uids.reserve_exact(n);
        self.rows.reserve_exact(n);
    }

    /// Finds rows by uid for a walk over ascending uids beginning at
    /// `first`, moving along the table with it.
    fn walk_from<'a>(&'a self, first: Option<EntityId>) -> impl FnMut(EntityId) -> Option<&'a T> {
        let mut at = first.map_or(0, |first| self.uids.partition_point(|&uid| uid < first));
        move |uid| {
            // (Every row is of an entity, so none is passed over.)
            let found = self.uids.get(at) == Some(&uid);
            let row = at;
            at += usize::from(found);
            found.then(|| &self.rows[row])
        }
    }

    fn renumber_from(&mut self, row: usize) {
        for (r, &uid) in self.uids.iter().enumerate().skip(row) {
            self.row_of.insert(uid, r as u32);
        }
    }
}

/// A component kind, for [`EntityManager::with`] (upstream's
/// `getAllWithComponent` / a system's `allEntities`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Component {
    Belt,
    ItemAcceptor,
    ItemEjector,
    Storage,
    UndergroundBelt,
    Miner,
    ItemProcessor,
    Hub,
    WiredPins,
    Wire,
    WireTunnel,
    ConstantSignal,
    Lever,
    LogicGate,
    BeltReader,
    Filter,
    Display,
    GoalAcceptor,
    ItemProducer,
}

impl Component {
    pub const ALL: [Component; 19] = [
        Component::Belt,
        Component::ItemAcceptor,
        Component::ItemEjector,
        Component::Storage,
        Component::UndergroundBelt,
        Component::Miner,
        Component::ItemProcessor,
        Component::Hub,
        Component::WiredPins,
        Component::Wire,
        Component::WireTunnel,
        Component::ConstantSignal,
        Component::Lever,
        Component::LogicGate,
        Component::BeltReader,
        Component::Filter,
        Component::Display,
        Component::GoalAcceptor,
        Component::ItemProducer,
    ];
}

impl Entity {
    /// Whether the entity has the component.
    pub fn has(&self, c: Component) -> bool {
        match c {
            Component::Belt => self.belt.is_some(),
            Component::ItemAcceptor => self.item_acceptor.is_some(),
            Component::ItemEjector
            | Component::Storage
            | Component::ItemProcessor
            | Component::UndergroundBelt
            | Component::Miner => {
                unreachable!("kept in the entity manager's tables")
            }
            Component::Hub => self.hub,
            Component::WiredPins => self.wired_pins().is_some(),
            Component::Wire => self.wire().is_some(),
            Component::WireTunnel => self.wire_tunnel().is_some(),
            Component::ConstantSignal => self.constant_signal().is_some(),
            Component::Lever => self.lever().is_some(),
            Component::LogicGate => self.logic_gate().is_some(),
            Component::BeltReader => self.belt_reader().is_some(),
            Component::Filter => self.filter().is_some(),
            Component::Display => self.display,
            Component::GoalAcceptor => self.goal_acceptor().is_some(),
            Component::ItemProducer => self.item_producer,
        }
    }
}

/// Hashes a uid by multiplying it (uids are small, distinct integers).
#[derive(Default, Clone, Copy)]
pub struct UidHasher(u64);

impl std::hash::Hasher for UidHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(8) ^ b as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0 ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// A hash map builder for uid keys.
pub type BuildUidHasher = BuildHasherDefault<UidHasher>;

type UidMap<V> = HashMap<EntityId, V, BuildUidHasher>;

/// Slot numbers by uid: an array indexed by uid (uids are handed out one
/// by one from 10000; other ports' saves start them at 1), with a hash map
/// for any uid past it (a savegame's odd uids).
#[derive(Debug, Clone, Default)]
pub(crate) struct UidIndex {
    dense: Vec<u32>,
    sparse: UidMap<u32>,
    len: usize,
}

impl UidIndex {
    const BASE: u64 = 0;
    /// The most uids the array covers (16 MB of slot numbers).
    const MAX_DENSE: u64 = 1 << 22;
    const NONE: u32 = u32::MAX;

    fn dense_index(uid: EntityId) -> Option<usize> {
        uid.0
            .checked_sub(Self::BASE)
            .filter(|&i| i < Self::MAX_DENSE)
            .map(|i| i as usize)
    }

    #[inline]
    pub(crate) fn get(&self, uid: EntityId) -> Option<u32> {
        match Self::dense_index(uid) {
            Some(i) => self.dense.get(i).copied().filter(|&s| s != Self::NONE),
            None => self.sparse.get(&uid).copied(),
        }
    }

    fn contains(&self, uid: EntityId) -> bool {
        self.get(uid).is_some()
    }

    pub(crate) fn insert(&mut self, uid: EntityId, slot: u32) {
        let fresh = match Self::dense_index(uid) {
            Some(i) => {
                if i >= self.dense.len() {
                    self.dense.resize(i + 1, Self::NONE);
                }
                std::mem::replace(&mut self.dense[i], slot) == Self::NONE
            }
            None => self.sparse.insert(uid, slot).is_none(),
        };
        if fresh {
            self.len += 1;
        }
    }

    /// Every uid present, dense ones first, ascending.
    pub(crate) fn uids(&self) -> Vec<EntityId> {
        let mut out: Vec<EntityId> = (0..self.dense.len())
            .filter(|&i| self.dense[i] != Self::NONE)
            .map(|i| EntityId(i as u64 + Self::BASE))
            .collect();
        let mut sparse: Vec<EntityId> = self.sparse.keys().copied().collect();
        sparse.sort();
        out.extend(sparse);
        out
    }

    pub(crate) fn remove(&mut self, uid: EntityId) -> Option<u32> {
        let old = match Self::dense_index(uid) {
            Some(i) => self
                .dense
                .get_mut(i)
                .map(|s| std::mem::replace(s, Self::NONE))
                .filter(|&s| s != Self::NONE),
            None => self.sparse.remove(&uid),
        };
        if old.is_some() {
            self.len -= 1;
        }
        old
    }

    fn clear(&mut self) {
        self.dense.fill(Self::NONE);
        self.sparse.clear();
        self.len = 0;
    }
}

/// `EntityManager`: owns all registered entities.
///
/// Upstream keeps entities in a `Map<uid, Entity>` and each system keeps its
/// entities sorted by uid (`GameSystemWithFilter.allEntities`). Here the
/// entities sit in one array in uid order (a removed entity leaves a hole
/// until the next compaction), found by uid through a hash map, with a
/// uid-sorted list of ids per component, so a system visits only its own
/// entities, in upstream's order.
#[derive(Debug, Clone)]
pub struct EntityManager {
    /// The entities in uid order; `None` where one was removed.
    slots: Vec<Option<Entity>>,
    /// The uid of each slot (also the removed ones'), ascending.
    slot_uids: Vec<EntityId>,
    slot_of: UidIndex,
    /// Per component (in [`Component::ALL`] order), the uids having it,
    /// ascending.
    /// (Empty for the three kept in tables.)
    by_component: [Vec<EntityId>; Component::ALL.len()],
    pub ejectors: Table<ItemEjector>,
    pub processors: Table<ItemProcessor>,
    pub storages: Table<Storage>,
    pub undergrounds: Table<UndergroundBelt>,
    pub miners: Table<Miner>,
    next_uid: u64,
}

impl Default for EntityManager {
    fn default() -> Self {
        EntityManager {
            slots: Vec::new(),
            slot_uids: Vec::new(),
            slot_of: UidIndex::default(),
            by_component: Default::default(),
            ejectors: Table::default(),
            processors: Table::default(),
            storages: Table::default(),
            undergrounds: Table::default(),
            miners: Table::default(),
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
    ///
    /// The entity's components must be set before it is registered: a
    /// component's presence is indexed here (its contents may change later).
    pub fn register(&mut self, building: Building, uid: EntityId) {
        assert!(
            !self.slot_of.contains(uid),
            "Entity uid already taken: {}",
            uid.0
        );
        let Building {
            mut entity,
            item_ejector,
            item_processor,
            storage,
            underground_belt,
            miner,
        } = building;
        entity.uid = uid;
        for (i, c) in Component::ALL.into_iter().enumerate() {
            if !Self::IN_TABLES.contains(&c) && entity.has(c) {
                sorted_insert(&mut self.by_component[i], uid);
            }
        }
        if let Some(e) = item_ejector {
            self.ejectors.insert(uid, e);
        }
        if let Some(p) = item_processor {
            self.processors.insert(uid, p);
        }
        if let Some(mut s) = storage {
            // The new entity's pins hold whatever they were made with.
            s.pins_written = PinsWritten(None);
            self.storages.insert(uid, s);
        }
        if let Some(u) = underground_belt {
            self.undergrounds.insert(uid, u);
        }
        if let Some(m) = miner {
            self.miners.insert(uid, m);
        }
        if self.slot_uids.last().is_none_or(|&last| last < uid) {
            self.slot_of.insert(uid, self.slots.len() as u32);
            self.slots.push(Some(entity));
            self.slot_uids.push(uid);
        } else {
            // A uid below the last one (a savegame listing entities out of
            // order): insert in place and renumber the slots after it.
            let at = match self.slot_uids.binary_search(&uid) {
                Ok(at) => {
                    // A removed entity's hole with this uid.
                    self.slots[at] = Some(entity);
                    self.slot_of.insert(uid, at as u32);
                    return;
                }
                Err(at) => at,
            };
            self.slots.insert(at, Some(entity));
            self.slot_uids.insert(at, uid);
            for (i, slot) in self.slots.iter().enumerate().skip(at) {
                if let Some(e) = slot {
                    self.slot_of.insert(e.uid, i as u32);
                }
            }
        }
    }

    /// Removes the entity (the `processDestroyList` step); the caller
    /// dispatches `entityDestroyed` with the returned entity.
    pub fn unregister(&mut self, uid: EntityId) -> Option<Building> {
        let slot = self.slot_of.remove(uid)? as usize;
        let entity = self.slots[slot].take().expect("a slot in the map is full");
        let building = Building {
            entity,
            item_ejector: self.ejectors.remove(uid),
            item_processor: self.processors.remove(uid),
            storage: self.storages.remove(uid),
            underground_belt: self.undergrounds.remove(uid),
            miner: self.miners.remove(uid),
        };
        let entity = &building.entity;
        for (i, c) in Component::ALL.into_iter().enumerate() {
            if !Self::IN_TABLES.contains(&c) && entity.has(c) {
                let list = &mut self.by_component[i];
                if let Ok(at) = list.binary_search(&uid) {
                    list.remove(at);
                }
            }
        }
        // Compact once at least half the slots are holes.
        let holes = self.slots.len() - self.slot_of.len;
        if holes >= 64 && holes * 2 >= self.slots.len() {
            self.compact();
        }
        Some(building)
    }

    /// The components kept in tables rather than on the entity.
    const IN_TABLES: [Component; 5] = [
        Component::ItemEjector,
        Component::ItemProcessor,
        Component::Storage,
        Component::UndergroundBelt,
        Component::Miner,
    ];

    /// Whether the registered entity has component `c`.
    pub fn has(&self, uid: EntityId, c: Component) -> bool {
        match c {
            Component::ItemEjector => self.ejectors.row(uid).is_some(),
            Component::ItemProcessor => self.processors.row(uid).is_some(),
            Component::Storage => self.storages.row(uid).is_some(),
            Component::UndergroundBelt => self.undergrounds.row(uid).is_some(),
            Component::Miner => self.miners.row(uid).is_some(),
            c => self.get(uid).is_some_and(|e| e.has(c)),
        }
    }

    /// A copy of the whole registered building (blueprints, saves).
    pub fn building(&self, uid: EntityId) -> Option<Building> {
        Some(Building {
            entity: self.get(uid)?.clone(),
            item_ejector: self.ejectors.get(uid).cloned(),
            item_processor: self.processors.get(uid).cloned(),
            storage: self.storages.get(uid).copied(),
            underground_belt: self.undergrounds.get(uid).cloned(),
            miner: self.miners.get(uid).cloned(),
        })
    }

    /// The registered building, entity and table components.
    pub fn building_ref(&self, uid: EntityId) -> Option<BuildingRef<'_>> {
        Some(BuildingRef {
            entity: self.get(uid)?,
            item_ejector: self.ejectors.get(uid),
            item_processor: self.processors.get(uid),
            storage: self.storages.get(uid),
            underground_belt: self.undergrounds.get(uid),
            miner: self.miners.get(uid),
        })
    }

    /// Every building in upstream iteration order, entity and table
    /// components.
    pub fn buildings(&self) -> impl Iterator<Item = BuildingRef<'_>> {
        self.iter().map(|entity| BuildingRef {
            entity,
            item_ejector: self.ejectors.get(entity.uid),
            item_processor: self.processors.get(entity.uid),
            storage: self.storages.get(entity.uid),
            underground_belt: self.undergrounds.get(entity.uid),
            miner: self.miners.get(entity.uid),
        })
    }

    #[inline]
    pub fn ejector(&self, uid: EntityId) -> Option<&ItemEjector> {
        self.ejectors.get(uid)
    }

    /// (A machine or storage changed by hand between ticks may sleep
    /// through the change: call `World::machine_wake_all` after.)
    #[inline]
    pub fn ejector_mut(&mut self, uid: EntityId) -> Option<&mut ItemEjector> {
        self.ejectors.get_mut(uid)
    }

    #[inline]
    pub fn processor(&self, uid: EntityId) -> Option<&ItemProcessor> {
        self.processors.get(uid)
    }

    /// (A machine or storage changed by hand between ticks may sleep
    /// through the change: call `World::machine_wake_all` after.)
    #[inline]
    pub fn processor_mut(&mut self, uid: EntityId) -> Option<&mut ItemProcessor> {
        self.processors.get_mut(uid)
    }

    #[inline]
    pub fn storage(&self, uid: EntityId) -> Option<&Storage> {
        self.storages.get(uid)
    }

    /// (A machine or storage changed by hand between ticks may sleep
    /// through the change: call `World::machine_wake_all` after.)
    #[inline]
    pub fn storage_mut(&mut self, uid: EntityId) -> Option<&mut Storage> {
        self.storages.get_mut(uid)
    }

    #[inline]
    pub fn underground(&self, uid: EntityId) -> Option<&UndergroundBelt> {
        self.undergrounds.get(uid)
    }

    #[inline]
    pub fn underground_mut(&mut self, uid: EntityId) -> Option<&mut UndergroundBelt> {
        self.undergrounds.get_mut(uid)
    }

    #[inline]
    pub fn miner(&self, uid: EntityId) -> Option<&Miner> {
        self.miners.get(uid)
    }

    #[inline]
    pub fn miner_mut(&mut self, uid: EntityId) -> Option<&mut Miner> {
        self.miners.get_mut(uid)
    }

    /// The entities and the tables, mutably and apart.
    pub fn split_mut(&mut self) -> SplitMut<'_> {
        SplitMut {
            entities: EntitiesMut {
                slots: &mut self.slots,
                slot_of: &self.slot_of,
            },
            ejectors: &mut self.ejectors,
            processors: &mut self.processors,
            storages: &mut self.storages,
            undergrounds: &mut self.undergrounds,
            miners: &mut self.miners,
        }
    }

    /// The entity and its table components, all mutably at once.
    pub fn parts_mut(&mut self, uid: EntityId) -> Option<PartsMut<'_>> {
        let slot = self.slot_of.get(uid)?;
        Some(PartsMut {
            entity: self.slots[slot as usize].as_mut()?,
            item_ejector: self.ejectors.get_mut(uid),
            item_processor: self.processors.get_mut(uid),
            storage: self.storages.get_mut(uid),
            underground_belt: self.undergrounds.get_mut(uid),
            miner: self.miners.get_mut(uid),
        })
    }

    /// Drops the holes left by removed entities.
    fn compact(&mut self) {
        let slots = std::mem::take(&mut self.slots);
        self.slot_uids.clear();
        self.slot_of.clear();
        for e in slots.into_iter().flatten() {
            self.slot_of.insert(e.uid, self.slots.len() as u32);
            self.slot_uids.push(e.uid);
            self.slots.push(Some(e));
        }
    }

    /// `findByUid(uid, false)`.
    #[inline]
    pub fn get(&self, uid: EntityId) -> Option<&Entity> {
        let slot = self.slot_of.get(uid)?;
        self.slots[slot as usize].as_ref()
    }

    #[inline]
    pub fn get_mut(&mut self, uid: EntityId) -> Option<&mut Entity> {
        let slot = self.slot_of.get(uid)?;
        self.slots[slot as usize].as_mut()
    }

    pub fn len(&self) -> usize {
        self.slot_of.len
    }

    pub fn is_empty(&self) -> bool {
        self.slot_of.len == 0
    }

    /// All entities in upstream iteration order.
    pub fn iter(&self) -> impl Iterator<Item = &Entity> {
        self.slots.iter().flatten()
    }

    /// How many slots there are: the entities and the holes between them.
    pub(crate) fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// The buildings in some of the slots ([`EntityManager::slot_count`]),
    /// for a walk over all of them split between threads.
    pub(crate) fn buildings_in(
        &self,
        slots: std::ops::Range<usize>,
    ) -> impl Iterator<Item = BuildingRef<'_>> {
        // The slots and the tables are in uid order, so the tables are
        // walked alongside.
        let from = self.slot_uids.get(slots.start).copied();
        let mut ejectors = self.ejectors.walk_from(from);
        let mut processors = self.processors.walk_from(from);
        let mut storages = self.storages.walk_from(from);
        let mut undergrounds = self.undergrounds.walk_from(from);
        let mut miners = self.miners.walk_from(from);
        self.slots[slots]
            .iter()
            .flatten()
            .map(move |entity| BuildingRef {
                entity,
                item_ejector: ejectors(entity.uid),
                item_processor: processors(entity.uid),
                storage: storages(entity.uid),
                underground_belt: undergrounds(entity.uid),
                miner: miners(entity.uid),
            })
    }

    /// Makes room for `n` more entities at once (a savegame's), of which so
    /// many have an ejector, a processor, a storage, a tunnel and a miner;
    /// the entities with an eighth on top for what is built next: growing
    /// one by one doubles the array each time it fills, which copies it and
    /// can leave it half empty.
    pub(crate) fn reserve(
        &mut self,
        n: usize,
        [ejectors, processors, storages, undergrounds, miners]: [usize; 5],
    ) {
        let n = n + n / 8;
        self.slots.reserve_exact(n);
        self.slot_uids.reserve_exact(n);
        self.slot_of.dense.reserve(n);
        self.ejectors.reserve(ejectors);
        self.processors.reserve(processors);
        self.storages.reserve(storages);
        self.undergrounds.reserve(undergrounds);
        self.miners.reserve(miners);
    }

    /// All entities in upstream iteration order, mutably.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Entity> {
        self.slots.iter_mut().flatten()
    }

    /// The uids of the entities with component `c`, in upstream order (a
    /// system's `allEntities`).
    #[inline]
    pub fn with(&self, c: Component) -> &[EntityId] {
        match c {
            Component::ItemEjector => self.ejectors.uids(),
            Component::ItemProcessor => self.processors.uids(),
            Component::Storage => self.storages.uids(),
            Component::UndergroundBelt => self.undergrounds.uids(),
            Component::Miner => self.miners.uids(),
            c => &self.by_component[c as usize],
        }
    }

    /// The entities with component `c`, mutably, in upstream order.
    pub fn iter_mut_with(&mut self, c: Component) -> impl Iterator<Item = &mut Entity> {
        assert!(!Self::IN_TABLES.contains(&c), "{c:?} is kept in a table");
        let EntityManager {
            slots,
            slot_of,
            by_component,
            ..
        } = self;
        let slots_of = by_component[c as usize]
            .iter()
            .map(|&id| slot_of.get(id).expect("a listed entity exists") as usize);
        PickMut {
            rest: slots.as_mut_slice(),
            offset: 0,
            slots: slots_of,
        }
    }

    /// `getEntitiesWithComponent(BeltComponent)` in upstream order.
    pub fn belt_entities(&self) -> Vec<EntityId> {
        self.with(Component::Belt).to_vec()
    }

    /// The belt component of a registered entity (panics if missing: callers
    /// only ask for entities known to be belts, as upstream does).
    pub fn belt(&self, uid: EntityId) -> &BeltComponent {
        self.get(uid)
            .and_then(|e| e.belt.as_ref())
            .expect("entity is not a belt")
    }

    pub fn belt_mut(&mut self, uid: EntityId) -> &mut BeltComponent {
        self.get_mut(uid)
            .and_then(|e| e.belt.as_mut())
            .expect("entity is not a belt")
    }

    /// Checks the per-component lists against the entities (tests).
    pub fn check_index(&self) {
        for (i, c) in Component::ALL.into_iter().enumerate() {
            if Self::IN_TABLES.contains(&c) {
                continue;
            }
            let expected: Vec<EntityId> = self.iter().filter(|e| e.has(c)).map(|e| e.uid).collect();
            assert_eq!(self.by_component[i], expected, "the {c:?} list");
        }
        for t in [
            self.ejectors.uids(),
            self.processors.uids(),
            self.storages.uids(),
            self.undergrounds.uids(),
            self.miners.uids(),
        ] {
            assert!(t.windows(2).all(|w| w[0] < w[1]));
            assert!(t.iter().all(|&uid| self.get(uid).is_some()));
        }
        for (i, slot) in self.slots.iter().enumerate() {
            if let Some(e) = slot {
                assert_eq!(self.slot_of.get(e.uid), Some(i as u32));
                assert_eq!(self.slot_uids[i], e.uid);
            }
        }
        assert!(self.slot_uids.windows(2).all(|w| w[0] < w[1]));
    }
}

/// Yields the entities in ascending slots, splitting the slice as it goes.
struct PickMut<'a, I> {
    rest: &'a mut [Option<Entity>],
    /// The slot index of `rest[0]`.
    offset: usize,
    slots: I,
}

impl<'a, I: Iterator<Item = usize>> Iterator for PickMut<'a, I> {
    type Item = &'a mut Entity;

    fn next(&mut self) -> Option<&'a mut Entity> {
        let slot = self.slots.next()?;
        let rest = std::mem::take(&mut self.rest);
        let (picked, tail) = rest[slot - self.offset..]
            .split_first_mut()
            .expect("slots ascend");
        self.rest = tail;
        self.offset = slot + 1;
        Some(picked.as_mut().expect("a listed entity exists"))
    }
}

fn sorted_insert(list: &mut Vec<EntityId>, uid: EntityId) {
    if list.last().is_none_or(|&last| last < uid) {
        list.push(uid);
    } else if let Err(at) = list.binary_search(&uid) {
        list.insert(at, uid);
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

    #[test]
    fn tables_keep_uid_order_through_out_of_order_adds_and_removals() {
        use crate::building::{MetaBuilding, Variant};
        let make = |m: MetaBuilding, x: i32| {
            m.create_entity(
                TileVec::new(x, 0),
                Rotation::R0,
                Rotation::R0,
                0,
                Variant::Default,
            )
        };
        let mut em = EntityManager::new();
        // Uids out of order, as a savegame may list them.
        for (uid, m) in [
            (30, MetaBuilding::Storage),
            (10, MetaBuilding::Cutter),
            (20, MetaBuilding::Belt),
            (15, MetaBuilding::Storage),
            (5, MetaBuilding::Trash),
        ] {
            em.register(make(m, uid as i32), EntityId(uid));
        }
        em.check_index();
        let ids = |t: &[EntityId]| t.iter().map(|e| e.0).collect::<Vec<_>>();
        assert_eq!(ids(em.with(Component::Storage)), [15, 30]);
        assert_eq!(ids(em.with(Component::ItemEjector)), [10, 15, 30]);
        assert_eq!(ids(em.with(Component::ItemProcessor)), [5, 10]);
        assert!(em.has(EntityId(30), Component::Storage));
        assert!(!em.has(EntityId(20), Component::ItemEjector));

        em.storage_mut(EntityId(30)).unwrap().stored_count = 7;
        let taken = em.unregister(EntityId(15)).expect("registered");
        assert!(taken.storage.is_some() && taken.item_ejector.is_some());
        em.check_index();
        assert_eq!(ids(em.with(Component::Storage)), [30]);
        assert_eq!(em.storage(EntityId(30)).unwrap().stored_count, 7);
        assert_eq!(em.storages.row(EntityId(30)), Some(0));

        // Back in, with its components.
        em.register(taken, EntityId(15));
        em.check_index();
        assert_eq!(ids(em.with(Component::Storage)), [15, 30]);
        assert_eq!(em.storage(EntityId(30)).unwrap().stored_count, 7);
        let whole = em.building(EntityId(10)).expect("registered");
        assert!(whole.item_processor.is_some() && whole.storage.is_none());
    }
}
