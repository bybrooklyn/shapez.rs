//! The wires layer: the wire components (`components/wire.js`,
//! `wire_tunnel.js`, `wired_pins.js`, `logic_gate.js`, `constant_signal.js`,
//! `lever.js`, `belt_reader.js`, `filter.js`) and the systems that move
//! signals: `systems/wire.js` (networks), `wired_pins.js` (placement
//! checks), `constant_signal.js`, `lever.js`, `logic_gate.js`,
//! `belt_reader.js` and `filter.js`.
//!
//! # Networks
//!
//! Upstream links wires and pins to `WireNetwork` objects. A network is
//! found from every unlinked logical ejector by a depth-first search over
//! wires (of one variant), pins facing each other and tunnels; it is kept
//! when it has a provider and anything else, and every member is unlinked
//! again otherwise.
//!
//! When something wire-relevant is added, removed or changed, upstream
//! empties its network list but leaves the members' links alone until the
//! next recompute. Buildings that update earlier in the tick (the filter,
//! the quad painter) still read those stale networks, with the values they
//! had. Here networks live in an arena ([`WireSystem::networks`]) that is
//! only cleared by a recompute, so stale links keep pointing at the old
//! network, as upstream's object references do.

use crate::building::{MetaBuilding, Variant, building_data, code_from_building_data};
use crate::color::Color;
use crate::ejector::StaleArea;
use crate::entity::{Entity, EntityId, EntityManager};
use crate::geometry::{Direction, Rotation, TileRect, TileVec};
use crate::item::Item;
use crate::map::{BaseMap, Layer};
use crate::shape::{Part, Shape};
use crate::world::World;

/// An index into [`WireSystem::networks`].
pub type NetId = usize;

/// `enumPinSlotType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinType {
    /// `logicalEjector`: writes its value into the network.
    Ejector,
    /// `logicalAcceptor`: reads the network's value.
    Acceptor,
}

impl PinType {
    pub fn name(self) -> &'static str {
        match self {
            PinType::Ejector => "logicalEjector",
            PinType::Acceptor => "logicalAcceptor",
        }
    }
}

/// A pin slot's layout: local tile, local direction, type.
pub type PinLayout = (TileVec, Direction, PinType);

/// `WirePinSlot`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinSlot {
    pub pos: TileVec,
    pub direction: Direction,
    pub kind: PinType,
    /// The value an ejector writes (saved).
    pub value: Option<Item>,
    pub linked_network: Option<NetId>,
}

/// `WiredPinsComponent`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WiredPins {
    pub slots: Vec<PinSlot>,
}

impl WiredPins {
    pub fn new(layout: &[PinLayout]) -> WiredPins {
        let mut pins = WiredPins::default();
        pins.set_slots(layout);
        pins
    }

    /// `setSlots(slots)`: values and links start empty.
    pub fn set_slots(&mut self, layout: &[PinLayout]) {
        self.slots = layout
            .iter()
            .map(|&(pos, direction, kind)| PinSlot {
                pos,
                direction,
                kind,
                value: None,
                linked_network: None,
            })
            .collect();
    }
}

/// `enumWireType`: the shape of a wire tile (its rotation variant).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireType {
    Forward,
    Turn,
    Split,
    Cross,
}

impl WireType {
    /// `arrayWireRotationVariantToType`.
    pub const BY_ROTATION_VARIANT: [WireType; 4] = [
        WireType::Forward,
        WireType::Turn,
        WireType::Split,
        WireType::Cross,
    ];

    pub fn name(self) -> &'static str {
        match self {
            WireType::Forward => "forward",
            WireType::Turn => "turn",
            WireType::Split => "split",
            WireType::Cross => "cross",
        }
    }

    pub fn rotation_variant(self) -> u8 {
        self as u8
    }
}

/// `enumWireVariant`: wires only connect to wires of their own variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireVariant {
    First,
    Second,
}

impl WireVariant {
    /// `enumWireVariantToVariant`.
    pub fn from_building_variant(variant: Variant) -> WireVariant {
        if variant == Variant::Second {
            WireVariant::Second
        } else {
            WireVariant::First
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            WireVariant::First => "first",
            WireVariant::Second => "second",
        }
    }
}

/// `WireComponent`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wire {
    pub wire_type: WireType,
    pub variant: WireVariant,
    pub linked_network: Option<NetId>,
}

/// `WireTunnelComponent`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WireTunnel {
    pub linked_networks: Vec<NetId>,
}

