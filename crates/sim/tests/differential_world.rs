//! Differential test: the whole simulation against REAL upstream code.
//!
//! Fixtures come from `tools/oracle/gen_belt_fixture.mjs`,
//! `tools/oracle/gen_machine_fixture.mjs`, `tools/oracle/gen_hub_fixture.mjs`
//! `tools/oracle/gen_blueprint_fixture.mjs` and
//! `tools/oracle/gen_wires_fixture.mjs`,
//! which run upstream's own game loop
//! (`GameTime`, `DynamicTickrate`, `GameSystemManager` with every system in
//! upstream's order), map, entity manager, placement logic, belt paths and
//! the buildings in scope under Node.
//!
//! Each fixture op records the change it made to upstream's state as a delta
//! over a flat key -> row map (see `snapshotWorld` in world_harness.mjs). The
//! test replays every op on a Rust world, applies the delta to the expected
//! map, and compares the COMPLETE Rust state against it after every op: the
//! clock, the stale areas, every belt path and item (exact f64), every
//! entity, ejector slot, acceptor slot, storage, tunnel, miner and item
//! processor, and in games with the hub the goals, rewards, stored shapes,
//! upgrade levels and every production statistics slice. Op results, chunk
//! bookkeeping, lower-layer lookups and the system update order are compared
//! too.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use shapez_sim::analytics::{CountMap, DataSource};
use shapez_sim::blueprint::Blueprint;
use shapez_sim::entity::{ChainedMiner, Entity, EntityId};
use shapez_sim::geometry::{Rotation, TileRect, TileVec};
use shapez_sim::item::Item;
use shapez_sim::item_processor::OutItem;
use shapez_sim::levels::{REGULAR_MODE_LEVELS, UpgradeId, upgrades};
use shapez_sim::map::{Layer, MapChunk};
use shapez_sim::save::{self, SaveExtras, msgpack};
use shapez_sim::{Color, Improvements, MapResource, MetaBuilding, Shape, Variant, World};

fn parse_item(key: &str) -> Item {
    let (ty, data) = key.split_once(':').expect("item key");
    match ty {
        "shape" => Item::Shape(Shape::parse(data).expect("shape key")),
        "color" => Item::Color(Color::from_name(data).expect("color name")),
        "boolean" => Item::Boolean(data == "1"),
        _ => panic!("bad item key {key}"),
    }
}

fn item_key(item: &Item) -> String {
    match item {
        Item::Shape(s) => format!("shape:{}", s.to_short_key()),
        Item::Color(c) => format!("color:{}", c.name()),
        Item::Boolean(b) => format!("boolean:{}", if *b { 1 } else { 0 }),
    }
}

fn opt_item(item: &Option<Item>) -> Value {
    item.as_ref().map_or(Value::Null, |i| json!(item_key(i)))
}

fn resource_key(r: &MapResource) -> String {
    match r {
        MapResource::Shape(s) => format!("shape:{}", s.to_short_key()),
        MapResource::Color(c) => format!("color:{}", c.name()),
    }
}

fn rect_row(r: Option<TileRect>) -> Value {
    r.map_or(Value::Null, |r| json!([r.x, r.y, r.w, r.h]))
}

fn opt_num<T: Into<Value>>(v: Option<T>) -> Value {
    v.map_or(Value::Null, Into::into)
}

fn out_item_row(o: &OutItem) -> Value {
    json!([
        item_key(&o.item),
        opt_num(o.required_slot),
        opt_num(o.preferred_slot),
        if o.do_not_track { 1 } else { 0 }
    ])
}

fn count_rows(map: &CountMap) -> Value {
    Value::Array(map.entries.iter().map(|(k, v)| json!([k, v])).collect())
}

