//! The savegame dump: upstream `SavegameSerializer.generateDumpFromGameRoot`
//! and `SavegameSerializer.deserialize` plus `GameCore.postLoadHook`.
//!
//! The dump is the plain data inside a savegame file (`currentData.dump`).
//! [`World::to_dump`] writes it with upstream's keys, key order, number
//! rounding (`round4Digits`: floored to four decimals) and omissions (a
//! component whose saved form would be empty is left out), so the dump, and
//! its msgpack bytes, equal upstream's for the same game.
//!
//! [`World::from_dump`] loads a dump the way upstream does, in the same
//! order and with the same consequences: processors forget their ongoing
//! charges and buffered items (only `nextOutputSlot` is saved), production
//! statistics start over, cached links are rebuilt, the logic time budget
//! starts empty, and saved floats are the rounded ones.
//!
//! It refuses every dump upstream refuses or would crash on, with an error
//! that says where the problem is. Where upstream loads a broken dump
//! anyway and only fails later (or silently skips the part it couldn't
//! read), this loader refuses it as well: buildings that overlap, belts that
//! belong to no path or to two, paths whose belts don't connect, entity ids
//! the next placed building would collide with, components a building
//! doesn't have, and component data upstream would skip after an error. A
//! dump upstream wrote never trips these.

use std::collections::HashSet;
use std::fmt;

use super::json;
use super::value::{Object, Value};
use crate::analytics::CountMap;
use crate::building::try_building_data;
use crate::entity::{Entity, EntityId};
use crate::geometry::{Rotation, TileVec, Vec2};
use crate::hub_goals::Improvements;
use crate::item::{Item, ItemData};
use crate::levels::{Reward, UpgradeId, upgrades};
use crate::map::Layer;
use crate::wires::PendingFilterItem;
use crate::world::World;

/// `round4Digits(n)`: `Math.floor(n * 10000) / 10000`, applied by upstream
/// to every saved float, vector and position.
pub fn round4(n: f64) -> f64 {
    (n * 10000.0).floor() / 10000.0
}

/// The largest coordinate a saved building may have. Upstream has no limit;
/// real factories stay within a few thousand tiles of the hub.
pub const MAX_COORDINATE: i32 = 1 << 24;

/// `Number.MAX_SAFE_INTEGER`.
pub(super) const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// Parts of a savegame the simulation doesn't use but a game must keep:
/// the camera, the real-time clock, pinned shapes, waypoints and mod data.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveExtras {
    pub camera: Camera,
    /// `time.realtimeSeconds`: seconds of real time played (the app advances
    /// it; the simulation never reads it).
    pub realtime_seconds: f64,
    /// `pinnedShapes.shapes`: shape keys pinned in the HUD.
    pub pinned_shapes: Vec<String>,
    /// `waypoints.waypoints`, in order (the first is the hub).
    pub waypoints: Vec<Waypoint>,
    /// `modExtraData`: kept as loaded (empty without mods).
    pub mod_extra_data: Object,
    /// `hubGoals.upgradeLevels` entries for upgrades this game doesn't have
    /// (written by mods); kept and saved again, as upstream does.
    pub unknown_upgrade_levels: Vec<(String, u64)>,
}

/// `Camera`'s saved state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub zoom_level: f64,
    /// World-space pixels (32 per tile).
    pub center: Vec2,
}

/// A HUD waypoint (`{ label, center, zoomLevel, layer }`).
#[derive(Debug, Clone, PartialEq)]
pub struct Waypoint {
    /// `null` for the hub's waypoint.
    pub label: Option<String>,
    /// World-space pixels.
    pub center: Vec2,
    pub zoom_level: f64,
    pub layer: Layer,
}

impl Default for SaveExtras {
    /// A new game's: the camera on (-5, 2) tiles at the zoom a 1080-pixel
    /// wide window gets, no real time yet, nothing pinned, and the hub's
    /// waypoint.
    fn default() -> SaveExtras {
        SaveExtras {
            camera: Camera {
                zoom_level: 1.875,
                center: Vec2::new(-160.0, 64.0),
            },
            realtime_seconds: 0.0,
            pinned_shapes: Vec::new(),
            waypoints: vec![Waypoint {
                label: None,
                center: Vec2::new(0.0, 0.0),
                zoom_level: 3.0,
                layer: Layer::Regular,
            }],
            mod_extra_data: Object::new(),
            unknown_upgrade_levels: Vec::new(),
        }
    }
}

/// Why a dump could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError {
    /// Where in the dump, like `entities[3].components.Storage.storedCount`.
    pub path: String,
    pub message: String,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            write!(f, "{}", self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

impl std::error::Error for LoadError {}

type Result<T> = std::result::Result<T, LoadError>;

fn err<T>(path: &str, message: impl Into<String>) -> Result<T> {
    Err(LoadError {
        path: path.to_owned(),
        message: message.into(),
    })
}

// ------------------------------------------------------------------- write

fn vector(x: f64, y: f64) -> Value {
    Object::with_capacity(2)
        .field("x", round4(x).into())
        .field("y", round4(y).into())
        .into()
}

/// `typeItemSingleton.serialize(item)`.
pub fn item_value(item: &Item) -> Value {
    let data: Value = match item {
        Item::Shape(shape) => shape.to_short_key().into(),
        Item::Color(color) => color.name().into(),
        Item::Boolean(b) => Value::Number(if *b { 1.0 } else { 0.0 }),
    };
    Object::with_capacity(2)
        .field("$", item.registry_id().into())
        .field("data", data)
        .into()
}

fn opt_item_value(item: &Option<Item>) -> Value {
    item.as_ref().map_or(Value::Null, item_value)
}

/// The order in which a building's components with saved data were added
/// upstream (`Entity.serialize()` keeps it).
fn component_order(entity: &Entity) -> &'static [&'static str] {
    if entity.belt_reader.is_some() {
        &[
            "StaticMapEntity",
            "WiredPins",
            "ItemEjector",
            "ItemProcessor",
            "BeltReader",
        ]
    } else if entity.filter.is_some() {
        &["StaticMapEntity", "WiredPins", "ItemEjector", "Filter"]
    } else if entity.constant_signal.is_some() {
        &["StaticMapEntity", "WiredPins", "ConstantSignal"]
    } else if entity.lever.is_some() {
        &["StaticMapEntity", "WiredPins", "Lever"]
    } else {
        &[
            "StaticMapEntity",
            "Miner",
            "ItemProcessor",
            "ItemEjector",
            "Storage",
            "UndergroundBelt",
            "WiredPins",
        ]
    }
}

fn pending_filter_items(items: &[PendingFilterItem], number: fn(f64) -> f64) -> Value {
    Value::Array(
        items
            .iter()
            .map(|p| {
                Object::with_capacity(4)
                    .field("item", item_value(&p.item))
                    .field("progress", number(p.progress).into())
                    .into()
            })
            .collect(),
    )
}

/// `Entity.serialize()`: the uid and every component whose saved form is
/// not empty, in the order upstream adds them to the building.
fn entity_value(entity: &Entity) -> Value {
    entity_value_with(entity, round4)
}