/// `enumLogicGateType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogicGateType {
    And,
    Not,
    Xor,
    Or,
    Transistor,
    Analyzer,
    Rotator,
    Unstacker,
    Cutter,
    Compare,
    Stacker,
    Painter,
}

impl LogicGateType {
    pub fn name(self) -> &'static str {
        match self {
            LogicGateType::And => "and",
            LogicGateType::Not => "not",
            LogicGateType::Xor => "xor",
            LogicGateType::Or => "or",
            LogicGateType::Transistor => "transistor",
            LogicGateType::Analyzer => "analyzer",
            LogicGateType::Rotator => "rotator",
            LogicGateType::Unstacker => "unstacker",
            LogicGateType::Cutter => "cutter",
            LogicGateType::Compare => "compare",
            LogicGateType::Stacker => "stacker",
            LogicGateType::Painter => "painter",
        }
    }
}

/// `readerAnalyzeIntervalSeconds`.
pub const READER_ANALYZE_INTERVAL_SECONDS: f64 = 10.0;

/// `BeltReaderComponent`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BeltReader {
    /// When items passed, in game seconds (the last ten seconds).
    pub last_item_times: Vec<f64>,
    /// The item that passed last (saved).
    pub last_item: Option<Item>,
    /// Items per second, as last computed.
    pub last_throughput: f64,
    pub last_throughput_computation: f64,
}

/// A `PendingFilterItem`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingFilterItem {
    pub item: Item,
    pub progress: f64,
}

/// `FilterComponent`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Filter {
    pub pending_items_to_leave_through: Vec<PendingFilterItem>,
    pub pending_items_to_reject: Vec<PendingFilterItem>,
}

/// `MAX_ITEMS_IN_QUEUE` of the filter system.
const FILTER_MAX_ITEMS_IN_QUEUE: usize = 2;

/// `WireNetwork`. Members are named by entity and pin slot index.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WireNetwork {
    pub providers: Vec<(EntityId, usize)>,
    pub receivers: Vec<(EntityId, usize)>,
    pub all_slots: Vec<(EntityId, usize)>,
    pub tunnels: Vec<EntityId>,
    pub wires: Vec<EntityId>,
    pub current_value: Option<Item>,
    pub value_conflict: bool,
}

impl WireNetwork {
    /// `hasValue()`.
    pub fn has_value(&self) -> bool {
        self.current_value.is_some() && !self.value_conflict
    }
}

/// `WireSystem`'s state.
#[derive(Debug, Clone, PartialEq)]
pub struct WireSystem {
    /// Every network of the last recompute (the arena that links index).
    /// Upstream's `networks` list is this while `needs_recompute` is false
    /// and empty while it is true.
    pub networks: Vec<WireNetwork>,
    pub needs_recompute: bool,
    /// `staleArea`: wires around here may need a new shape.
    pub stale_area: StaleArea,
}

impl Default for WireSystem {
    fn default() -> Self {
        WireSystem {
            networks: Vec::new(),
            needs_recompute: true,
            stale_area: StaleArea::default(),
        }
    }
}

impl WireSystem {
    /// Upstream's `networks.length`.
    pub fn active_network_count(&self) -> usize {
        if self.needs_recompute {
            0
        } else {
            self.networks.len()
        }
    }

    pub fn network(&self, id: NetId) -> &WireNetwork {
        &self.networks[id]
    }

    /// The network of a pin slot.
    pub fn slot_network(&self, pins: &WiredPins, slot: usize) -> Option<&WireNetwork> {
        pins.slots[slot].linked_network.map(|n| &self.networks[n])
    }

    /// Whether each of the first four pins' networks carries a truthy value
    /// (the quad painter's wire inputs:
    /// `network && network.hasValue() && isTruthyItem(network.currentValue)`).
    pub fn truthy_inputs(&self, pins: Option<&WiredPins>) -> [bool; 4] {
        let mut on = [false; 4];
        if let Some(pins) = pins {
            for (i, o) in on.iter_mut().enumerate().take(pins.slots.len()) {
                *o = is_truthy_item(self.slot_value(pins, i).as_ref());
            }
        }
        on
    }

    /// `network && network.hasValue() ? network.currentValue : null`.
    pub fn slot_value(&self, pins: &WiredPins, slot: usize) -> Option<Item> {
        self.slot_network(pins, slot)
            .filter(|n| n.has_value())
            .and_then(|n| n.current_value)
    }
}