/// `snapshotWires`: the wires layer, networks named by canonical index (the
/// listed networks, then any other still linked, in the order a scan of the
/// entities by uid meets it).
fn snapshot_wires(world: &World, out: &mut BTreeMap<String, Value>) {
    let ws = &world.wires;
    let mut order: Vec<usize> = if ws.needs_recompute {
        Vec::new()
    } else {
        (0..ws.networks.len()).collect()
    };
    fn name(order: &mut Vec<usize>, net: Option<usize>) -> Value {
        match net {
            None => Value::Null,
            Some(n) => {
                let k = order.iter().position(|&m| m == n).unwrap_or_else(|| {
                    order.push(n);
                    order.len() - 1
                });
                json!(k)
            }
        }
    }
    for e in world.entities.iter() {
        if let Some(w) = e.wire() {
            name(&mut order, w.linked_network);
        }
        if let Some(t) = e.wire_tunnel() {
            for &n in &t.linked_networks {
                name(&mut order, Some(n));
            }
        }
        if let Some(p) = e.wired_pins() {
            for slot in &p.slots {
                name(&mut order, slot.linked_network);
            }
        }
    }
    out.insert(
        "wsys".into(),
        json!([
            if ws.needs_recompute { 1 } else { 0 },
            rect_row(ws.stale_area.area),
            ws.active_network_count()
        ]),
    );
    let slot_rows = |v: &[(EntityId, usize)]| -> Vec<Value> {
        v.iter().map(|(id, k)| json!([id.0, k])).collect()
    };
    let uids = |v: &[EntityId]| -> Vec<u64> { v.iter().map(|e| e.0).collect() };
    for (k, &n) in order.clone().iter().enumerate() {
        let net = ws.network(n);
        out.insert(
            format!("wn:{k}"),
            json!([
                slot_rows(&net.providers),
                slot_rows(&net.receivers),
                slot_rows(&net.all_slots),
                uids(&net.wires),
                uids(&net.tunnels),
                opt_item(&net.current_value),
                if net.value_conflict { 1 } else { 0 }
            ]),
        );
    }
    let pending = |v: &[shapez_sim::wires::PendingFilterItem]| -> Vec<Value> {
        v.iter()
            .map(|p| json!([item_key(&p.item), p.progress]))
            .collect()
    };
    for e in world.entities.iter() {
        let uid = e.uid.0;
        if let Some(p) = e.wired_pins() {
            let row: Vec<Value> = p
                .slots
                .iter()
                .map(|s| name(&mut order, s.linked_network))
                .collect();
            out.insert(format!("wl:{uid}"), Value::Array(row));
        }
        if let Some(w) = e.wire() {
            out.insert(
                format!("wi:{uid}"),
                json!([
                    w.wire_type.name(),
                    w.variant.name(),
                    name(&mut order, w.linked_network)
                ]),
            );
        }
        if let Some(t) = e.wire_tunnel() {
            let row: Vec<Value> = t
                .linked_networks
                .iter()
                .map(|&n| name(&mut order, Some(n)))
                .collect();
            out.insert(format!("wt:{uid}"), Value::Array(row));
        }
        if let Some(sig) = e.constant_signal() {
            out.insert(format!("cs:{uid}"), opt_item(&sig));
        }
        if let Some(t) = e.lever() {
            out.insert(format!("lv:{uid}"), json!(if t { 1 } else { 0 }));
        }
        if let Some(g) = e.logic_gate() {
            out.insert(format!("lg:{uid}"), json!(g.name()));
        }
        if let Some(r) = e.belt_reader() {
            out.insert(
                format!("br:{uid}"),
                json!([
                    opt_item(&r.last_item),
                    r.last_item_times,
                    r.last_throughput,
                    r.last_throughput_computation
                ]),
            );
        }
        if let Some(f) = e.filter() {
            out.insert(
                format!("fi:{uid}"),
                json!([
                    pending(&f.pending_items_to_leave_through),
                    pending(&f.pending_items_to_reject)
                ]),
            );
        }
    }
}

/// The Rust counterpart of upstream `snapshotWorld`.
fn snapshot(world: &World, goals: bool, wires: bool) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    if goals {
        let hg = &world.hub_goals;
        let goal = &hg.current_goal;
        out.insert(
            "hg".into(),
            json!([
                hg.level,
                [
                    goal.definition.to_short_key(),
                    goal.required,
                    goal.reward.name(),
                    if goal.throughput_only { 1 } else { 0 }
                ],
                hg.gained_rewards
                    .iter()
                    .map(|r| r.name())
                    .collect::<Vec<_>>(),
                count_rows(&hg.stored_shapes),
                UpgradeId::ALL
                    .iter()
                    .map(|&u| json!([u.name(), hg.upgrade_level(u)]))
                    .collect::<Vec<_>>(),
                UpgradeId::ALL
                    .iter()
                    .map(|&u| json!([u.name(), world.improvements.get(u)]))
                    .collect::<Vec<_>>(),
            ]),
        );
        let pa = &world.analytics;
        out.insert(
            "an".into(),
            json!([pa.last_analytics_slice, pa.slices_started]),
        );
        for source in DataSource::ALL {
            let slices = &pa.history[source as usize];
            let first = pa.slices_started - slices.len() as u64;
            for (i, slice) in slices.iter().enumerate() {
                if !slice.is_empty() {
                    out.insert(
                        format!("an:{}:{}", source.name(), first + i as u64),
                        count_rows(slice),
                    );
                }
            }
        }
    }
    let t = &world.tickrate;
    out.insert(
        "time".into(),
        json!([
            world.time.time_seconds,
            world.time.logic_time_budget,
            t.current_tick_rate,
            t.delta_ms,
            t.delta_seconds
        ]),
    );
    out.insert(
        "sys".into(),
        json!([
            rect_row(world.ejector_stale_area.area),
            rect_row(world.underground_stale_area.area),
            if world.miner_needs_recompute { 1 } else { 0 }
        ]),
    );
    let path_ids = world.belts.path_ids().to_vec();
    for (i, path) in world.belts.paths().enumerate() {
        out.insert(
            format!("path:{i}"),
            json!([
                path.entity_path.iter().map(|e| e.0).collect::<Vec<_>>(),
                path.items
                    .iter()
                    .map(|(d, item)| json!([d, item_key(item)]))
                    .collect::<Vec<_>>(),
                path.spacing_to_first_item,
                path.total_length,
                path.num_compressed_items_after_first_item,
                opt_num(path.bound_acceptor.target().map(|e| e.0)),
            ]),
        );
    }
    for e in world.entities.iter() {
        entity_rows(world, e, &path_ids, &mut out);
        if (goals || wires)
            && let Some(pins) = e.wired_pins()
        {
            out.insert(
                format!("wp:{}", e.uid.0),
                Value::Array(pins.slots.iter().map(|s| opt_item(&s.value)).collect()),
            );
        }
    }
    if wires {
        snapshot_wires(world, &mut out);
    }
    out
}