/// [`entity_value`] of a building read from a save, whose numbers are
/// rounded already (rounding one again can move it).
pub(super) fn saved_entity_value(entity: &Entity) -> Value {
    entity_value_with(entity, |n| n)
}

fn entity_value_with(entity: &Entity, number: fn(f64) -> f64) -> Value {
    let sme = &entity.static_map;
    let mut components: Vec<(&'static str, Value)> = Vec::with_capacity(5);
    components.push((
        "StaticMapEntity",
        Object::with_capacity(4)
            .field(
                "origin",
                vector(f64::from(sme.origin.x), f64::from(sme.origin.y)),
            )
            .field("rotation", round4(f64::from(sme.rotation.degrees())).into())
            .field(
                "originalRotation",
                round4(f64::from(sme.original_rotation.degrees())).into(),
            )
            .field("code", u64::from(sme.code.0).into())
            .into(),
    ));
    if let Some(miner) = &entity.miner {
        components.push((
            "Miner",
            Object::with_capacity(4)
                .field("lastMiningTime", number(miner.last_mining_time).into())
                .field(
                    "itemChainBuffer",
                    Value::Array(miner.item_chain_buffer.iter().map(item_value).collect()),
                )
                .into(),
        ));
    }
    if let Some(processor) = &entity.item_processor {
        components.push((
            "ItemProcessor",
            Object::with_capacity(4)
                .field("nextOutputSlot", processor.next_output_slot.into())
                .into(),
        ));
    }
    if let Some(ejector) = &entity.item_ejector {
        let slots = ejector
            .slots
            .iter()
            .map(|slot| {
                Object::with_capacity(4)
                    .field("item", opt_item_value(&slot.item))
                    .field("progress", number(slot.progress).into())
                    .into()
            })
            .collect();
        components.push((
            "ItemEjector",
            Object::with_capacity(4)
                .field("slots", Value::Array(slots))
                .into(),
        ));
    }
    if let Some(storage) = &entity.storage {
        components.push((
            "Storage",
            Object::with_capacity(4)
                .field("storedCount", storage.stored_count.into())
                .field("storedItem", opt_item_value(&storage.stored_item))
                .into(),
        ));
    }
    if let Some(underground) = &entity.underground_belt {
        let pending = underground
            .pending_items
            .iter()
            .map(|(item, remaining)| {
                Value::Array(vec![item_value(item), number(*remaining).into()])
            })
            .collect();
        components.push((
            "UndergroundBelt",
            Object::with_capacity(4)
                .field("pendingItems", Value::Array(pending))
                .into(),
        ));
    }
    if let Some(pins) = &entity.wired_pins {
        let slots = pins
            .slots
            .iter()
            .map(|slot| {
                Object::with_capacity(4)
                    .field("value", opt_item_value(&slot.value))
                    .into()
            })
            .collect();
        components.push((
            "WiredPins",
            Object::with_capacity(4)
                .field("slots", Value::Array(slots))
                .into(),
        ));
    }
    if let Some(signal) = &entity.constant_signal {
        components.push((
            "ConstantSignal",
            Object::with_capacity(4)
                .field("signal", opt_item_value(signal))
                .into(),
        ));
    }
    if let Some(toggled) = entity.lever {
        components.push((
            "Lever",
            Object::with_capacity(4)
                .field("toggled", Value::Bool(toggled))
                .into(),
        ));
    }
    if let Some(reader) = &entity.belt_reader {
        components.push((
            "BeltReader",
            Object::with_capacity(4)
                .field("lastItem", opt_item_value(&reader.last_item))
                .into(),
        ));
    }
    if let Some(filter) = &entity.filter {
        components.push((
            "Filter",
            Object::with_capacity(4)
                .field(
                    "pendingItemsToLeaveThrough",
                    pending_filter_items(&filter.pending_items_to_leave_through, number),
                )
                .field(
                    "pendingItemsToReject",
                    pending_filter_items(&filter.pending_items_to_reject, number),
                )
                .into(),
        ));
    }
    let order = component_order(entity);
    let mut ordered = Object::with_capacity(components.len());
    for id in order {
        if let Some(at) = components.iter().position(|(k, _)| k == id) {
            ordered = ordered.field(id, components.swap_remove(at).1);
        }
    }
    Object::with_capacity(4)
        .field("uid", entity.uid.0.into())
        .field("components", ordered.into())
        .into()
}

/// One of the dump's `beltPaths`.
fn belt_path_value(path: &crate::belt::BeltPath) -> Value {
    belt_path_value_with(
        &path.entity_path,
        &path.items,
        path.spacing_to_first_item,
        round4,
    )
}

/// [`belt_path_value`] of a path read from a save.
pub(super) fn saved_belt_path_value(
    belts: &[EntityId],
    items: &[(f64, Item)],
    spacing: f64,
) -> Value {
    belt_path_value_with(belts, items, spacing, |n| n)
}

fn belt_path_value_with(
    belts: &[EntityId],
    items: &[(f64, Item)],
    spacing: f64,
    number: fn(f64) -> f64,
) -> Value {
    Object::with_capacity(3)
        .field(
            "entityPath",
            Value::Array(belts.iter().map(|e| e.0.into()).collect()),
        )
        .field(
            "items",
            Value::Array(
                items
                    .iter()
                    .map(|(distance, item)| {
                        Value::Array(vec![number(*distance).into(), item_value(item)])
                    })
                    .collect(),
            ),
        )
        .field("spacingToFirstItem", number(spacing).into())
        .into()
}

// The two long lists written straight to text. A save's lines are what
// `json::stringify` writes for `entity_value` and `belt_path_value`, byte
// for byte (`differential_world` checks every scenario), without building
// the value first: no allocation per building, so a big factory's save
// takes a fraction of the time.

fn put(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
}

fn put_r4(out: &mut Vec<u8>, n: f64) {
    json::write_number(out, round4(n));
}

fn put_item(out: &mut Vec<u8>, item: &Item) {
    put(out, "{\"$\":");
    json::write_string(out, item.registry_id());
    put(out, ",\"data\":");
    match item {
        Item::Shape(shape) => {
            out.push(b'"');
            shape.write_short_key(out);
            out.push(b'"');
        }
        Item::Color(color) => json::write_string(out, color.name()),
        Item::Boolean(b) => out.push(if *b { b'1' } else { b'0' }),
    }
    out.push(b'}');
}

fn put_opt_item(out: &mut Vec<u8>, item: &Option<Item>) {
    match item {
        Some(item) => put_item(out, item),
        None => put(out, "null"),
    }
}

fn put_filter_items(out: &mut Vec<u8>, items: &[PendingFilterItem]) {
    out.push(b'[');
    for (i, p) in items.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        put(out, "{\"item\":");
        put_item(out, &p.item);
        put(out, ",\"progress\":");
        put_r4(out, p.progress);
        out.push(b'}');
    }
    out.push(b']');
}