/// `isTruthyItem(item)`.
pub fn is_truthy_item(item: Option<&Item>) -> bool {
    match item {
        None => false,
        Some(Item::Boolean(b)) => *b,
        Some(_) => true,
    }
}

/// `isEntityRelevantForWires(entity)`.
pub fn is_relevant_for_wires(entity: &Entity) -> bool {
    entity.wire.is_some() || entity.wired_pins.is_some() || entity.wire_tunnel.is_some()
}

/// `fastArrayDeleteValueIfContained`: swap-remove.
fn fast_delete_value(list: &mut Vec<NetId>, value: NetId) {
    if let Some(i) = list.iter().position(|&v| v == value) {
        list.swap_remove(i);
    }
}

/// `computeOptimalDirectionAndRotationVariantAtTile` of the wire: the
/// rotation and wire type from which of the four edges connect.
pub fn wire_rotation_from_edges(
    top: bool,
    right: bool,
    bottom: bool,
    left: bool,
) -> (Rotation, u8) {
    let flag = (if top { 0x1000 } else { 0 })
        | (if right { 0x100 } else { 0 })
        | (if bottom { 0x10 } else { 0 })
        | (if left { 0x1 } else { 0 });
    let (wire_type, rotation): (WireType, i32) = match flag {
        0x0001 => (WireType::Forward, 90),
        0x0011 => (WireType::Turn, 90),
        0x0100 => (WireType::Forward, 90),
        0x0101 => (WireType::Forward, 90),
        0x0110 => (WireType::Turn, 0),
        0x0111 => (WireType::Split, 0),
        0x1001 => (WireType::Turn, 180),
        0x1011 => (WireType::Split, 90),
        0x1100 => (WireType::Turn, -90),
        0x1101 => (WireType::Split, 180),
        0x1110 => (WireType::Split, -90),
        0x1111 => (WireType::Cross, 0),
        _ => (WireType::Forward, 0),
    };
    let degrees = (rotation + 3600) % 360;
    (
        Rotation::from_degrees(degrees).expect("a quarter turn"),
        wire_type.rotation_variant(),
    )
}

/// `GameLogic.computeWireEdgeStatus({ wireVariant, tile, edge })`: whether
/// a wire at `tile` connects to whatever is past `edge`.
pub fn compute_wire_edge_status(
    map: &BaseMap,
    entities: &EntityManager,
    tile: TileVec,
    wire_variant: WireVariant,
    edge: Direction,
) -> bool {
    let target = tile + edge.to_vector();
    for id in map.layers_contents_multiple_xy(target.x, target.y) {
        let entity = entities.get(id).expect("map entity");
        let Some(pins) = &entity.wired_pins else {
            continue;
        };
        let sm = &entity.static_map;
        for slot in &pins.slots {
            if sm.local_tile_to_world(slot.pos) == target
                && sm.local_direction_to_world(slot.direction) == edge.inverted()
            {
                return true;
            }
        }
    }
    let Some(id) = map.layer_content_xy(target.x, target.y, Layer::Wires) else {
        return false;
    };
    let entity = entities.get(id).expect("map entity");
    if entity.wire_tunnel.is_some() {
        return true;
    }
    match &entity.wire {
        Some(wire) => wire.variant == wire_variant,
        None => false,
    }
}

/// `MetaWireBuilding.computeOptimalDirectionAndRotationVariantAtTile`.
pub fn wire_optimal_direction(
    map: &BaseMap,
    entities: &EntityManager,
    tile: TileVec,
    variant: Variant,
) -> (Rotation, u8) {
    let v = WireVariant::from_building_variant(variant);
    let edge = |d| compute_wire_edge_status(map, entities, tile, v, d);
    wire_rotation_from_edges(
        edge(Direction::Top),
        edge(Direction::Right),
        edge(Direction::Bottom),
        edge(Direction::Left),
    )
}

impl World {
    /// `WiredPinsSystem.prePlacementCheck(entity, offset)`: whether pins
    /// veto the placement.
    pub(crate) fn pins_block_placement(&self, entity: &Entity) -> bool {
        let rect = entity.static_map.tile_space_bounds();
        if entity.layer == Layer::Wires {
            for x in rect.x..rect.right() {
                for y in rect.y..rect.bottom() {
                    for id in self.map.layers_contents_multiple_xy(x, y) {
                        let other = self.entities.get(id).expect("map entity");
                        let Some(pins) = &other.wired_pins else {
                            continue;
                        };
                        let data = building_data(other.static_map.code);
                        if data
                            .meta
                            .is_replaceable(data.variant, data.rotation_variant)
                        {
                            continue;
                        }
                        if pins.slots.iter().any(|s| {
                            other.static_map.local_tile_to_world(s.pos) == TileVec::new(x, y)
                        }) {
                            return true;
                        }
                    }
                }
            }
        }
        self.entity_pins_collide(entity)
    }