fn entity_rows(
    world: &World,
    e: &Entity,
    path_ids: &[shapez_sim::PathId],
    out: &mut BTreeMap<String, Value>,
) {
    let uid = e.uid.0;
    let s = &e.static_map;
    out.insert(
        format!("e:{uid}"),
        json!([
            s.origin.x,
            s.origin.y,
            s.rotation.degrees(),
            s.original_rotation.degrees(),
            s.code.0,
            opt_num(e.belt.map(|b| b.direction.name()))
        ]),
    );
    if let Some(ej) = world.entities.ejector(e.uid) {
        let rows: Vec<Value> = ej
            .slots
            .iter()
            .map(|slot| {
                let path = slot.cached_belt_path.map(|p| {
                    path_ids
                        .iter()
                        .position(|q| *q == p)
                        .map_or(-1, |i| i as i64)
                });
                json!([
                    opt_item(&slot.item),
                    slot.progress,
                    opt_num(slot.cached_target_entity.map(|t| t.0)),
                    opt_num(slot.cached_dest_slot),
                    opt_num(path),
                    opt_item(&slot.last_item)
                ])
            })
            .collect();
        out.insert(format!("ej:{uid}"), Value::Array(rows));
    }
    if let Some(ac) = &e.item_acceptor {
        let rows: Vec<Value> = ac
            .slots
            .iter()
            .map(|slot| {
                json!([
                    slot.pos.x,
                    slot.pos.y,
                    slot.direction.name(),
                    opt_num(slot.filter.map(|f| f.name()))
                ])
            })
            .collect();
        out.insert(format!("ac:{uid}"), Value::Array(rows));
    }
    if let Some(st) = world.entities.storage(e.uid) {
        out.insert(
            format!("st:{uid}"),
            json!([opt_item(&st.stored_item), st.stored_count]),
        );
    }
    if let Some(ub) = world.entities.underground(e.uid) {
        out.insert(
            format!("ub:{uid}"),
            json!([
                ub.mode.name(),
                ub.tier,
                ub.cached_linked_entity
                    .map_or(Value::Null, |(r, d)| json!([opt_num(r.map(|r| r.0)), d])),
                ub.pending_items
                    .iter()
                    .map(|(item, t)| json!([item_key(item), t]))
                    .collect::<Vec<_>>()
            ]),
        );
    }
    if let Some(m) = world.entities.miner(e.uid) {
        out.insert(
            format!("mi:{uid}"),
            json!([
                if m.chainable { 1 } else { 0 },
                m.last_mining_time,
                opt_item(&m.cached_mined_item),
                match m.cached_chained_miner {
                    ChainedMiner::Unknown => Value::Null,
                    ChainedMiner::NoChain => json!(false),
                    ChainedMiner::Miner(id) => json!(id.0),
                },
                m.item_chain_buffer.iter().map(item_key).collect::<Vec<_>>()
            ]),
        );
    }
    if let Some(p) = world.entities.processor(e.uid) {
        out.insert(
            format!("ip:{uid}"),
            json!([
                p.processor_type.name(),
                opt_num(p.processing_requirement.map(|r| r.name())),
                p.inputs_per_charge,
                p.next_output_slot,
                p.input_count,
                p.input_slots
                    .iter()
                    .map(|(slot, item)| json!([slot, item_key(item)]))
                    .collect::<Vec<_>>(),
                p.charges()
                    .map(|c| json!([
                        c.remaining_time,
                        c.items.iter().map(out_item_row).collect::<Vec<_>>()
                    ]))
                    .collect::<Vec<_>>(),
                p.bonus_time,
                p.queued_ejects.iter().map(out_item_row).collect::<Vec<_>>()
            ]),
        );
    }
}