/// Whether `entity_value` writes component `id` for `entity`, and if so
/// writes it (as `"id":{...}`).
fn put_component(out: &mut Vec<u8>, entity: &Entity, id: &str) -> bool {
    match id {
        "StaticMapEntity" => {
            let sme = &entity.static_map;
            put(out, "\"StaticMapEntity\":{\"origin\":{\"x\":");
            put_r4(out, f64::from(sme.origin.x));
            put(out, ",\"y\":");
            put_r4(out, f64::from(sme.origin.y));
            put(out, "},\"rotation\":");
            put_r4(out, f64::from(sme.rotation.degrees()));
            put(out, ",\"originalRotation\":");
            put_r4(out, f64::from(sme.original_rotation.degrees()));
            put(out, ",\"code\":");
            json::write_number(out, u64::from(sme.code.0) as f64);
            out.push(b'}');
        }
        "Miner" => {
            let Some(miner) = &entity.miner else {
                return false;
            };
            put(out, "\"Miner\":{\"lastMiningTime\":");
            put_r4(out, miner.last_mining_time);
            put(out, ",\"itemChainBuffer\":[");
            for (i, item) in miner.item_chain_buffer.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                put_item(out, item);
            }
            put(out, "]}");
        }
        "ItemProcessor" => {
            let Some(processor) = &entity.item_processor else {
                return false;
            };
            put(out, "\"ItemProcessor\":{\"nextOutputSlot\":");
            json::write_number(out, processor.next_output_slot as f64);
            out.push(b'}');
        }
        "ItemEjector" => {
            let Some(ejector) = &entity.item_ejector else {
                return false;
            };
            put(out, "\"ItemEjector\":{\"slots\":[");
            for (i, slot) in ejector.slots.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                put(out, "{\"item\":");
                put_opt_item(out, &slot.item);
                put(out, ",\"progress\":");
                put_r4(out, slot.progress);
                out.push(b'}');
            }
            put(out, "]}");
        }
        "Storage" => {
            let Some(storage) = &entity.storage else {
                return false;
            };
            put(out, "\"Storage\":{\"storedCount\":");
            json::write_number(out, storage.stored_count as f64);
            put(out, ",\"storedItem\":");
            put_opt_item(out, &storage.stored_item);
            out.push(b'}');
        }
        "UndergroundBelt" => {
            let Some(underground) = &entity.underground_belt else {
                return false;
            };
            put(out, "\"UndergroundBelt\":{\"pendingItems\":[");
            for (i, (item, remaining)) in underground.pending_items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                out.push(b'[');
                put_item(out, item);
                out.push(b',');
                put_r4(out, *remaining);
                out.push(b']');
            }
            put(out, "]}");
        }
        "WiredPins" => {
            let Some(pins) = &entity.wired_pins else {
                return false;
            };
            put(out, "\"WiredPins\":{\"slots\":[");
            for (i, slot) in pins.slots.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                put(out, "{\"value\":");
                put_opt_item(out, &slot.value);
                out.push(b'}');
            }
            put(out, "]}");
        }
        "ConstantSignal" => {
            let Some(signal) = &entity.constant_signal else {
                return false;
            };
            put(out, "\"ConstantSignal\":{\"signal\":");
            put_opt_item(out, signal);
            out.push(b'}');
        }
        "Lever" => {
            let Some(toggled) = entity.lever else {
                return false;
            };
            put(out, "\"Lever\":{\"toggled\":");
            put(out, if toggled { "true" } else { "false" });
            out.push(b'}');
        }
        "BeltReader" => {
            let Some(reader) = &entity.belt_reader else {
                return false;
            };
            put(out, "\"BeltReader\":{\"lastItem\":");
            put_opt_item(out, &reader.last_item);
            out.push(b'}');
        }
        "Filter" => {
            let Some(filter) = &entity.filter else {
                return false;
            };
            put(out, "\"Filter\":{\"pendingItemsToLeaveThrough\":");
            put_filter_items(out, &filter.pending_items_to_leave_through);
            put(out, ",\"pendingItemsToReject\":");
            put_filter_items(out, &filter.pending_items_to_reject);
            out.push(b'}');
        }
        _ => return false,
    }
    true
}

/// `entity_value`'s JSON onto `out`.
fn put_entity(out: &mut Vec<u8>, entity: &Entity) {
    put(out, "{\"uid\":");
    json::write_number(out, entity.uid.0 as f64);
    put(out, ",\"components\":{");
    let mut first = true;
    for id in component_order(entity) {
        let mark = out.len();
        if !first {
            out.push(b',');
        }
        if put_component(out, entity, id) {
            first = false;
        } else {
            out.truncate(mark);
        }
    }
    put(out, "}}");
}

/// `belt_path_value`'s JSON onto `out`.
fn put_belt_path(out: &mut Vec<u8>, path: &crate::belt::BeltPath) {
    put(out, "{\"entityPath\":[");
    for (i, e) in path.entity_path.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        json::write_number(out, e.0 as f64);
    }
    put(out, "],\"items\":[");
    for (i, (distance, item)) in path.items.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.push(b'[');
        put_r4(out, *distance);
        out.push(b',');
        put_item(out, item);
        out.push(b']');
    }
    put(out, "],\"spacingToFirstItem\":");
    put_r4(out, path.spacing_to_first_item);
    out.push(b'}');
}