    /// `WiredPinsSystem.checkEntityPinsCollide(entity)`.
    fn entity_pins_collide(&self, entity: &Entity) -> bool {
        let Some(pins) = &entity.wired_pins else {
            return false;
        };
        pins.slots.iter().any(|slot| {
            let p = entity.static_map.local_tile_to_world(slot.pos);
            self.map
                .layer_content_xy(p.x, p.y, Layer::Wires)
                .is_some_and(|id| {
                    let data =
                        building_data(self.entities.get(id).expect("map entity").static_map.code);
                    !data
                        .meta
                        .is_replaceable(data.variant, data.rotation_variant)
                })
        })
    }

    /// `WiredPinsSystem.freeEntityAreaBeforeBuild(entity)`: removes the
    /// (replaceable) wires-layer buildings under the entity's pins.
    pub(crate) fn pins_free_area_before_build(&mut self, entity: &Entity) {
        let Some(pins) = &entity.wired_pins else {
            return;
        };
        for slot in &pins.slots {
            let p = entity.static_map.local_tile_to_world(slot.pos);
            if let Some(id) = self.map.layer_content_xy(p.x, p.y, Layer::Wires) {
                let data =
                    building_data(self.entities.get(id).expect("map entity").static_map.code);
                assert!(
                    data.meta
                        .is_replaceable(data.variant, data.rotation_variant),
                    "Tried to replace non-repleaceable entity for pins"
                );
                assert!(
                    self.try_delete_building(id),
                    "Tried to replace non-repleaceable entity for pins #2"
                );
            }
        }
    }

    /// The wire system's entity listeners (`queuePlacementUpdate` and
    /// `queueRecomputeIfWire`). `added_or_destroyed` is false for
    /// `entityChanged`, which only queues a recompute.
    pub(crate) fn wires_on_entity_signal(&mut self, entity: &Entity, added_or_destroyed: bool) {
        if !self.game_initialized || !is_relevant_for_wires(entity) {
            return;
        }
        if added_or_destroyed {
            self.wires.stale_area.invalidate(
                entity
                    .static_map
                    .tile_space_bounds()
                    .expanded_in_all_directions(1),
            );
        }
        // queueRecomputeIfWire: the links stay until the recompute.
        self.wires.needs_recompute = true;
    }

    /// `WireSystem.updateSurroundingWirePlacement(affectedArea)`.
    fn update_surrounding_wire_placement(&mut self, area: TileRect) {
        for x in area.x..area.right() {
            for y in area.y..area.bottom() {
                for id in self.map.layers_contents_multiple_xy(x, y) {
                    let entity = self.entities.get(id).expect("map entity");
                    let Some(wire) = entity.wire else {
                        continue;
                    };
                    let sm = entity.static_map;
                    let variant = building_data(sm.code).variant;
                    let (rotation, rotation_variant) = wire_optimal_direction(
                        &self.map,
                        &self.entities,
                        TileVec::new(x, y),
                        variant,
                    );
                    let new_type = WireType::BY_ROTATION_VARIANT[rotation_variant as usize];
                    if sm.rotation != rotation || new_type != wire.wire_type {
                        let entity = self.entities.get_mut(id).expect("map entity");
                        entity.static_map.rotation = rotation;
                        MetaBuilding::Wire.update_variants(
                            entity,
                            None,
                            None,
                            rotation_variant,
                            variant,
                        );
                        entity.static_map.code =
                            code_from_building_data(MetaBuilding::Wire, variant, rotation_variant);
                        self.map.building_changed(x, y);
                        self.on_entity_changed(id);
                    }
                }
            }
        }
    }

