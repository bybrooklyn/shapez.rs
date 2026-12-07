//! Repairing a damaged game (`World::from_dump_repairing`): each case takes
//! a dump upstream wrote, damages it the way a bad edit, a cut-off write or
//! a bug would, and checks that the game loads with only the damaged part
//! changed and the change described.

use serde_json::Value as Json;
use shapez_sim::World;
use shapez_sim::save::Value;

fn to_value(v: &Json) -> Value {
    match v {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => Value::Number(n.as_f64().unwrap()),
        Json::String(s) => Value::String(s.clone()),
        Json::Array(a) => Value::Array(a.iter().map(to_value).collect()),
        Json::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), to_value(v))).collect()),
    }
}

/// The last dump of the `busy_processors` scenario, as JSON (easy to edit).
fn upstream_dump() -> Json {
    let path = format!(
        "{}/../../tests/fixtures/save_oracle.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let doc: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let scenario = doc["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "busy_processors")
        .unwrap();
    scenario["ops"]
        .as_array()
        .unwrap()
        .iter()
        .rfind(|op| op["op"] == "save")
        .unwrap()["result"]
        .clone()
}

fn repair(dump: &Json) -> Result<(World, Vec<String>), String> {
    World::from_dump_repairing(&to_value(dump), 60.0)
        .map(|(w, _, fixes)| (w, fixes))
        .map_err(|e| e.to_string())
}

fn entity_count(dump: &Json) -> usize {
    dump["entities"].as_array().unwrap().len()
}

/// Belts are codes 1 to 3 (their saved form has no `Belt` entry).
fn is_belt(entity: &Json) -> bool {
    matches!(
        entity["components"]["StaticMapEntity"]["code"].as_u64(),
        Some(1..=3)
    )
}

/// Entities that are not belts (removing one leaves the belt paths whole).
fn not_belts(dump: &Json) -> Vec<usize> {
    dump["entities"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, e)| !is_belt(e))
        .map(|(i, _)| i)
        .collect()
}

fn a_belt(dump: &Json) -> usize {
    dump["entities"]
        .as_array()
        .unwrap()
        .iter()
        .position(is_belt)
        .unwrap()
}

#[test]
fn a_sound_game_loads_unchanged() {
    let dump = upstream_dump();
    let (world, fixes) = repair(&dump).unwrap();
    assert!(fixes.is_empty(), "{fixes:?}");
    let (plain, extras) = World::from_dump(&to_value(&dump), 60.0).unwrap();
    assert_eq!(world.to_dump(&extras), plain.to_dump(&extras));
}

#[test]
fn a_damaged_building_is_removed_and_the_rest_kept() {
    let mut dump = upstream_dump();
    let n = entity_count(&dump);
    let i = not_belts(&dump)[0];
    let origin = dump["entities"][i]["components"]["StaticMapEntity"]["origin"].clone();
    dump["entities"][i]["components"]["StaticMapEntity"]["rotation"] = 45.into();
    let (mut world, fixes) = repair(&dump).unwrap();
    assert_eq!(world.entities.len(), n - 1);
    assert_eq!(
        fixes,
        vec![format!(
            "a building at ({}, {}) could not be read and was removed",
            origin["x"], origin["y"]
        )]
    );
    for _ in 0..300 {
        world.tick();
    }
}

fn items_on_belts(world: &World) -> usize {
    world.belts.paths().map(|p| p.items.len()).sum()
}

#[test]
fn a_damaged_belt_costs_only_its_own_line() {
    let mut dump = upstream_dump();
    let n = entity_count(&dump);
    let (sound, _) = repair(&dump).unwrap();
    let before = items_on_belts(&sound);
    let i = a_belt(&dump);
    dump["entities"][i]["uid"] = "?".into();
    let (mut world, fixes) = repair(&dump).unwrap();
    assert_eq!(world.entities.len(), n - 1);
    assert_eq!(fixes.len(), 2, "{fixes:?}");
    assert!(fixes[0].ends_with("could not be read and was removed"));
    assert!(
        fixes[1].starts_with("a belt line was reconnected"),
        "{fixes:?}"
    );
    // The other lines keep their items.
    let lost: usize = fixes[1]
        .split("; ")
        .nth(1)
        .and_then(|t| t.split(' ').next())
        .map_or(0, |n| n.parse().unwrap());
    assert_eq!(items_on_belts(&world), before - lost);
    assert!(items_on_belts(&world) > 0);
    // Every belt is on a path, and the game runs.
    for id in world.entities.belt_entities() {
        assert!(
            world.belt_path_of(id).is_some(),
            "belt {} has no path",
            id.0
        );
    }
    world.entities.check_index();
    for _ in 0..300 {
        world.tick();
    }
}