/// Each value's JSON followed by `,` and a newline, in order: the lines of
/// the save file's two long lists. Every value is written and dropped
/// before the next is made, so a save never holds the whole game as a tree
/// (on a big factory that tree was larger than the game). On the desktop
/// the list is split between the CPU's cores; each thread writes its own
/// part, allocating from an arena of its own. A page has no threads, and a
/// short list isn't worth starting any.
fn write_lines<T: Sync>(items: &[&T], f: fn(&mut Vec<u8>, &T), out: &mut Vec<u8>) {
    fn write_part<T>(items: &[&T], f: fn(&mut Vec<u8>, &T), out: &mut Vec<u8>) {
        for item in items {
            f(out, item);
            out.extend_from_slice(b",\n");
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    const PER_THREAD: usize = 8192;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8)
            .min(items.len() / PER_THREAD);
        if threads > 1 {
            let size = items.len().div_ceil(threads);
            let parts: Vec<Vec<u8>> = std::thread::scope(|scope| {
                let handles: Vec<_> = items
                    .chunks(size)
                    .map(|chunk| {
                        scope.spawn(move || {
                            let mut part = Vec::with_capacity(chunk.len() * 160);
                            write_part(chunk, f, &mut part);
                            part
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().expect("a save thread panicked"))
                    .collect()
            });
            out.reserve(parts.iter().map(Vec::len).sum());
            for part in parts {
                out.extend_from_slice(&part);
            }
            return;
        }
    }
    out.reserve(items.len() * 160);
    write_part(items, f, out);
}

impl World {
    /// `SavegameSerializer.generateDumpFromGameRoot(root)`.
    pub fn to_dump(&self, extras: &SaveExtras) -> Value {
        let mut dump = self.to_dump_without_lists(extras);
        if let Value::Object(o) = &mut dump {
            if let Some(v) = o.get_mut("entities") {
                *v = Value::Array(self.entities.iter().map(entity_value).collect());
            }
            if let Some(v) = o.get_mut("beltPaths") {
                *v = Value::Array(self.belts.paths().map(belt_path_value).collect());
            }
        }
        dump
    }

    /// The dump's `entities`, a line each: see [`World::to_dump_without_lists`].
    pub fn write_entity_lines(&self, out: &mut Vec<u8>) {
        let all: Vec<&Entity> = self.entities.iter().collect();
        write_lines(&all, put_entity, out);
    }

    /// The dump's `beltPaths`, a line each: see [`World::to_dump_without_lists`].
    pub fn write_belt_path_lines(&self, out: &mut Vec<u8>) {
        let all: Vec<&crate::belt::BeltPath> = self.belts.paths().collect();
        write_lines(&all, put_belt_path, out);
    }

    /// [`World::to_dump`] with `entities` and `beltPaths` left empty: the
    /// save file writes those two a line at a time
    /// ([`World::write_entity_lines`], [`World::write_belt_path_lines`]),
    /// which is the same text as the dump's.
    pub fn to_dump_without_lists(&self, extras: &SaveExtras) -> Value {
        let camera = Object::new()
            .with("zoomLevel", round4(extras.camera.zoom_level).into())
            .with(
                "center",
                vector(extras.camera.center.x, extras.camera.center.y),
            );
        let time = Object::new()
            .with("timeSeconds", round4(self.time.time_seconds).into())
            .with("realtimeSeconds", round4(extras.realtime_seconds).into());
        let map = Object::new().with("seed", Value::Number(self.map.seed as f64));
        let game_mode = Object::new()
            .with("$", "regularMode".into())
            .with("data", Object::new().into());
        let entity_mgr = Object::new().with("nextUid", self.entities.next_uid().into());

        let goals = &self.hub_goals;
        let stored_shapes: Object = goals
            .stored_shapes
            .entries
            .iter()
            .map(|(key, count)| (key.clone(), Value::from(*count)))
            .collect();
        let mut upgrade_levels: Object = UpgradeId::ALL
            .iter()
            .map(|id| (id.name().to_owned(), goals.upgrade_level(*id).into()))
            .collect();
        for (key, level) in &extras.unknown_upgrade_levels {
            upgrade_levels.insert(key.clone(), (*level).into());
        }
        let hub_goals = Object::new()
            .with("level", goals.level.into())
            .with("storedShapes", stored_shapes.into())
            .with("upgradeLevels", upgrade_levels.into())
            .with(
                "gainedRewards",
                Value::Array(
                    goals
                        .gained_rewards
                        .iter()
                        .map(|r| r.name().into())
                        .collect(),
                ),
            );

        let entities = Vec::new();
        let belt_paths = Vec::new();
        let pinned = Object::new().with(
            "shapes",
            Value::Array(
                extras
                    .pinned_shapes
                    .iter()
                    .map(|s| s.as_str().into())
                    .collect(),
            ),
        );
        let waypoints = Object::new().with(
            "waypoints",
            Value::Array(
                extras
                    .waypoints
                    .iter()
                    .map(|w| {
                        Object::new()
                            .with("label", w.label.as_deref().map_or(Value::Null, Value::from))
                            .with(
                                "center",
                                Object::new()
                                    .with("x", w.center.x.into())
                                    .with("y", w.center.y.into())
                                    .into(),
                            )
                            .with("zoomLevel", w.zoom_level.into())
                            .with("layer", w.layer.name().into())
                            .into()
                    })
                    .collect(),
            ),
        );

        Object::new()
            .with("camera", camera.into())
            .with("time", time.into())
            .with("map", map.into())
            .with("gameMode", game_mode.into())
            .with("entityMgr", entity_mgr.into())
            .with("hubGoals", hub_goals.into())
            .with("entities", Value::Array(entities))
            .with("beltPaths", Value::Array(belt_paths))
            .with("pinnedShapes", pinned.into())
            .with("waypoints", waypoints.into())
            .with("modExtraData", extras.mod_extra_data.clone().into())
            .into()
    }
}

// -------------------------------------------------------------------- read

fn describe(value: &Value) -> String {
    match value {
        Value::Number(n) => n.to_string(),
        other => other.kind().to_owned(),
    }
}

/// Walks a dump, building child paths as it goes.
struct Reader {
    /// Where the reader is: `path[..depth]`. Deeper strings are kept to be
    /// reused, so reading a big save allocates no path per building.
    path: Vec<String>,
    depth: usize,
}

impl Reader {
    fn enter(&mut self, write: impl FnOnce(&mut String)) {
        if self.depth == self.path.len() {
            self.path.push(String::new());
        }
        let part = &mut self.path[self.depth];
        part.clear();
        write(part);
        self.depth += 1;
    }

    fn enter_key(&mut self, key: &str) {
        self.enter(|part| part.push_str(key));
    }

    fn enter_index(&mut self, i: usize) {
        self.enter(|part| {
            part.push('[');
            let mut digits = [0u8; 20];
            let mut at = digits.len();
            let mut n = i;
            loop {
                at -= 1;
                digits[at] = b'0' + (n % 10) as u8;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
            for &d in &digits[at..] {
                part.push(char::from(d));
            }
            part.push(']');
        });
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn path(&self) -> String {
        let mut out = String::new();
        for part in &self.path[..self.depth] {
            if part.starts_with('[') || out.is_empty() {
                out.push_str(part);
            } else {
                out.push('.');
                out.push_str(part);
            }
        }
        out
    }

    fn fail<T>(&self, message: impl Into<String>) -> Result<T> {
        err(&self.path(), message)
    }

    /// Runs `f` on `object[key]` (which must exist and not be null unless
    /// `nullable`), with the path extended by `key`.
    fn field<'v, T>(
        &mut self,
        object: &'v Object,
        key: &str,
        f: impl FnOnce(&mut Reader, &'v Value) -> Result<T>,
    ) -> Result<T> {
        self.enter_key(key);
        let result = match object.get(key) {
            None => self.fail("missing"),
            Some(value) => f(self, value),
        };
        self.leave();
        result
    }

    fn index<'v, T>(
        &mut self,
        i: usize,
        value: &'v Value,
        f: impl FnOnce(&mut Reader, &'v Value) -> Result<T>,
    ) -> Result<T> {
        self.enter_index(i);
        let result = f(self, value);
        self.leave();
        result
    }

    fn object<'a>(&self, value: &'a Value) -> Result<&'a Object> {
        match value {
            Value::Object(o) => Ok(o),
            other => self.fail(format!("expected an object, got {}", other.kind())),
        }
    }

    fn array<'a>(&self, value: &'a Value) -> Result<&'a [Value]> {
        match value {
            Value::Array(a) => Ok(a),
            other => self.fail(format!("expected an array, got {}", other.kind())),
        }
    }

    /// `types.float`: any finite number.
    fn float(&self, value: &Value) -> Result<f64> {
        match value {
            Value::Number(n) if n.is_finite() => Ok(*n),
            other => self.fail(format!("expected a finite number, got {}", describe(other))),
        }
    }

    /// `types.ufloat`.
    fn ufloat(&self, value: &Value) -> Result<f64> {
        let n = self.float(value)?;
        if n < 0.0 {
            return self.fail(format!("expected a number >= 0, got {n}"));
        }
        Ok(n)
    }

    /// `types.uint`, limited to the integers a double holds exactly.
    fn uint(&self, value: &Value) -> Result<u64> {
        match value {
            Value::Number(n) if n.fract() == 0.0 && *n >= 0.0 && *n <= MAX_SAFE_INTEGER => {
                Ok(*n as u64)
            }
            other => self.fail(format!(
                "expected a whole number >= 0, got {}",
                describe(other)
            )),
        }
    }

    fn string<'a>(&self, value: &'a Value) -> Result<&'a str> {
        match value {
            Value::String(s) => Ok(s),
            other => self.fail(format!("expected a string, got {}", other.kind())),
        }
    }

    /// Fails on keys of `object` not in `allowed` (upstream crashes on them
    /// inside structured objects, or would ignore data it can't use).
    fn only_keys(&mut self, object: &Object, allowed: &[&str]) -> Result<()> {
        if let Some(key) = object.keys().find(|k| !allowed.contains(k)) {
            self.enter_key(key);
            let e = self.fail("unexpected key");
            self.leave();
            return e;
        }
        Ok(())
    }

    /// `types.vector` / `types.tileVector`: `{ x, y }`, finite numbers.
    fn vector(&mut self, value: &Value) -> Result<Vec2> {
        let o = self.object(value)?;
        let x = self.field(o, "x", |r, v| r.float(v))?;
        let y = self.field(o, "y", |r, v| r.float(v))?;
        Ok(Vec2::new(x, y))
    }

    /// `typeItemSingleton`: `{ $: "shape" | "color" | "boolean_item", data }`.
    fn item(&mut self, value: &Value) -> Result<Item> {
        let o = self.object(value)?;
        let id = self.field(o, "$", |r, v| r.string(v).map(str::to_owned))?;
        self.field(o, "data", |r, v| {
            let data = match v {
                Value::String(s) => ItemData::Text(s),
                Value::Number(n) => ItemData::Number(*n),
                Value::Bool(b) => ItemData::Number(if *b { 1.0 } else { 0.0 }),
                Value::Null => ItemData::Number(0.0),
                other => return r.fail(format!("invalid item data ({})", other.kind())),
            };
            Item::resolve(&id, &data).or_else(|e| r.fail(format!("invalid item: {e:?}")))
        })
    }

    fn nullable_item(&mut self, value: &Value) -> Result<Option<Item>> {
        if value.is_null() {
            return Ok(None);
        }
        self.item(value).map(Some)
    }
}

