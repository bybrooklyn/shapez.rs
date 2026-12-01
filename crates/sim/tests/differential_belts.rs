//! Differential test: map container, entity storage, building placement and
//! conveyor belts against REAL upstream code.
//!
//! Fixture from `tools/oracle/gen_belt_fixture.mjs`, which runs upstream's
//! `BaseMap`, `EntityManager`, `GameLogic`, `BeltSystem`, `BeltPath`,
//! `MetaBeltBuilding` and `MetaStorageBuilding` under Node. Every scenario is
//! replayed operation by operation; after each operation the complete belt
//! state (path order, belt membership, every item's `nextDistance` as an exact
//! f64, `spacingToFirstItem`, `totalLength`, `numCompressedItemsAfterFirstItem`,
//! bound acceptor), the entity table and the storage contents must match
//! upstream exactly. Chunk bookkeeping and lower-layer lookups through the map
//! are compared at the end of each scenario.

use serde_json::Value;
use shapez_sim::geometry::{Rotation, TileVec};
use shapez_sim::item::Item;
use shapez_sim::map::Layer;
use shapez_sim::{Color, MapResource, MetaBuilding, Shape, Variant, World};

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

fn resource_key(r: &MapResource) -> String {
    match r {
        MapResource::Shape(s) => format!("shape:{}", s.to_short_key()),
        MapResource::Color(c) => format!("color:{}", c.name()),
    }
}

fn opt_uid(v: &Value) -> Option<u64> {
    v.as_u64()
}