    /// `WireSystem.recomputeWiresNetwork()`.
    fn recompute_wires_network(&mut self) {
        self.wires.needs_recompute = false;
        self.wires.networks.clear();
        // Clear all links. Upstream skips this on the first recompute (the
        // one after loading), when there are none yet.
        for entity in self.entities.iter_mut() {
            if let Some(w) = entity.wire.as_mut() {
                w.linked_network = None;
            }
            if let Some(t) = entity.wire_tunnel.as_mut() {
                t.linked_networks.clear();
            }
            if let Some(p) = entity.wired_pins.as_mut() {
                for s in &mut p.slots {
                    s.linked_network = None;
                }
            }
        }
        let pin_entities: Vec<EntityId> = self
            .entities
            .with(crate::entity::Component::WiredPins)
            .to_vec();
        for id in pin_entities {
            let n = self
                .entities
                .get(id)
                .expect("listed")
                .wired_pins
                .as_ref()
                .expect("listed")
                .slots
                .len();
            for k in 0..n {
                let slot = self
                    .entities
                    .get(id)
                    .expect("listed")
                    .wired_pins
                    .as_ref()
                    .expect("listed")
                    .slots[k];
                if slot.kind == PinType::Ejector && slot.linked_network.is_none() {
                    self.find_network_for_ejector(id, k);
                }
            }
        }
    }

    /// `WireSystem.findNetworkForEjector(initialEntity, slot)`.
    fn find_network_for_ejector(&mut self, initial: EntityId, initial_slot: usize) {
        let net = self.wires.networks.len();
        self.wires.networks.push(WireNetwork::default());
        let mut to_visit: Vec<(EntityId, Option<usize>)> = vec![(initial, Some(initial_slot))];
        let mut variant_mask: Option<WireVariant> = None;

        while let Some((id, slot)) = to_visit.pop() {
            let entity = self.entities.get_mut(id).expect("wire target");
            let sm = entity.static_map;
            let mut search: Option<(TileVec, Vec<Direction>)> = None;
            let network = &mut self.wires.networks[net];

            if let Some(wire) = entity.wire.as_mut() {
                debug_assert!(wire.linked_network.is_none_or(|n| n == net));
                if wire.linked_network.is_none() && variant_mask.is_none_or(|m| m == wire.variant) {
                    wire.linked_network = Some(net);
                    network.wires.push(id);
                    search = Some((sm.origin, Direction::ALL.to_vec()));
                    variant_mask = Some(wire.variant);
                }
            }

            if let Some(pins) = entity.wired_pins.as_mut() {
                let k = slot.expect("No slot set for next entity");
                let s = &mut pins.slots[k];
                debug_assert!(s.linked_network.is_none_or(|n| n == net));
                if s.linked_network.is_none() {
                    match s.kind {
                        PinType::Ejector => network.providers.push((id, k)),
                        PinType::Acceptor => network.receivers.push((id, k)),
                    }
                    network.all_slots.push((id, k));
                    s.linked_network = Some(net);
                    search = Some((
                        sm.local_tile_to_world(s.pos),
                        vec![sm.local_direction_to_world(s.direction)],
                    ));
                }
            }

            if let Some((tile, directions)) = search {
                let targets =
                    self.find_surrounding_wire_targets(tile, &directions, net, variant_mask);
                to_visit.extend(targets);
            }
        }

        let network = &self.wires.networks[net];
        let keep = !network.providers.is_empty()
            && (!network.wires.is_empty()
                || !network.receivers.is_empty()
                || !network.tunnels.is_empty());
        if keep {
            return;
        }
        let network = self.wires.networks.pop().expect("pushed above");
        for id in network.wires {
            self.entities
                .get_mut(id)
                .expect("member")
                .wire
                .as_mut()
                .expect("wire")
                .linked_network = None;
        }
        for id in network.tunnels {
            let tunnel = self
                .entities
                .get_mut(id)
                .expect("member")
                .wire_tunnel
                .as_mut()
                .expect("tunnel");
            fast_delete_value(&mut tunnel.linked_networks, net);
        }
        for (id, k) in network.all_slots {
            self.entities
                .get_mut(id)
                .expect("member")
                .wired_pins
                .as_mut()
                .expect("pins")
                .slots[k]
                .linked_network = None;
        }
    }