/// JSON equality where numbers compare as f64 (serde keeps integers and
/// floats apart; upstream's numbers are all doubles).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// A fixture's JSON as the savegame value type (key order kept).
fn to_save_value(v: &Value) -> save::Value {
    match v {
        Value::Null => save::Value::Null,
        Value::Bool(b) => save::Value::Bool(*b),
        Value::Number(n) => save::Value::Number(n.as_f64().unwrap()),
        Value::String(s) => save::Value::String(s.clone()),
        Value::Array(a) => save::Value::Array(a.iter().map(to_save_value).collect()),
        Value::Object(o) => save::Value::Object(
            o.iter()
                .map(|(k, v)| (k.clone(), to_save_value(v)))
                .collect(),
        ),
    }
}

/// The first difference between two dumps, as a path, or `None`. Key order
/// counts: it decides the msgpack bytes.
fn dump_diff(a: &save::Value, b: &save::Value, path: &str) -> Option<String> {
    use save::Value as V;
    match (a, b) {
        (V::Number(x), V::Number(y)) if x.to_bits() == y.to_bits() || (x == y && *x != 0.0) => None,
        (V::Array(x), V::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!("{path}: {} items != upstream {}", x.len(), y.len()));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (p, q))| dump_diff(p, q, &format!("{path}[{i}]")))
        }
        (V::Object(x), V::Object(y)) => {
            let kx: Vec<&str> = x.keys().collect();
            let ky: Vec<&str> = y.keys().collect();
            if kx != ky {
                return Some(format!("{path}: keys {kx:?} != upstream {ky:?}"));
            }
            x.iter()
                .find_map(|(k, v)| dump_diff(v, y.get(k).unwrap(), &format!("{path}.{k}")))
        }
        _ if a == b => None,
        _ => Some(format!("{path}: {a:?} != upstream {b:?}")),
    }
}

fn apply_delta(state: &mut BTreeMap<String, Value>, delta: &Value) {
    for (k, v) in delta["set"].as_object().expect("delta.set") {
        state.insert(k.clone(), v.clone());
    }
    for k in delta["del"].as_array().expect("delta.del") {
        state.remove(k.as_str().expect("key"));
    }
}

fn compare(
    actual: &BTreeMap<String, Value>,
    expected: &BTreeMap<String, Value>,
) -> Result<(), String> {
    for (k, e) in expected {
        match actual.get(k) {
            None => return Err(format!("missing {k}: upstream {e}")),
            Some(a) if !same(a, e) => return Err(format!("{k}: {a} != upstream {e}")),
            _ => {}
        }
    }
    for (k, a) in actual {
        if !expected.contains_key(k) {
            return Err(format!("extra {k}: {a} (not in upstream)"));
        }
    }
    Ok(())
}

#[derive(Default, Debug)]
struct Stats {
    scenarios: usize,
    ops: usize,
    ticks: u64,
    rows_compared: usize,
    /// How often rows of each kind changed (activity coverage).
    changes: BTreeMap<String, usize>,
    probes: usize,
    chunks: usize,
    saves: usize,
    loads: usize,
    snapshots: usize,
    save_bytes: usize,
}

const SYSTEMS_PORTED: &[&str] = &[
    "belt",
    "undergroundBelt",
    "miner",
    "storage",
    "itemProcessor",
    "filter",
    "itemEjector",
    "constantSignal",
    "lever",
    "wire",
    "logicGate",
    "beltReader",
];