/// Compares the Rust world against one recorded upstream snapshot; returns the
/// first difference.
fn compare_state(world: &World, state: &Value) -> Result<(), String> {
    let expected_paths = state["paths"].as_array().unwrap();
    let actual: Vec<_> = world.belts.paths().collect();
    if actual.len() != expected_paths.len() {
        return Err(format!(
            "path count {} != upstream {}",
            actual.len(),
            expected_paths.len()
        ));
    }
    for (pi, (path, exp)) in actual.iter().zip(expected_paths).enumerate() {
        let exp_entities: Vec<u64> = exp["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect();
        let act_entities: Vec<u64> = path.entity_path.iter().map(|e| e.0).collect();
        if act_entities != exp_entities {
            return Err(format!(
                "path #{pi} entities {act_entities:?} != upstream {exp_entities:?}"
            ));
        }
        let check = |name: &str, a: f64, e: f64| {
            if a == e {
                Ok(())
            } else {
                Err(format!("path #{pi} {name} {a:?} != upstream {e:?}"))
            }
        };
        check(
            "totalLength",
            path.total_length,
            exp["length"].as_f64().unwrap(),
        )?;
        check(
            "spacingToFirstItem",
            path.spacing_to_first_item,
            exp["spacing"].as_f64().unwrap(),
        )?;
        let exp_compressed = exp["compressed"].as_i64().unwrap();
        if path.num_compressed_items_after_first_item != exp_compressed {
            return Err(format!(
                "path #{pi} numCompressed {} != upstream {exp_compressed}",
                path.num_compressed_items_after_first_item
            ));
        }
        let exp_acceptor = opt_uid(&exp["acceptor"]);
        let act_acceptor = path.bound_acceptor.target().map(|e| e.0);
        if act_acceptor != exp_acceptor {
            return Err(format!(
                "path #{pi} acceptor {act_acceptor:?} != upstream {exp_acceptor:?}"
            ));
        }
        let exp_items = exp["items"].as_array().unwrap();
        if path.items.len() != exp_items.len() {
            return Err(format!(
                "path #{pi} item count {} != upstream {}",
                path.items.len(),
                exp_items.len()
            ));
        }
        for (ii, ((d, item), e)) in path.items.iter().zip(exp_items).enumerate() {
            let ed = e[0].as_f64().unwrap();
            let ek = e[1].as_str().unwrap();
            if *d != ed || item_key(item) != ek {
                return Err(format!(
                    "path #{pi} item #{ii} ({d:?}, {}) != upstream ({ed:?}, {ek})",
                    item_key(item)
                ));
            }
        }
    }

    if let Some(exp_entities) = state.get("entities") {
        let exp_entities = exp_entities.as_array().unwrap();
        let actual: Vec<_> = world.entities.iter().collect();
        if actual.len() != exp_entities.len() {
            return Err(format!(
                "entity count {} != upstream {}",
                actual.len(),
                exp_entities.len()
            ));
        }
        for (e, row) in actual.iter().zip(exp_entities) {
            let r = row.as_array().unwrap();
            let s = &e.static_map;
            let act = (
                e.uid.0,
                s.origin.x as i64,
                s.origin.y as i64,
                s.rotation.degrees() as i64,
                s.original_rotation.degrees() as i64,
                s.code.0 as u64,
                e.belt.map(|b| b.direction.name().to_string()),
            );
            let exp = (
                r[0].as_u64().unwrap(),
                r[1].as_i64().unwrap(),
                r[2].as_i64().unwrap(),
                r[3].as_i64().unwrap(),
                r[4].as_i64().unwrap(),
                r[5].as_u64().unwrap(),
                r[6].as_str().map(str::to_string),
            );
            if act != exp {
                return Err(format!("entity {act:?} != upstream {exp:?}"));
            }
        }
    }

    let exp_storages = state["storages"].as_array().unwrap();
    let actual: Vec<_> = world
        .entities
        .iter()
        .filter(|e| e.storage.is_some())
        .collect();
    if actual.len() != exp_storages.len() {
        return Err(format!(
            "storage count {} != upstream {}",
            actual.len(),
            exp_storages.len()
        ));
    }
    for (e, row) in actual.iter().zip(exp_storages) {
        let st = e.storage.as_ref().unwrap();
        let act = (
            e.uid.0,
            st.stored_item.as_ref().map(item_key),
            st.stored_count,
        );
        let exp = (
            row[0].as_u64().unwrap(),
            row[1].as_str().map(str::to_string),
            row[2].as_u64().unwrap(),
        );
        if act != exp {
            return Err(format!("storage {act:?} != upstream {exp:?}"));
        }
    }
    Ok(())
}

fn run_scenario(scenario: &Value, stats: &mut Stats) -> Result<(), String> {
    let params = &scenario["params"];
    let mut world = World::new(
        params["seed"].as_i64().unwrap(),
        params["deltaSeconds"].as_f64().unwrap(),
    );
    world.belt_base_speed = params["beltBaseSpeed"].as_f64().unwrap();

    for (oi, op) in scenario["ops"].as_array().unwrap().iter().enumerate() {
        let x = op["x"].as_i64().unwrap_or(0) as i32;
        let y = op["y"].as_i64().unwrap_or(0) as i32;
        let ctx = |msg: String| {
            format!(
                "op #{oi} {}: {msg}",
                serde_json::to_string(&strip_state(op)).unwrap()
            )
        };
        let result = &op["result"];
        match op["op"].as_str().unwrap() {
            "place" => {
                let building = match op["building"].as_str().unwrap() {
                    "belt" => MetaBuilding::Belt,
                    "storage" => MetaBuilding::Storage,
                    other => panic!("unknown building {other}"),
                };
                let rotation =
                    Rotation::from_degrees(op["rotation"].as_i64().unwrap() as i32).unwrap();
                let uid = world.place_building_like_player(
                    building,
                    TileVec::new(x, y),
                    rotation,
                    Variant::Default,
                );
                if uid.map(|u| u.0) != result.as_u64() {
                    return Err(ctx(format!("placed {uid:?} != upstream {result}")));
                }
                stats.places += 1;
            }
            "remove" => {
                let removed = world.delete_building_at(TileVec::new(x, y));
                if Some(removed) != result.as_bool() {
                    return Err(ctx(format!("removed {removed} != upstream {result}")));
                }
                stats.removes += 1;
            }
            "insert" => {
                let item = parse_item(op["item"].as_str().unwrap());
                let speed = world.belt_progress_per_tick();
                let accepted = match world.map.layer_content_xy(x, y, Layer::Regular) {
                    Some(id) if world.entities.get(id).unwrap().belt.is_some() => Some(
                        world
                            .belt_path_of_mut(id)
                            .unwrap()
                            .try_accept_item(item, speed),
                    ),
                    _ => None,
                };
                if accepted != result.as_bool() {
                    return Err(ctx(format!("insert {accepted:?} != upstream {result}")));
                }
                stats.inserts += 1;
            }
            "tick" => {
                for _ in 0..op["n"].as_u64().unwrap() {
                    world.tick();
                    stats.ticks += 1;
                }
            }
            other => panic!("unknown op {other}"),
        }
        compare_state(&world, &op["state"]).map_err(ctx)?;
        stats.states += 1;
        for p in world.belts.paths() {
            stats.items_compared += p.items.len();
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
        let id = format!("{}|{}", c.x, c.y);
        let uids = |v: &Value| -> Vec<u64> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|u| u.as_u64().unwrap())
                .collect()
        };
        let act = (
            id,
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
    Ok(())
}

fn strip_state(op: &Value) -> Value {
    let mut o = op.clone();
    if let Some(m) = o.as_object_mut() {
        m.remove("state");
    }
    o
}

#[derive(Default, Debug)]
struct Stats {
    places: usize,
    removes: usize,
    inserts: usize,
    ticks: usize,
    states: usize,
    items_compared: usize,
    probes: usize,
    chunks: usize,
}

#[test]
fn world_and_belts_match_upstream() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/belt_oracle.json"
    );
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read fixture {path}: {e}"));
    let doc: Value = serde_json::from_str(&raw).expect("parse fixture json");

    let mut stats = Stats::default();
    let mut failures = Vec::new();
    let scenarios = doc["scenarios"].as_array().unwrap();
    for scenario in scenarios {
        if let Err(e) = run_scenario(scenario, &mut stats) {
            failures.push(format!("{}: {e}", scenario["name"].as_str().unwrap()));
        }
    }
    eprintln!("{} scenarios, {stats:?}", scenarios.len());
    assert!(
        failures.is_empty(),
        "{} of {} scenarios diverge:\n{}",
        failures.len(),
        scenarios.len(),
        failures.join("\n")
    );
    assert!(
        stats.states > 5000 && stats.items_compared > 5000,
        "fixture unexpectedly small: {stats:?}"
    );
}