/// A saved rotation: one of 0, 90, 180, 270 (or 360, read as 0).
fn rotation(r: &mut Reader, value: &Value) -> Result<Rotation> {
    let degrees = r.float(value)?;
    if degrees.fract() == 0.0 && degrees.abs() <= 360.0 {
        if let Some(rotation) = Rotation::from_degrees(degrees as i32) {
            return Ok(rotation);
        }
    }
    r.fail(format!("rotation {degrees} is not a multiple of 90"))
}

fn coordinate(r: &Reader, n: f64) -> Result<i32> {
    if n.fract() != 0.0 || n.abs() > f64::from(MAX_COORDINATE) {
        return r.fail(format!(
            "tile coordinate {n} is not a whole number within {MAX_COORDINATE} of the hub"
        ));
    }
    Ok(n as i32)
}

/// Component ids upstream registers (`gComponentRegistry`); any other id
/// makes upstream refuse the savegame.
const KNOWN_COMPONENTS: &[&str] = &[
    "StaticMapEntity",
    "Belt",
    "ItemEjector",
    "ItemAcceptor",
    "Miner",
    "ItemProcessor",
    "UndergroundBelt",
    "Hub",
    "Storage",
    "WiredPins",
    "BeltUnderlays",
    "Wire",
    "ConstantSignal",
    "LogicGate",
    "Lever",
    "WireTunnel",
    "Display",
    "BeltReader",
    "Filter",
    "ItemProducer",
    "GoalAcceptor",
];

/// Components with no saved fields: upstream never writes them (their
/// saved form is empty) and reads nothing from them.
const DATALESS_COMPONENTS: &[&str] = &[
    "Belt",
    "ItemAcceptor",
    "Hub",
    "BeltUnderlays",
    "Wire",
    "LogicGate",
    "WireTunnel",
    "Display",
    "ItemProducer",
];

fn has_component(entity: &Entity, id: &str) -> bool {
    match id {
        "StaticMapEntity" => true,
        "Belt" => entity.belt.is_some(),
        "ItemEjector" => entity.item_ejector.is_some(),
        "ItemAcceptor" => entity.item_acceptor.is_some(),
        "Miner" => entity.miner.is_some(),
        "ItemProcessor" => entity.item_processor.is_some(),
        "UndergroundBelt" => entity.underground_belt.is_some(),
        "Hub" => entity.hub,
        "Storage" => entity.storage.is_some(),
        "WiredPins" => entity.wired_pins.is_some(),
        "Wire" => entity.wire.is_some(),
        "ConstantSignal" => entity.constant_signal.is_some(),
        "LogicGate" => entity.logic_gate.is_some(),
        "Lever" => entity.lever.is_some(),
        "WireTunnel" => entity.wire_tunnel.is_some(),
        "Display" => entity.display,
        "BeltReader" => entity.belt_reader.is_some(),
        "Filter" => entity.filter.is_some(),
        _ => false,
    }
}

