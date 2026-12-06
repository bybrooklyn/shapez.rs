//! The savegame loader refuses broken dumps with an error that says where,
//! instead of loading a game that would crash or misbehave later. Each case
//! takes a dump upstream wrote (from `save_oracle.json`), breaks one thing,
//! and checks the error.

use serde_json::Value as Json;
use shapez_sim::World;
use shapez_sim::save::{Object, SaveExtras, Value, msgpack};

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

fn load(dump: &Json) -> Result<World, String> {
    World::from_dump(&to_value(dump), 60.0)
        .map(|(w, _)| w)
        .map_err(|e| e.to_string())
}

fn refused(change: impl FnOnce(&mut Json), expect: &str) {
    let mut dump = upstream_dump();
    change(&mut dump);
    match load(&dump) {
        Ok(_) => panic!("loaded a dump that should be refused ({expect})"),
        Err(e) => assert!(e.contains(expect), "error {e:?} doesn't mention {expect:?}"),
    }
}

/// Index of the first entity whose building code is `code`.
fn entity_with_code(dump: &Json, code: u64) -> usize {
    dump["entities"]
        .as_array()
        .unwrap()
        .iter()
        .position(|e| e["components"]["StaticMapEntity"]["code"] == code)
        .unwrap()
}

#[test]
fn upstream_dump_loads() {
    let dump = upstream_dump();
    let world = load(&dump).unwrap();
    assert_eq!(
        world.entities.iter().count(),
        dump["entities"].as_array().unwrap().len()
    );
    assert!(dump["beltPaths"].as_array().unwrap().len() > 1);
}

#[test]
fn a_new_game_saves_and_loads() {
    let world = World::new_game(1234, 60.0, Default::default());
    let dump = world.to_dump(&SaveExtras::default());
    let bytes = msgpack::encode(&dump);
    let (loaded, extras) = World::from_dump(&msgpack::decode(&bytes).unwrap(), 60.0).unwrap();
    assert_eq!(extras, SaveExtras::default());
    assert_eq!(loaded.to_dump(&extras), dump);
}

#[test]
fn refuses_broken_entities() {
    refused(
        |d| {
            let first = d["entities"][0]["uid"].clone();
            d["entities"][1]["uid"] = first;
        },
        "duplicate entity uid",
    );
    refused(
        |d| d["entityMgr"]["nextUid"] = d["entities"][0]["uid"].clone(),
        "not below entityMgr.nextUid",
    );
    refused(
        |d| d["entities"][0]["uid"] = 10001.5.into(),
        "entities[0].uid",
    );
    refused(
        |d| {
            let e = entity_with_code(d, 21);
            d["entities"][e]["components"]["StaticMapEntity"]["code"] = 1000.into();
        },
        "building code 1000",
    );
    refused(
        |d| d["entities"][0]["components"]["StaticMapEntity"]["code"] = "my_mod:thing".into(),
        "comes from a mod",
    );
    refused(
        |d| d["entities"][0]["components"]["StaticMapEntity"]["rotation"] = 45.into(),
        "not a multiple of 90",
    );
    refused(
        |d| {
            d["entities"][0]["components"]["StaticMapEntity"]["origin"]["x"] = 0.5.into();
        },
        "not a whole number",
    );
    refused(
        |d| {
            let origin = d["entities"][1]["components"]["StaticMapEntity"]["origin"].clone();
            d["entities"][2]["components"]["StaticMapEntity"]["origin"] = origin;
        },
        "overlaps entity",
    );
    refused(
        |d| {
            d["entities"][0]["components"]["Teleporter"] = serde_json::json!({});
        },
        "unknown component",
    );
    refused(
        |d| {
            let e = entity_with_code(d, 1);
            d["entities"][e]["components"]["Storage"] =
                serde_json::json!({"storedCount": 1, "storedItem": null});
        },
        "has no such component",
    );
    refused(
        |d| {
            let e = entity_with_code(d, 21);
            d["entities"][e]["components"]["Storage"]["storedItem"] =
                serde_json::json!({"$": "shape", "data": "XxXxXxXx"});
        },
        "storedItem",
    );
    refused(
        |d| {
            let e = entity_with_code(d, 21);
            d["entities"][e]["components"]["Storage"]["storedCount"] = (-1).into();
        },
        "storedCount",
    );
}