fn run_scenario(scenario: &Value, stats: &mut Stats) -> Result<(), String> {
    let params = &scenario["params"];
    let imp = &params["improvements"];
    let improvements = Improvements {
        belt: imp["belt"].as_f64().unwrap(),
        miner: imp["miner"].as_f64().unwrap(),
        processors: imp["processors"].as_f64().unwrap(),
        painting: imp["painting"].as_f64().unwrap(),
        puzzle: false,
    };
    let goals = params["goals"].as_bool().unwrap_or(false);
    let wires = params["wires"].as_bool().unwrap_or(false);
    let mut world = (if goals { World::new_game } else { World::new })(
        params["seed"].as_i64().unwrap(),
        params["tickRate"].as_f64().unwrap(),
        improvements,
    );

    let order: Vec<&str> = scenario["systemOrder"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .filter(|s| SYSTEMS_PORTED.contains(s))
        .collect();
    if order != SYSTEMS_PORTED {
        return Err(format!("upstream system order changed: {order:?}"));
    }

    let mut extras = SaveExtras::default();
    let mut last_dump: Option<save::Value> = None;

    let mut expected = BTreeMap::new();
    apply_delta(&mut expected, &scenario["init"]);
    compare(&snapshot(&world, goals, wires), &expected)
        .map_err(|e| format!("initial state: {e}"))?;

    for (oi, op) in scenario["ops"].as_array().unwrap().iter().enumerate() {
        let x = op["x"].as_i64().unwrap_or(0) as i32;
        let y = op["y"].as_i64().unwrap_or(0) as i32;
        let mut summary = op.clone();
        summary.as_object_mut().unwrap().remove("d");
        let ctx = |msg: String| format!("op #{oi} {summary}: {msg}");
        let result = &op["result"];
        let actual_result: Value = match op["op"].as_str().unwrap() {
            "place" => {
                let building = MetaBuilding::from_id(op["building"].as_str().unwrap())
                    .unwrap_or_else(|| panic!("unknown building {}", op["building"]));
                let variant = Variant::from_name(op["variant"].as_str().unwrap_or("default"))
                    .unwrap_or_else(|| panic!("unknown variant {}", op["variant"]));
                let rotation =
                    Rotation::from_degrees(op["rotation"].as_i64().unwrap() as i32).unwrap();
                let uid = world.place_building_like_player(
                    building,
                    TileVec::new(x, y),
                    rotation,
                    variant,
                );
                opt_num(uid.map(|u| u.0))
            }
            "remove" => {
                let layer = match op["layer"].as_str().unwrap_or("regular") {
                    "regular" => Layer::Regular,
                    "wires" => Layer::Wires,
                    other => panic!("unknown layer {other}"),
                };
                json!(world.delete_building_at_layer(TileVec::new(x, y), layer))
            }
            "signal" => match world.map.layer_content_xy(x, y, Layer::Wires) {
                Some(id) => match world.entities.get_mut(id).unwrap().constant_signal_mut() {
                    Some(sig) => {
                        *sig = op["item"].as_str().map(parse_item);
                        json!(true)
                    }
                    None => json!(false),
                },
                None => json!(false),
            },
            "lever" => match world.map.layer_content_xy(x, y, Layer::Regular) {
                Some(id) => match world.entities.get_mut(id).unwrap().lever_mut() {
                    Some(t) => {
                        *t = !*t;
                        json!(true)
                    }
                    None => json!(false),
                },
                None => json!(false),
            },
            "clear" => match world.map.layer_content_xy(x, y, Layer::Regular) {
                Some(id) => {
                    world.clear_building_contents(id);
                    json!(true)
                }
                None => json!(false),
            },
            "insert" => {
                let item = parse_item(op["item"].as_str().unwrap());
                let speed = world.belt_progress_per_tick();
                match world.map.layer_content_xy(x, y, Layer::Regular) {
                    Some(id) if world.entities.get(id).unwrap().belt.is_some() => json!(
                        world
                            .belt_path_of_mut(id)
                            .unwrap()
                            .try_accept_item(item, speed)
                    ),
                    _ => Value::Null,
                }
            }
            "tick" => {
                let mut n = 0;
                for _ in 0..op["n"].as_u64().unwrap() {
                    n += world.tick();
                }
                stats.ticks += n;
                json!(n)
            }
            "advance" => {
                let n = world.advance(op["ms"].as_f64().unwrap());
                stats.ticks += n;
                json!(n)
            }
            "improve" => {
                assert!(
                    world
                        .improvements
                        .set(op["key"].as_str().unwrap(), op["value"].as_f64().unwrap()),
                    "unknown improvement"
                );
                Value::Null
            }
            "deliver" | "deliverGoal" => {
                let seed = world.map.seed;
                for _ in 0..op["n"].as_u64().unwrap_or(1) {
                    let shape = if op["op"] == "deliver" {
                        Shape::parse(op["shape"].as_str().unwrap()).unwrap()
                    } else {
                        world.hub_goals.current_goal.definition
                    };
                    world
                        .hub_goals
                        .handle_definition_delivered(&shape, &mut world.analytics, seed);
                }
                Value::Null
            }
            "blueprint" => {
                // HUDMassSelector.onMouseUp's selection (a Set, in insertion
                // order), then copy or cut, rotate and click.
                let from: Vec<i32> = op["from"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_i64().unwrap() as i32)
                    .collect();
                let mut uids: Vec<EntityId> = Vec::new();
                for x in from[0].min(from[2])..=from[0].max(from[2]) {
                    for y in from[1].min(from[3])..=from[1].max(from[3]) {
                        if let Some(id) = world.map.layer_content_xy(x, y, Layer::Regular)
                            && world.can_delete_building(id)
                            && !uids.contains(&id)
                        {
                            uids.push(id);
                        }
                    }
                }
                match Blueprint::from_uids(&world, &uids) {
                    None => Value::Null,
                    Some(mut bp) => {
                        let cut = op["cut"].as_bool().unwrap();
                        bp.is_next_paste_free = cut;
                        if cut {
                            for &id in &uids {
                                world.try_delete_building(id);
                            }
                        }
                        let rotate = op["rotate"].as_i64().unwrap();
                        for _ in 0..rotate.abs() {
                            if rotate > 0 {
                                bp.rotate_cw();
                            } else {
                                bp.rotate_ccw();
                            }
                        }
                        let clicks: Vec<Value> = op["at"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|t| {
                                if !bp.can_afford(&world) {
                                    return json!("unaffordable");
                                }
                                let tile = TileVec::new(
                                    t[0].as_i64().unwrap() as i32,
                                    t[1].as_i64().unwrap() as i32,
                                );
                                json!(bp.try_place(&mut world, tile))
                            })
                            .collect();
                        json!({ "cost": bp.cost(), "clicks": clicks })
                    }
                }
            }
            "unlock" => {
                let id = UpgradeId::from_name(op["upgrade"].as_str().unwrap()).unwrap();
                json!(world.try_unlock_upgrade(id))
            }
            "setLevel" => {
                world.hub_goals.level = op["level"].as_u64().unwrap();
                let seed = world.map.seed;
                world.hub_goals.compute_next_goal(seed);
                Value::Null
            }
            "save" => {
                let dump = world.to_dump(&extras);
                let upstream = to_save_value(result);
                if let Some(diff) = dump_diff(&dump, &upstream, "dump") {
                    return Err(ctx(diff));
                }
                let bytes = msgpack::encode(&dump);
                stats.saves += 1;
                stats.save_bytes += bytes.len();
                last_dump = Some(dump);
                result.clone()
            }
            "load" => {
                let dump = last_dump.as_ref().expect("load before any save");
                let decoded = msgpack::decode(&msgpack::encode(dump))
                    .map_err(|e| ctx(format!("msgpack: {e}")))?;
                if let Some(diff) = dump_diff(&decoded, dump, "msgpack round trip") {
                    return Err(ctx(diff));
                }
                let (loaded, loaded_extras) =
                    World::from_dump(&decoded, params["tickRate"].as_f64().unwrap())
                        .map_err(|e| ctx(format!("load failed: {e}")))?;
                world = loaded;
                extras = loaded_extras;
                // (Saving again needn't give the same dump: round4Digits
                // isn't idempotent, 9.761 saves as 9.7609, in upstream too.)
                stats.loads += 1;
                Value::Null
            }
            other => panic!("unknown op {other}"),
        };
        if !same(&actual_result, result) {
            return Err(ctx(format!("result {actual_result} != upstream {result}")));
        }
        apply_delta(&mut expected, &op["d"]);
        // The entity manager's per-component lists match the entities.
        world.entities.check_index();
        let actual = snapshot(&world, goals, wires);
        compare(&actual, &expected).map_err(ctx)?;
        stats.ops += 1;
        stats.rows_compared += expected.len();
        for k in op["d"]["set"].as_object().unwrap().keys() {
            let kind = k.split(':').next().unwrap().to_string();
            *stats.changes.entry(kind).or_default() += 1;
        }
    }

    for probe in scenario["lowerLayerProbes"].as_array().unwrap() {
        let (px, py) = (
            probe["x"].as_i64().unwrap() as i32,
            probe["y"].as_i64().unwrap() as i32,
        );
        let actual = world
            .map
            .lower_layer_content_xy(px, py)
            .map(|r| resource_key(&r));
        let expected = probe["item"].as_str().map(str::to_string);
        if actual != expected {
            return Err(format!(
                "lower layer at {px},{py}: {actual:?} != upstream {expected:?}"
            ));
        }
        stats.probes += 1;
    }

    let exp_chunks = scenario["chunks"].as_array().unwrap();
    let chunks = world.map.chunks();
    if chunks.len() != exp_chunks.len() {
        return Err(format!(
            "chunk count {} != upstream {}",
            chunks.len(),
            exp_chunks.len()
        ));
    }
    for (c, e) in chunks.iter().zip(exp_chunks) {
        let uids = |v: &Value| -> Vec<u64> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|u| u.as_u64().unwrap())
                .collect()
        };
        let act = (
            format!("{}|{}", c.x, c.y),
            c.contained_entities.iter().map(|u| u.0).collect::<Vec<_>>(),
            c.contained_regular.iter().map(|u| u.0).collect::<Vec<_>>(),
        );
        let exp = (
            e["id"].as_str().unwrap().to_string(),
            uids(&e["contained"]),
            uids(&e["regular"]),
        );
        if act != exp {
            return Err(format!("chunk {act:?} != upstream {exp:?}"));
        }
        stats.chunks += 1;
    }
    let dump = world.to_dump(&SaveExtras::default());
    // The save file's blocks give the same dump, and load to the same game.
    let snapshot = world.snapshot(&SaveExtras::default());
    if let Some(diff) = dump_diff(&snapshot.to_dump().0, &dump, "snapshot") {
        return Err(diff);
    }
    match (
        World::from_dump(&dump, 60.0),
        World::from_snapshot(&snapshot, 60.0),
    ) {
        (Ok((mut a, _)), Some((mut b, _))) => {
            for ticks in [0, 300] {
                for _ in 0..ticks {
                    a.tick();
                    b.tick();
                }
                let all = |w: &World| format!("{:?} {:?} {:?}", w.entities, w.belts, w.wires);
                if all(&a) != all(&b) || !same_chunks(a.map.chunks(), b.map.chunks()) {
                    return Err(format!("the snapshot's game differs after {ticks} ticks"));
                }
            }
            stats.snapshots += 1;
        }
        (Err(_), None) => {}
        (a, b) => {
            return Err(format!(
                "from_dump: {:?}, from_snapshot loads: {}",
                a.map(|_| "loads"),
                b.is_some()
            ));
        }
    }
    stats.scenarios += 1;
    Ok(())
}