impl Reader {
    /// One component's saved data, applied to a freshly created entity
    /// (`component.deserialize(data)`).
    fn component(&mut self, entity: &mut Entity, id: &str, value: &Value) -> Result<()> {
        if !KNOWN_COMPONENTS.contains(&id) {
            return self.fail("unknown component");
        }
        if !has_component(entity, id) {
            return self.fail(format!(
                "this building ({}) has no such component",
                try_building_data(entity.static_map.code).map_or("?", |d| d.meta.id())
            ));
        }
        let o = self.object(value)?;
        if DATALESS_COMPONENTS.contains(&id) {
            return Ok(());
        }
        match id {
            // Already applied when the entity was created.
            "StaticMapEntity" => Ok(()),
            "ItemEjector" => {
                self.only_keys(o, &["slots"])?;
                let slots = self.field(o, "slots", |r, v| r.array(v))?;
                let ejector = entity.item_ejector.as_mut().expect("checked");
                // A fixed-size array: extra saved slots are ignored, missing
                // ones keep their defaults (as upstream).
                let n = slots.len().min(ejector.slots.len());
                self.enter_key("slots");
                for (i, value) in slots.iter().enumerate().take(n) {
                    let (item, progress) = self.index(i, value, |r, v| {
                        let s = r.object(v)?;
                        r.only_keys(s, &["item", "progress"])?;
                        let item = r.field(s, "item", |r, v| r.nullable_item(v))?;
                        let progress = r.field(s, "progress", |r, v| r.float(v))?;
                        Ok((item, progress))
                    })?;
                    ejector.slots[i].item = item;
                    ejector.slots[i].progress = progress;
                }
                self.leave();
                Ok(())
            }
            "ItemProcessor" => {
                self.only_keys(o, &["nextOutputSlot"])?;
                let next = self.field(o, "nextOutputSlot", |r, v| r.uint(v))?;
                entity
                    .item_processor
                    .as_mut()
                    .expect("checked")
                    .next_output_slot = next;
                Ok(())
            }
            "Miner" => {
                self.only_keys(o, &["lastMiningTime", "itemChainBuffer"])?;
                let last = self.field(o, "lastMiningTime", |r, v| r.ufloat(v))?;
                let buffer = self.field(o, "itemChainBuffer", |r, v| {
                    let items = r.array(v)?;
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, v)| r.index(i, v, |r, v| r.item(v)))
                        .collect::<Result<Vec<_>>>()
                })?;
                let miner = entity.miner.as_mut().expect("checked");
                miner.last_mining_time = last;
                miner.item_chain_buffer = buffer;
                Ok(())
            }
            "Storage" => {
                self.only_keys(o, &["storedCount", "storedItem"])?;
                let count = self.field(o, "storedCount", |r, v| r.uint(v))?;
                let item = self.field(o, "storedItem", |r, v| r.nullable_item(v))?;
                let storage = entity.storage.as_mut().expect("checked");
                storage.stored_count = count;
                storage.stored_item = item;
                Ok(())
            }
            "UndergroundBelt" => {
                self.only_keys(o, &["pendingItems"])?;
                let pending = self.field(o, "pendingItems", |r, v| {
                    let items = r.array(v)?;
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            r.index(i, v, |r, v| {
                                let pair = r.array(v)?;
                                if pair.len() != 2 {
                                    return r.fail("expected an [item, time] pair");
                                }
                                let item = r.index(0, &pair[0], |r, v| r.item(v))?;
                                let time = r.index(1, &pair[1], |r, v| r.float(v))?;
                                Ok((item, time))
                            })
                        })
                        .collect::<Result<Vec<_>>>()
                })?;
                entity
                    .underground_belt
                    .as_mut()
                    .expect("checked")
                    .pending_items = pending;
                Ok(())
            }
            "WiredPins" => {
                self.only_keys(o, &["slots"])?;
                let slots = self.field(o, "slots", |r, v| r.array(v))?;
                let pins = entity.wired_pins.as_mut().expect("checked");
                let n = slots.len().min(pins.slots.len());
                self.enter_key("slots");
                for (i, value) in slots.iter().enumerate().take(n) {
                    pins.slots[i].value = self.index(i, value, |r, v| {
                        let s = r.object(v)?;
                        r.only_keys(s, &["value"])?;
                        r.field(s, "value", |r, v| r.nullable_item(v))
                    })?;
                }
                self.leave();
                Ok(())
            }
            "ConstantSignal" => {
                self.only_keys(o, &["signal"])?;
                let signal = self.field(o, "signal", |r, v| r.nullable_item(v))?;
                entity.constant_signal = Some(signal);
                Ok(())
            }
            "Lever" => {
                self.only_keys(o, &["toggled"])?;
                let toggled = self.field(o, "toggled", |r, v| match v {
                    Value::Bool(b) => Ok(*b),
                    _ => r.fail("Not a boolean"),
                })?;
                entity.lever = Some(toggled);
                Ok(())
            }
            "BeltReader" => {
                self.only_keys(o, &["lastItem"])?;
                let last = self.field(o, "lastItem", |r, v| r.nullable_item(v))?;
                entity.belt_reader.as_mut().expect("checked").last_item = last;
                Ok(())
            }
            "Filter" => {
                self.only_keys(o, &["pendingItemsToLeaveThrough", "pendingItemsToReject"])?;
                let mut lists = Vec::new();
                for key in ["pendingItemsToLeaveThrough", "pendingItemsToReject"] {
                    lists.push(self.field(o, key, |r, v| {
                        let items = r.array(v)?;
                        items
                            .iter()
                            .enumerate()
                            .map(|(i, v)| {
                                r.index(i, v, |r, v| {
                                    let p = r.object(v)?;
                                    r.only_keys(p, &["item", "progress"])?;
                                    let item = r.field(p, "item", |r, v| r.item(v))?;
                                    let progress = r.field(p, "progress", |r, v| r.ufloat(v))?;
                                    Ok(PendingFilterItem { item, progress })
                                })
                            })
                            .collect::<Result<Vec<_>>>()
                    })?);
                }
                let filter = entity.filter.as_mut().expect("checked");
                filter.pending_items_to_reject = lists.pop().expect("two lists");
                filter.pending_items_to_leave_through = lists.pop().expect("two lists");
                Ok(())
            }
            _ => unreachable!("every component with data is listed"),
        }
    }

    /// `deserializeEntity(root, payload)`: creates the building from its
    /// code and position, then applies the saved component data.
    fn entity(&mut self, value: &Value) -> Result<(EntityId, Entity)> {
        let o = self.object(value)?;
        self.only_keys(o, &["uid", "components"])?;
        let uid = self.field(o, "uid", |r, v| r.uint(v))?;
        let components = self.field(o, "components", |r, v| r.object(v).cloned())?;
        self.enter_key("components");
        let entity = self.field(&components, "StaticMapEntity", |r, v| {
            let s = r.object(v)?;
            r.only_keys(s, &["origin", "rotation", "originalRotation", "code"])?;
            let origin = r.field(s, "origin", |r, v| {
                let p = r.vector(v)?;
                Ok(TileVec::new(coordinate(r, p.x)?, coordinate(r, p.y)?))
            })?;
            let rot = r.field(s, "rotation", rotation)?;
            let original = r.field(s, "originalRotation", rotation)?;
            let data = r.field(s, "code", |r, v| match v {
                Value::String(name) => r.fail(format!(
                    "building \"{name}\" comes from a mod, which shapez.rs doesn't support"
                )),
                v => {
                    let code = r.uint(v)?;
                    u32::try_from(code)
                        .ok()
                        .and_then(|c| try_building_data(crate::building::BuildingCode(c)))
                        .map_or_else(
                            || {
                                r.fail(format!(
                                    "building code {code} is not a building shapez.rs has \
                                     (wires and puzzle buildings aren't ported yet)"
                                ))
                            },
                            Ok,
                        )
                }
            })?;
            Ok(data
                .meta
                .create_entity(origin, rot, original, data.rotation_variant, data.variant))
        });
        let mut entity = match entity {
            Ok(e) => e,
            Err(e) => {
                self.leave();
                return Err(e);
            }
        };
        let mut result = Ok(());
        for (id, data) in components.iter() {
            self.enter_key(id);
            result = self.component(&mut entity, id, data);
            self.leave();
            if result.is_err() {
                break;
            }
        }
        self.leave();
        result?;
        Ok((EntityId(uid), entity))
    }
}