#[test]
fn refuses_broken_belt_paths() {
    refused(
        |d| {
            let path = d["beltPaths"][0]["entityPath"].clone();
            d["beltPaths"][1]["entityPath"] = path;
        },
        "in two paths",
    );
    refused(
        |d| {
            d["beltPaths"].as_array_mut().unwrap().remove(0);
        },
        "is in no path",
    );
    refused(
        |d| {
            let e = entity_with_code(d, 21);
            let uid = d["entities"][e]["uid"].clone();
            d["beltPaths"][0]["entityPath"]
                .as_array_mut()
                .unwrap()
                .push(uid);
        },
        "is not a belt",
    );
    refused(
        |d| {
            let p = d["beltPaths"]
                .as_array()
                .unwrap()
                .iter()
                .position(|p| p["entityPath"].as_array().unwrap().len() > 1)
                .unwrap();
            d["beltPaths"][p]["entityPath"]
                .as_array_mut()
                .unwrap()
                .reverse();
        },
        "doesn't continue",
    );
    refused(
        |d| d["beltPaths"][0]["spacingToFirstItem"] = 500.into(),
        "tiles on a path",
    );
}

#[test]
fn refuses_broken_progress_and_modes() {
    refused(|d| d["hubGoals"]["level"] = 0.into(), "level 0");
    refused(
        |d| d["hubGoals"]["upgradeLevels"]["belt"] = 5000.into(),
        "past the last tier",
    );
    refused(
        |d| d["gameMode"]["$"] = "puzzleEditMode".into(),
        "isn't supported",
    );
    refused(|d| d["gameMode"]["data"] = Json::Null, "gameMode.data");
    refused(
        |d| {
            d.as_object_mut().unwrap().remove("hubGoals");
        },
        "hubGoals: missing",
    );
    refused(
        |d| d["waypoints"]["waypoints"][0]["layer"] = "attic".into(),
        "unknown layer",
    );
}

#[test]
fn keeps_what_it_does_not_use() {
    let mut dump = upstream_dump();
    dump["hubGoals"]["upgradeLevels"]["my_mod_speed"] = 3.into();
    dump["hubGoals"]["gainedRewards"]
        .as_array_mut()
        .unwrap()
        .push("reward_from_a_mod".into());
    dump["pinnedShapes"]["shapes"] = serde_json::json!(["CuCuCuCu"]);
    dump["modExtraData"] = serde_json::json!({"my_mod": {"x": 1}});
    let (world, extras) = World::from_dump(&to_value(&dump), 60.0).unwrap();
    assert_eq!(
        extras.unknown_upgrade_levels,
        vec![("my_mod_speed".into(), 3)]
    );
    assert_eq!(extras.pinned_shapes, vec!["CuCuCuCu".to_string()]);
    let resaved = world.to_dump(&extras);
    let goals = resaved.as_object().unwrap().get("hubGoals").unwrap();
    let levels = goals.as_object().unwrap().get("upgradeLevels").unwrap();
    assert_eq!(
        levels.as_object().unwrap().get("my_mod_speed"),
        Some(&Value::Number(3.0))
    );
    // Rewards that don't exist are dropped, as upstream does.
    assert!(!format!("{goals:?}").contains("reward_from_a_mod"));
    assert_eq!(
        resaved.as_object().unwrap().get("modExtraData"),
        Some(&Value::Object(
            Object::new().with("my_mod", Object::new().with("x", 1u64.into()).into())
        ))
    );
}