/// Whether two maps' chunks are the same in everything but their stamps,
/// which no two chunks share.
fn same_chunks(a: &[MapChunk], b: &[MapChunk]) -> bool {
    let all = |chunk: &MapChunk| {
        let text = format!("{chunk:?}");
        let end = format!(", stamp: {} }}", chunk.stamp());
        text.strip_suffix(&end)
            .expect("stamp comes last")
            .to_owned()
    };
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| all(a) == all(b))
}

fn run_fixture(name: &str) -> Stats {
    run_fixture_at(&format!(
        "{}/../../tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
}

fn run_fixture_at(path: &str) -> Stats {
    let name = path.rsplit('/').next().unwrap_or(path);
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read fixture {path}: {e}"));
    let doc: Value = serde_json::from_str(&raw).expect("parse fixture json");
    assert_eq!(
        doc["upstreamIntegrityReports"].as_array().map(Vec::len),
        Some(0),
        "upstream's own belt path integrity checks failed while recording"
    );
    let mut stats = Stats::default();
    let mut failures = Vec::new();
    let scenarios = doc["scenarios"].as_array().unwrap();
    for scenario in scenarios {
        if let Err(e) = run_scenario(scenario, &mut stats) {
            failures.push(format!("{}: {e}", scenario["name"].as_str().unwrap()));
        }
    }
    eprintln!("{name}: {stats:?}");
    assert!(
        failures.is_empty(),
        "{} of {} scenarios diverge:\n{}",
        failures.len(),
        scenarios.len(),
        failures.join("\n")
    );
    stats
}

fn changes(stats: &Stats, kind: &str) -> usize {
    stats.changes.get(kind).copied().unwrap_or(0)
}

#[test]
fn belts_match_upstream() {
    let stats = run_fixture("belt_oracle.json");
    assert!(
        stats.ops > 5000 && changes(&stats, "path") > 3000,
        "belt fixture unexpectedly small: {stats:?}"
    );
}

#[test]
fn machines_match_upstream() {
    let stats = run_fixture("machine_oracle.json");
    assert!(stats.ticks > 50_000, "too few ticks: {stats:?}");
    for (kind, min) in [
        ("ip", 1000),
        ("ub", 300),
        ("mi", 400),
        ("ej", 2000),
        ("st", 100),
    ] {
        assert!(
            changes(&stats, kind) >= min,
            "too little {kind} activity in the machine fixture: {stats:?}"
        );
    }
}

#[test]
fn hub_goals_and_buildings_match_upstream() {
    let stats = run_fixture("hub_oracle.json");
    assert!(stats.ticks > 50_000, "too few ticks: {stats:?}");
    for (kind, min) in [("hg", 300), ("an", 200), ("ip", 1000), ("ej", 1000)] {
        assert!(
            changes(&stats, kind) >= min,
            "too little {kind} activity in the hub fixture: {stats:?}"
        );
    }
}

#[test]
fn blueprints_match_upstream() {
    let stats = run_fixture("blueprint_oracle.json");
    assert!(
        stats.ops > 3000 && changes(&stats, "path") > 1000,
        "blueprint fixture unexpectedly small: {stats:?}"
    );
}

#[test]
fn saves_match_upstream() {
    let stats = run_fixture("save_oracle.json");
    assert!(
        stats.saves >= 200 && stats.loads >= 150,
        "too few saves: {stats:?}"
    );
    for (kind, min) in [
        ("ip", 800),
        ("ub", 500),
        ("mi", 200),
        ("st", 75),
        ("hg", 120),
    ] {
        assert!(
            changes(&stats, kind) >= min,
            "too little {kind} activity in the save fixture: {stats:?}"
        );
    }
}

/// The msgpack bytes of upstream's dumps, from an independent encoder
/// (`tools/oracle/gen_msgpack_interop.py`): ours must be identical, and
/// decoding theirs must give the dump back.
#[test]
fn savegame_bytes_match_another_msgpack_encoder() {
    let dir = format!("{}/../../tests/fixtures", env!("CARGO_MANIFEST_DIR"));
    let doc: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{dir}/save_oracle.json")).unwrap())
            .unwrap();
    let blob = std::fs::read(format!("{dir}/save_msgpack_interop.bin")).unwrap();
    let mut rest = &blob[..];
    let mut checked = 0;
    for scenario in doc["scenarios"].as_array().unwrap() {
        let name = scenario["name"].as_str().unwrap();
        let dump = scenario["ops"]
            .as_array()
            .unwrap()
            .iter()
            .rfind(|op| op["op"] == "save")
            .map(|op| to_save_value(&op["result"]))
            .unwrap();
        let len = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize;
        let theirs = &rest[4..4 + len];
        rest = &rest[4 + len..];
        let ours = msgpack::encode(&dump);
        if let Some(at) = ours.iter().zip(theirs).position(|(a, b)| a != b) {
            panic!("{name}: msgpack differs at byte {at} of {}", theirs.len());
        }
        assert_eq!(ours.len(), theirs.len(), "{name}: msgpack length");
        let decoded = msgpack::decode(theirs).unwrap();
        assert_eq!(dump_diff(&decoded, &dump, "decoded"), None, "{name}");
        checked += 1;
    }
    assert!(rest.is_empty() && checked == 27, "fixture out of date");
}

/// The level list, the upgrade tiers and freeplay goals for several seeds.
#[test]
fn goal_tables_match_upstream() {
    let path = format!(
        "{}/../../tests/fixtures/hub_oracle.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let tables = &doc["tables"];

    let levels: Vec<Value> = REGULAR_MODE_LEVELS
        .iter()
        .map(|l| {
            json!([
                l.shape,
                l.required,
                l.reward.name(),
                if l.throughput_only { 1 } else { 0 }
            ])
        })
        .collect();
    assert!(
        same(&Value::Array(levels), &tables["levels"]),
        "level table differs"
    );

    let mut tiers_checked = 0;
    for id in UpgradeId::ALL {
        let expected = &tables["upgrades"][id.name()];
        let tiers = &upgrades()[id.index()];
        assert_eq!(
            tiers.len() as u64,
            expected["count"].as_u64().unwrap(),
            "{}",
            id.name()
        );
        for row in expected["tiers"].as_array().unwrap() {
            let i = row[0].as_u64().unwrap() as usize;
            let t = &tiers[i];
            let actual = json!([
                i,
                t.improvement,
                if t.exclude_previous { 1 } else { 0 },
                t.required
                    .iter()
                    .map(|r| json!([r.shape, r.amount]))
                    .collect::<Vec<_>>()
            ]);
            assert!(
                same(&actual, row),
                "{} tier {i}: {actual} != upstream {row}",
                id.name()
            );
            tiers_checked += 1;
        }
    }
    assert!(tiers_checked >= 4 * 40);

    let mut goals_checked = 0;
    for (seed, rows) in tables["freeplay"].as_object().unwrap() {
        let seed: i64 = seed.parse().unwrap();
        let mut goals = shapez_sim::HubGoals::new(seed);
        for row in rows.as_array().unwrap() {
            goals.level = row[0].as_u64().unwrap();
            goals.compute_next_goal(seed);
            let actual = json!([
                goals.level,
                goals.current_goal.definition.to_short_key(),
                goals.current_goal.required
            ]);
            assert!(
                same(&actual, row),
                "seed {seed}: {actual} != upstream {row}"
            );
            goals_checked += 1;
        }
    }
    assert!(goals_checked > 1500);
}

#[test]
fn wires_match_upstream() {
    let stats = run_fixture("wires_oracle.json");
    assert!(
        stats.ops > 5000,
        "wires fixture unexpectedly small: {stats:?}"
    );
    for (kind, min) in [
        ("wn", 1500),
        ("wi", 2000),
        ("wl", 2000),
        ("wt", 300),
        ("wp", 1000),
        ("cs", 300),
        ("lv", 100),
        ("br", 500),
        ("fi", 100),
        ("lg", 300),
    ] {
        assert!(
            changes(&stats, kind) >= min,
            "too little {kind} activity in the wires fixture: {stats:?}"
        );
    }
}

/// Longer runs, recorded on demand with the generators' FUZZ_COUNT,
/// FUZZ_OPS, FUZZ_SEED_OFFSET, FUZZ_ONLY and FIXTURE_OUT (see
/// tools/oracle): `SHAPEZ_LONG_FIXTURES=a.json,b.json cargo test --release
/// --test differential_world -- --ignored long_runs`.
#[test]
#[ignore = "needs fixtures recorded with the generators' FUZZ_* settings"]
fn long_runs_match_upstream() {
    let paths = std::env::var("SHAPEZ_LONG_FIXTURES").expect("SHAPEZ_LONG_FIXTURES");
    for path in paths.split(',').filter(|p| !p.is_empty()) {
        run_fixture_at(path);
    }
}