    /// `WireSystem.findSurroundingWireTargets(initialTile, directions, network, variantMask)`.
    fn find_surrounding_wire_targets(
        &mut self,
        initial_tile: TileVec,
        directions: &[Direction],
        net: NetId,
        variant_mask: Option<WireVariant>,
    ) -> Vec<(EntityId, Option<usize>)> {
        let mut result = Vec::new();
        for &direction in directions {
            let offset = direction.to_vector();
            let initial_search = initial_tile + offset;
            let mut visited_tunnels: Vec<EntityId> = Vec::new();
            let mut contents: Vec<(EntityId, TileVec)> = self
                .map
                .layers_contents_multiple_xy(initial_search.x, initial_search.y)
                .into_iter()
                .map(|id| (id, initial_search))
                .collect();
            let mut k = 0;
            while k < contents.len() {
                let (id, tile) = contents[k];
                k += 1;
                let entity = self.entities.get(id).expect("map entity");
                if let Some(wire) = &entity.wire
                    && wire.linked_network.is_none()
                    && variant_mask.is_none_or(|m| m == wire.variant)
                {
                    result.push((id, None));
                }
                if let Some(pins) = &entity.wired_pins {
                    let sm = &entity.static_map;
                    for (j, slot) in pins.slots.iter().enumerate() {
                        if sm.local_tile_to_world(slot.pos) != tile {
                            continue;
                        }
                        if sm.local_direction_to_world(slot.direction) != direction.inverted() {
                            continue;
                        }
                        if slot.linked_network.is_none() {
                            result.push((id, Some(j)));
                        }
                    }
                    // Pin slots mean it can be nothing else.
                    continue;
                }
                if entity.wire_tunnel.is_some() {
                    if visited_tunnels.contains(&id) {
                        continue;
                    }
                    let forwarded = entity.static_map.origin + offset;
                    for other in self
                        .map
                        .layers_contents_multiple_xy(forwarded.x, forwarded.y)
                    {
                        contents.push((other, forwarded));
                    }
                    let tunnel = self
                        .entities
                        .get_mut(id)
                        .expect("map entity")
                        .wire_tunnel
                        .as_mut()
                        .expect("checked");
                    if !tunnel.linked_networks.contains(&net) {
                        tunnel.linked_networks.push(net);
                    }
                    let network = &mut self.wires.networks[net];
                    if !network.tunnels.contains(&id) {
                        network.tunnels.push(id);
                    }
                    visited_tunnels.push(id);
                }
            }
        }
        result
    }

    /// `WireSystem.update()`.
    pub(crate) fn wire_update(&mut self) {
        if let Some(area) = self.wires.stale_area.take() {
            self.update_surrounding_wire_placement(area);
        }
        if self.wires.needs_recompute {
            self.recompute_wires_network();
        }
        let wires = &mut self.wires;
        for i in 0..wires.networks.len() {
            let mut conflict = false;
            let mut value: Option<Item> = None;
            for &(id, k) in &wires.networks[i].providers {
                let slot_value = self
                    .entities
                    .get(id)
                    .expect("provider")
                    .wired_pins
                    .as_ref()
                    .expect("pins")
                    .slots[k]
                    .value;
                let Some(v) = value else {
                    value = slot_value;
                    continue;
                };
                let Some(s) = slot_value else {
                    continue;
                };
                if v.equals(&s) {
                    continue;
                }
                conflict = true;
                break;
            }
            let network = &mut wires.networks[i];
            network.value_conflict = conflict;
            network.current_value = if conflict { None } else { value };
        }
    }

    /// `ConstantSignalSystem.update()`.
    pub(crate) fn constant_signal_update(&mut self) {
        for entity in self
            .entities
            .iter_mut_with(crate::entity::Component::ConstantSignal)
        {
            if let (Some(signal), Some(pins)) =
                (&entity.constant_signal, entity.wired_pins.as_mut())
            {
                pins.slots[0].value = *signal;
            }
        }
    }

    /// `LeverSystem.update()`.
    pub(crate) fn lever_update(&mut self) {
        for entity in self.entities.iter_mut_with(crate::entity::Component::Lever) {
            if let Some(toggled) = entity.lever {
                entity.wired_pins.as_mut().expect("lever has pins").slots[0].value =
                    Some(Item::Boolean(toggled));
            }
        }
    }

    /// `LogicGateSystem.update()`.
    pub(crate) fn logic_gate_update(&mut self) {
        let wires = &self.wires;
        for entity in self
            .entities
            .iter_mut_with(crate::entity::Component::LogicGate)
        {
            let Some(gate) = entity.logic_gate else {
                continue;
            };
            let pins = entity.wired_pins.as_mut().expect("logic gate has pins");
            let mut values = Vec::new();
            let mut any_conflict = false;
            for slot in &pins.slots {
                if slot.kind != PinType::Acceptor {
                    continue;
                }
                match slot.linked_network {
                    Some(n) => {
                        let network = &wires.networks[n];
                        if network.value_conflict {
                            any_conflict = true;
                            break;
                        }
                        values.push(network.current_value);
                    }
                    None => values.push(None),
                }
            }
            if any_conflict {
                for slot in &mut pins.slots {
                    if slot.kind == PinType::Ejector {
                        slot.value = None;
                    }
                }
                continue;
            }
            match compute_gate(gate, &values) {
                GateResult::Single(v) => pins.slots[0].value = v,
                GateResult::Pair(a, b) => {
                    let mut results = [a, b].into_iter();
                    for slot in &mut pins.slots {
                        if slot.kind == PinType::Ejector {
                            slot.value = results.next().flatten();
                        }
                    }
                }
            }
        }
    }