#[test]
fn a_lost_belt_path_line_rejoins_its_belts() {
    // What a damaged line in a text save leaves: a path missing.
    let mut dump = upstream_dump();
    dump["beltPaths"].as_array_mut().unwrap().remove(0);
    let (world, fixes) = repair(&dump).unwrap();
    assert!(
        fixes.is_empty(),
        "the file's own report covers it: {fixes:?}"
    );
    for id in world.entities.belt_entities() {
        assert!(
            world.belt_path_of(id).is_some(),
            "belt {} has no path",
            id.0
        );
    }
    assert!(
        World::from_dump(&to_value(&dump), 60.0).is_err(),
        "strict still refuses"
    );
}

#[test]
fn several_buildings_with_the_same_damage_all_go() {
    let mut dump = upstream_dump();
    let n = entity_count(&dump);
    let bad: Vec<usize> = not_belts(&dump).into_iter().take(3).collect();
    for &i in &bad {
        dump["entities"][i]["components"]["StaticMapEntity"]["rotation"] = 45.into();
    }
    let (world, fixes) = repair(&dump).unwrap();
    assert_eq!(world.entities.len(), n - 3);
    assert_eq!(fixes.len(), 3, "{fixes:?}");
}

#[test]
fn a_copied_building_and_a_lagging_counter() {
    let mut dump = upstream_dump();
    let n = entity_count(&dump);
    let first = dump["entities"][0]["uid"].clone();
    dump["entities"][1]["uid"] = first;
    let (world, fixes) = repair(&dump).unwrap();
    assert!(
        fixes[0].starts_with("a second copy of a building"),
        "{fixes:?}"
    );
    assert!(world.entities.len() < n);

    let mut dump = upstream_dump();
    dump["entityMgr"]["nextUid"] = dump["entities"][0]["uid"].clone();
    let (world, fixes) = repair(&dump).unwrap();
    assert_eq!(world.entities.len(), n);
    assert_eq!(
        fixes,
        vec!["the building counter was behind and was moved on"]
    );
}

#[test]
fn damaged_settings_and_progress_are_reset_one_by_one() {
    let mut dump = upstream_dump();
    let n = entity_count(&dump);
    let o = dump.as_object_mut().unwrap();
    o.remove("camera");
    o.remove("waypoints");
    dump["time"]["timeSeconds"] = "soon".into();
    dump["hubGoals"]["upgradeLevels"]["belt"] = 1e12.into();
    dump["hubGoals"]["storedShapes"]["CuCuCuCu"] = (-3).into();
    dump["hubGoals"]["gainedRewards"] = serde_json::json!(["reward_cutter_and_trash", 7]);
    dump["pinnedShapes"]["shapes"] = serde_json::json!([5, "CuCuCuCu"]);
    dump["modExtraData"] = 1.into();
    let (world, fixes) = repair(&dump).unwrap();
    assert_eq!(world.entities.len(), n, "no building lost: {fixes:?}");
    for expected in [
        "the game clock",
        "the camera",
        "the belt upgrade was past its last tier",
        "the hub's count of CuCuCuCu",
        "an unlock could not be read",
        "a pinned shape could not be read",
        "the markers",
        "mod data",
    ] {
        assert!(
            fixes.iter().any(|f| f.starts_with(expected)),
            "no fix starting {expected:?} in {fixes:?}"
        );
    }
    assert_eq!(fixes.len(), 8, "{fixes:?}");
}

#[test]
fn what_cant_be_fixed_without_guessing_is_refused() {
    let mut dump = upstream_dump();
    dump.as_object_mut().unwrap().remove("map");
    let e = repair(&dump).unwrap_err();
    assert!(e.starts_with("map"), "{e}");

    let mut dump = upstream_dump();
    dump["gameMode"]["$"] = "puzzleEditMode".into();
    let e = repair(&dump).unwrap_err();
    assert!(e.contains("isn't supported"), "{e}");

    let e = World::from_dump_repairing(&Value::Null, 60.0).unwrap_err();
    assert!(e.to_string().contains("expected an object"), "{e}");
}