impl World {
    /// `SavegameSerializer.deserialize(dump, root)` on a fresh game root,
    /// then `GameCore.postLoadHook()`. `tick_rate` is the setting
    /// `refreshRate` (not part of the savegame).
    pub fn from_dump(dump: &Value, tick_rate: f64) -> Result<(World, SaveExtras)> {
        World::from_dump_with(dump, tick_rate, false)
    }

    /// [`World::from_dump`]; with `adopt_stray_belts`, belts that no saved
    /// path holds (because repair dropped a damaged path) are added to the
    /// paths as a placed belt is, instead of refusing the dump.
    pub(crate) fn from_dump_with(
        dump: &Value,
        tick_rate: f64,
        adopt_stray_belts: bool,
    ) -> Result<(World, SaveExtras)> {
        let mut loader = Loader::start(dump, tick_rate)?;
        loader.lists(adopt_stray_belts)?;
        loader.finish()
    }
}

/// [`World::from_dump`] in three parts: everything before the buildings
/// ([`Loader::start`]), the buildings and belt paths ([`Loader::lists`], or
/// read from elsewhere into [`Loader::world`]), and the rest
/// ([`Loader::finish`]).
pub(super) struct Loader<'a> {
    r: Reader,
    top: &'a Object,
    pub(super) world: World,
    extras: SaveExtras,
    /// `entityMgr.nextUid`: every building's uid is below it.
    pub(super) next_uid: u64,
}