    /// `BeltReaderSystem.update()`.
    pub(crate) fn belt_reader_update(&mut self) {
        let now = self.time.now();
        let minimum_time = now - READER_ANALYZE_INTERVAL_SECONDS;
        let minimum_time_for_throughput = now - 1.0;
        for entity in self
            .entities
            .iter_mut_with(crate::entity::Component::BeltReader)
        {
            let Some(reader) = entity.belt_reader.as_mut() else {
                continue;
            };
            while reader
                .last_item_times
                .first()
                .is_some_and(|&t| t < minimum_time)
            {
                reader.last_item_times.remove(0);
            }
            if let Some(pins) = entity.wired_pins.as_mut() {
                pins.slots[1].value = reader.last_item;
                let last = reader.last_item_times.last().copied().unwrap_or(0.0);
                pins.slots[0].value = Some(Item::Boolean(last > minimum_time_for_throughput));
            }
            if now - reader.last_throughput_computation > 0.5 {
                reader.last_throughput_computation = now;
                let throughput = if reader.last_item_times.len() < 2 {
                    0.0
                } else {
                    let mut spacing = 0.0;
                    let mut count = 0.0;
                    for w in reader.last_item_times.windows(2) {
                        spacing += w[1] - w[0];
                        count += 1.0;
                    }
                    1.0 / (spacing / count)
                };
                reader.last_throughput = f64::min(
                    crate::hub_goals::BELT_SPEED_ITEMS_PER_SECOND * 23.9,
                    throughput,
                );
            }
        }
    }

    /// `FilterSystem.update()`.
    pub(crate) fn filter_update(&mut self) {
        let progress = self.tickrate.delta_seconds
            * self.improvements.belt_base_speed()
            * crate::belt::ITEM_SPACING_ON_BELTS;
        let required = 1.0 - progress;
        for i in 0..self.entities.with(crate::entity::Component::Filter).len() {
            let id = self.entities.with(crate::entity::Component::Filter)[i];
            let crate::entity::PartsMut {
                entity,
                item_ejector,
                ..
            } = self.entities.parts_mut(id).expect("listed");
            let Some(filter) = entity.filter.as_mut() else {
                continue;
            };
            let ejector = item_ejector.expect("filter has an ejector");
            let lists = [
                &mut filter.pending_items_to_leave_through,
                &mut filter.pending_items_to_reject,
            ];
            for (slot_index, pending) in lists.into_iter().enumerate() {
                let mut j = 0;
                while j < pending.len() {
                    let next = &mut pending[j];
                    next.progress = f64::min(required, next.progress + progress);
                    if next.progress >= required - 1e-5 && ejector.try_eject(slot_index, next.item)
                    {
                        // Upstream shifts the first item off, whichever was
                        // ejected.
                        pending.remove(0);
                    }
                    j += 1;
                }
            }
        }
    }

    /// `FilterSystem.tryAcceptItem(entity, slot, item)`.
    pub(crate) fn filter_try_accept(&mut self, id: EntityId, item: Item) -> bool {
        let entity = self.entities.get_mut(id).expect("filter");
        let pins = entity.wired_pins.as_ref().expect("filter has pins");
        let Some(network) = self.wires.slot_network(pins, 0) else {
            return false;
        };
        if !network.has_value() {
            return false;
        }
        let value = network.current_value.expect("has a value");
        let filter = entity.filter.as_mut().expect("entity is no filter");
        let list = if value.equals(&Item::Boolean(true)) || value.equals(&item) {
            &mut filter.pending_items_to_leave_through
        } else {
            &mut filter.pending_items_to_reject
        };
        if list.len() >= FILTER_MAX_ITEMS_IN_QUEUE {
            return false;
        }
        list.push(PendingFilterItem {
            item,
            progress: 0.0,
        });
        true
    }
}