impl<'a> Loader<'a> {
    pub(super) fn start(dump: &'a Value, tick_rate: f64) -> Result<Loader<'a>> {
        let mut r = Reader {
            path: Vec::new(),
            depth: 0,
        };
        let top = r.object(dump)?;
        let mut extras = SaveExtras::default();

        // entityMgr, time, camera, map, gameMode, hubGoals: upstream's order.
        let next_uid = r.field(top, "entityMgr", |r, v| {
            let o = r.object(v)?;
            r.field(o, "nextUid", |r, v| r.uint(v))
        })?;
        let time_seconds = r.field(top, "time", |r, v| {
            let o = r.object(v)?;
            let time = r.field(o, "timeSeconds", |r, v| r.float(v))?;
            extras.realtime_seconds = r.field(o, "realtimeSeconds", |r, v| r.float(v))?;
            Ok(time)
        })?;
        extras.camera = r.field(top, "camera", |r, v| {
            let o = r.object(v)?;
            Ok(Camera {
                zoom_level: r.field(o, "zoomLevel", |r, v| r.float(v))?,
                center: r.field(o, "center", |r, v| r.vector(v))?,
            })
        })?;
        let seed = r.field(top, "map", |r, v| {
            let o = r.object(v)?;
            r.field(o, "seed", |r, v| r.uint(v))
        })?;
        r.field(top, "gameMode", |r, v| {
            let o = r.object(v)?;
            let id = r.field(o, "$", |r, v| r.string(v).map(str::to_owned))?;
            if id != "regularMode" {
                return r.fail(format!(
                    "game mode \"{id}\" isn't supported (only regular games are)"
                ));
            }
            r.field(o, "data", |r, v| r.object(v).map(|_| ()))
        })?;

        let mut world = World::new(seed as i64, tick_rate, Improvements::default());
        world.game_initialized = false;
        world.entities.set_next_uid(next_uid);
        world.time.time_seconds = time_seconds;

        r.field(top, "hubGoals", |r, v| {
            let o = r.object(v)?;
            let goals = &mut world.hub_goals;
            goals.level = r.field(o, "level", |r, v| r.uint(v))?;
            if goals.level == 0 {
                return r.fail("level 0 doesn't exist (levels start at 1)");
            }
            let mut stored = CountMap::default();
            r.field(o, "storedShapes", |r, v| {
                let map = r.object(v)?;
                for (key, count) in map.iter() {
                    r.enter_key(key);
                    let count = r.uint(count);
                    r.leave();
                    stored.entries.push((key.to_owned(), count? as i64));
                }
                Ok(())
            })?;
            goals.stored_shapes = stored;
            let mut levels = [0u64; 4];
            r.field(o, "upgradeLevels", |r, v| {
                let map = r.object(v)?;
                for (key, level) in map.iter() {
                    r.enter_key(key);
                    let level = r.uint(level);
                    let result = level.and_then(|level| match UpgradeId::from_name(key) {
                        Some(id) => {
                            let tiers = upgrades()[id.index()].len() as u64;
                            if level > tiers {
                                return r.fail(format!(
                                    "level {level} is past the last tier ({tiers})"
                                ));
                            }
                            levels[id.index()] = level;
                            Ok(())
                        }
                        None => {
                            extras.unknown_upgrade_levels.push((key.to_owned(), level));
                            Ok(())
                        }
                    });
                    r.leave();
                    result?;
                }
                Ok(())
            })?;
            goals.upgrade_levels = levels;
            // A Set of strings; rewards that no longer exist are dropped.
            let mut rewards: Vec<Reward> = Vec::new();
            r.field(o, "gainedRewards", |r, v| {
                let names = r.array(v)?;
                for (i, name) in names.iter().enumerate() {
                    let name = r.index(i, name, |r, v| r.string(v))?;
                    if let Some(reward) = Reward::from_name(name) {
                        if !rewards.contains(&reward) {
                            rewards.push(reward);
                        }
                    }
                }
                Ok(())
            })?;
            goals.gained_rewards = rewards;
            Ok(())
        })?;
        // upgradeImprovements = 1 + every bought tier's improvement.
        for id in UpgradeId::ALL {
            let mut total = 1.0;
            for tier in &upgrades()[id.index()][..world.hub_goals.upgrade_level(id) as usize] {
                total += tier.improvement;
            }
            *world.improvements.get_mut(id) = total;
        }
        world.hub_goals.compute_next_goal(world.map.seed);
        Ok(Loader {
            r,
            top,
            world,
            extras,
            next_uid,
        })
    }

    /// `entities` and `beltPaths`.
    fn lists(&mut self, adopt_stray_belts: bool) -> Result<()> {
        let Loader {
            r,
            top,
            world,
            next_uid,
            ..
        } = self;
        let (top, next_uid) = (*top, *next_uid);
        // Entities, in the saved order.
        let entities = r.field(top, "entities", |r, v| r.array(v))?;
        let mut seen = HashSet::new();
        r.enter_key("entities");
        for (i, value) in entities.iter().enumerate() {
            r.index(i, value, |r, v| {
                let (uid, entity) = r.entity(v)?;
                if !seen.insert(uid) {
                    return r.fail(format!("duplicate entity uid {}", uid.0));
                }
                if uid.0 >= next_uid {
                    return r.fail(format!(
                        "entity uid {} is not below entityMgr.nextUid ({next_uid})",
                        uid.0
                    ));
                }
                let bounds = entity.static_map.tile_space_bounds();
                for x in bounds.x..bounds.right() {
                    for y in bounds.y..bounds.bottom() {
                        if let Some(other) = world.map.layer_content_xy(x, y, entity.layer) {
                            return r
                                .fail(format!("overlaps entity {} at tile ({x}, {y})", other.0));
                        }
                    }
                }
                world.map.place_static_entity(uid, bounds, entity.layer);
                world.register_entity(entity, uid);
                Ok(())
            })?;
        }
        r.leave();

        // Belt paths (`BeltSystem.deserializePaths`).
        let paths = r.field(top, "beltPaths", |r, v| r.array(v))?;
        r.enter_key("beltPaths");
        let mut restored = Vec::new();
        let mut in_path = HashSet::new();
        for (i, value) in paths.iter().enumerate() {
            let path = r.index(i, value, |r, v| {
                let o = r.object(v)?;
                r.only_keys(o, &["entityPath", "items", "spacingToFirstItem"])?;
                let belts = r.field(o, "entityPath", |r, v| {
                    let uids = r.array(v)?;
                    if uids.is_empty() {
                        return r.fail("a belt path needs at least one belt");
                    }
                    let mut belts = Vec::with_capacity(uids.len());
                    for (j, uid) in uids.iter().enumerate() {
                        let id = r.index(j, uid, |r, v| {
                            let id = EntityId(r.uint(v)?);
                            match world.entities.get(id) {
                                None => r.fail(format!("no entity with uid {}", id.0)),
                                Some(e) if e.belt.is_none() => {
                                    r.fail(format!("entity {} is not a belt", id.0))
                                }
                                Some(_) if !in_path.insert(id) => {
                                    r.fail(format!("belt {} is in two paths", id.0))
                                }
                                Some(_) => Ok(id),
                            }
                        })?;
                        belts.push(id);
                    }
                    for (j, pair) in belts.windows(2).enumerate() {
                        if world.belt_find_follow_up_entity(pair[0]) != Some(pair[1]) {
                            r.enter_index(j + 1);
                            let e = r.fail(format!(
                                "belt {} doesn't continue belt {}",
                                pair[1].0, pair[0].0
                            ));
                            r.leave();
                            return e;
                        }
                    }
                    Ok(belts)
                })?;
                let items = r.field(o, "items", |r, v| {
                    let items = r.array(v)?;
                    items
                        .iter()
                        .enumerate()
                        .map(|(j, v)| {
                            r.index(j, v, |r, v| {
                                let pair = r.array(v)?;
                                if pair.len() != 2 {
                                    return r.fail("expected a [distance, item] pair");
                                }
                                let distance = r.index(0, &pair[0], |r, v| r.ufloat(v))?;
                                let item = r.index(1, &pair[1], |r, v| r.item(v))?;
                                Ok((distance, item))
                            })
                        })
                        .collect::<Result<Vec<_>>>()
                })?;
                let spacing = r.field(o, "spacingToFirstItem", |r, v| r.ufloat(v))?;
                let length: f64 = belts
                    .iter()
                    .map(|b| world.entities.belt(*b).effective_length_tiles())
                    .sum();
                let used = spacing + items.iter().map(|(d, _)| d).sum::<f64>();
                if used > length + 0.01 {
                    return r.fail(format!(
                        "items take {used} tiles on a path {length} tiles long"
                    ));
                }
                Ok((belts, items, spacing))
            })?;
            restored.push(path);
        }
        r.leave();
        if restored.is_empty() {
            // "Old savegames might not have paths yet."
            world.recompute_all_belt_paths();
        } else {
            let strays: Vec<EntityId> = world
                .entities
                .belt_entities()
                .into_iter()
                .filter(|b| !in_path.contains(b))
                .collect();
            if let (Some(stray), false) = (strays.first(), adopt_stray_belts) {
                return err("beltPaths", format!("belt {} is in no path", stray.0));
            }
            for (belts, items, spacing) in restored {
                world.belt_restore_path(belts, items, spacing);
            }
            // Placed one at a time, as a player would: each joins the paths
            // of the belts already on the map.
            let bounds: Vec<_> = strays
                .iter()
                .map(|&b| {
                    world
                        .entities
                        .get(b)
                        .expect("a belt")
                        .static_map
                        .tile_space_bounds()
                })
                .collect();
            for rect in &bounds {
                world.map.remove_static_entity(*rect, Layer::Regular);
            }
            for (&stray, rect) in strays.iter().zip(&bounds) {
                world.map.place_static_entity(stray, *rect, Layer::Regular);
                world.belt_add_entity_to_paths(stray);
            }
        }
        Ok(())
    }

    /// What follows the lists, and `GameCore.postLoadHook()`.
    pub(super) fn finish(self) -> Result<(World, SaveExtras)> {
        let Loader {
            mut r,
            top,
            mut world,
            mut extras,
            ..
        } = self;
        extras.pinned_shapes = r.field(top, "pinnedShapes", |r, v| {
            let o = r.object(v)?;
            r.field(o, "shapes", |r, v| {
                let shapes = r.array(v)?;
                shapes
                    .iter()
                    .enumerate()
                    .map(|(i, v)| r.index(i, v, |r, v| r.string(v).map(str::to_owned)))
                    .collect()
            })
        })?;
        extras.waypoints = r.field(top, "waypoints", |r, v| {
            let o = r.object(v)?;
            r.field(o, "waypoints", |r, v| {
                let list = r.array(v)?;
                list.iter()
                    .enumerate()
                    .map(|(i, v)| {
                        r.index(i, v, |r, v| {
                            let w = r.object(v)?;
                            r.only_keys(w, &["label", "center", "zoomLevel", "layer"])?;
                            Ok(Waypoint {
                                label: r.field(w, "label", |r, v| match v {
                                    Value::Null => Ok(None),
                                    v => r.string(v).map(|s| Some(s.to_owned())),
                                })?,
                                center: r.field(w, "center", |r, v| r.vector(v))?,
                                zoom_level: r.field(w, "zoomLevel", |r, v| r.float(v))?,
                                layer: r.field(w, "layer", |r, v| match r.string(v)? {
                                    "regular" => Ok(Layer::Regular),
                                    "wires" => Ok(Layer::Wires),
                                    other => r.fail(format!("unknown layer \"{other}\"")),
                                })?,
                            })
                        })
                    })
                    .collect()
            })
        })?;
        if let Some(data) = top.get("modExtraData") {
            r.enter_key("modExtraData");
            extras.mod_extra_data = r.object(data)?.clone();
            r.leave();
        }

        // postLoadHook: the item ejector system rebuilds every cached link;
        // then the game counts as initialized.
        let ejectors: Vec<EntityId> = world
            .entities
            .iter()
            .filter(|e| e.item_ejector.is_some())
            .map(|e| e.uid)
            .collect();
        for id in ejectors {
            world.ejector_recompute_single_entity_cache(id);
        }
        world.game_initialized = true;
        Ok((world, extras))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round4_floors() {
        assert_eq!(round4(1.23456), 1.2345);
        assert_eq!(round4(-1.23451), -1.2346);
        assert_eq!(round4(3.0), 3.0);
        assert_eq!(round4(0.1 + 0.2), 0.3);
    }
}