/// A logic gate's output: one value for slot 0, or one per ejector slot.
enum GateResult {
    Single(Option<Item>),
    Pair(Option<Item>, Option<Item>),
}

/// The gate operations (`compute_AND` and friends).
fn compute_gate(gate: LogicGateType, p: &[Option<Item>]) -> GateResult {
    use GateResult::{Pair, Single};
    let truthy = |i: usize| is_truthy_item(p.get(i).and_then(|v| v.as_ref()));
    let boolean = |b: bool| Some(Item::Boolean(b));
    let param = |i: usize| p.get(i).copied().flatten();
    let shape = |i: usize| match param(i) {
        Some(Item::Shape(s)) => Some(s),
        _ => None,
    };
    match gate {
        LogicGateType::And => Single(boolean(truthy(0) && truthy(1))),
        LogicGateType::Not => Single(boolean(!truthy(0))),
        LogicGateType::Xor => Single(boolean(truthy(0) != truthy(1))),
        LogicGateType::Or => Single(boolean(truthy(0) || truthy(1))),
        LogicGateType::Transistor => Single(if truthy(0) { param(1) } else { None }),
        LogicGateType::Rotator => Single(shape(0).map(|s| Item::Shape(s.clone_rotate_cw()))),
        LogicGateType::Analyzer => {
            let Some(s) = shape(0) else {
                return Pair(None, None);
            };
            let Some(&lower) = s.layers().first() else {
                return Pair(None, None);
            };
            let Some(top_right) = lower[0] else {
                return Pair(None, None);
            };
            let part = Some(Part {
                sub: top_right.sub,
                color: Color::Uncolored,
            });
            Pair(
                Some(Item::Color(top_right.color)),
                Some(Item::Shape(Shape::from_layers(&[[part; 4]]))),
            )
        }
        LogicGateType::Cutter => {
            let Some(s) = shape(0) else {
                return Pair(None, None);
            };
            let half = |q: &[usize]| {
                let h = s.clone_filtered_by_quadrants(q);
                (!h.is_entirely_empty()).then_some(Item::Shape(h))
            };
            Pair(half(&[2, 3]), half(&[0, 1]))
        }
        LogicGateType::Unstacker => {
            let Some(s) = shape(0) else {
                return Pair(None, None);
            };
            let layers = s.layers();
            let n = layers.len();
            let upper = Shape::from_layers(&layers[n - 1..]);
            let lower = (n > 1).then(|| Item::Shape(Shape::from_layers(&layers[..n - 1])));
            Pair(lower, Some(Item::Shape(upper)))
        }
        LogicGateType::Stacker => match (param(0), param(1)) {
            (Some(Item::Shape(lower)), Some(Item::Shape(upper))) => {
                Single(Some(Item::Shape(lower.clone_and_stack_with(&upper))))
            }
            _ => Single(None),
        },
        LogicGateType::Painter => match (param(0), param(1)) {
            (Some(Item::Shape(s)), Some(Item::Color(c))) => {
                Single(Some(Item::Shape(s.clone_and_paint_with(c))))
            }
            _ => Single(None),
        },
        LogicGateType::Compare => match (param(0), param(1)) {
            (Some(a), Some(b)) => Single(boolean(a.equals(&b))),
            _ => Single(None),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_shapes_follow_upstreams_table() {
        // (top, right, bottom, left) -> (degrees, type)
        let cases = [
            ((false, false, false, false), (0, WireType::Forward)),
            ((false, false, false, true), (90, WireType::Forward)),
            ((false, false, true, true), (90, WireType::Turn)),
            ((true, true, false, false), (270, WireType::Turn)),
            ((true, true, true, false), (270, WireType::Split)),
            ((true, true, true, true), (0, WireType::Cross)),
            ((true, false, true, false), (0, WireType::Forward)),
        ];
        for ((t, r, b, l), (deg, ty)) in cases {
            let (rot, rv) = wire_rotation_from_edges(t, r, b, l);
            assert_eq!(
                (rot.degrees(), WireType::BY_ROTATION_VARIANT[rv as usize]),
                (deg, ty)
            );
        }
    }

    #[test]
    fn truthiness() {
        assert!(!is_truthy_item(None));
        assert!(!is_truthy_item(Some(&Item::Boolean(false))));
        assert!(is_truthy_item(Some(&Item::Boolean(true))));
        assert!(is_truthy_item(Some(&Item::Color(Color::Uncolored))));
    }
}
