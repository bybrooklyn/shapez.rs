//! shapez.rs's own savegame file: `savegame-{id}.shapez`, plain JSON laid
//! out one thing per line, so a save can be read, diffed and repaired by
//! hand or by [`recover`].
//!
//! ```text
//! {"format": "shapez.rs savegame", "version": 1010, "lastUpdate": 1733500000000, "mods": [],
//! "dump": {
//! "camera": {"center":{"x":0,"y":0},"zoomLevel":1.2},
//! ...
//! "entities": [
//! {"uid":10000,"components":{...}},
//! {"uid":10001,"components":{...}}
//! ],
//! ...
//! }
//! }
//! ```
//!
//! The first line holds everything but the game; then each of the dump's
//! keys has a line, and each element of a dump list (each building, each
//! belt path) has a line of its own. Numbers are written as JavaScript
//! writes them, which reads back to the same `f64`, so a save round-trips
//! exactly.

use shapez_sim::World;
use shapez_sim::save::json;
use shapez_sim::save::{Object, SAVEGAME_VERSION, SaveExtras, Value};

use crate::file::{FileError, SavegameData, SavegameList};

/// The file extension.
pub const EXTENSION: &str = "shapez";

/// The `format` field that marks the file as a shapez.rs savegame.
pub const FORMAT: &str = "shapez.rs savegame";

fn key(out: &mut Vec<u8>, k: &str) {
    json::stringify_onto(out, &Value::String(k.to_owned()));
    out.extend_from_slice(b": ");
}

/// The file's text.
pub fn to_text(data: &SavegameData) -> String {
    write_text(data.last_update, &data.mods, data.dump.as_ref(), None)
}

/// [`to_text`] of the game `world` saved at `last_update`, without building
/// its dump as one tree first: the buildings and belt paths are written a
/// line at a time (on the desktop by several threads), which takes a
/// fraction of the time and memory. The text is the same.
pub fn world_to_text(world: &World, extras: &SaveExtras, last_update: f64) -> String {
    let dump = world.to_dump_without_lists(extras);
    write_text(last_update, &[], Some(&dump), Some(world))
}

/// A long list of the dump: `[]`, or `[` and a line for each element.
fn write_list(out: &mut Vec<u8>, lines: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend_from_slice(b"[\n");
    lines(out);
    if out.len() == start + 2 {
        out.truncate(start);
        out.extend_from_slice(b"[]");
    } else {
        // The last line ends without the comma.
        out.truncate(out.len() - 2);
        out.extend_from_slice(b"\n]");
    }
}

/// The file's text; with `world`, the dump's `entities` and `beltPaths`
/// come from it a line at a time (and are empty in `dump`).
fn write_text(
    last_update: f64,
    mods: &[Value],
    dump: Option<&Value>,
    world: Option<&World>,
) -> String {
    let mut out = Vec::new();
    out.push(b'{');
    key(&mut out, "format");
    json::stringify_onto(&mut out, &FORMAT.into());
    out.extend_from_slice(b", ");
    key(&mut out, "version");
    out.extend_from_slice(json::number_to_string(f64::from(SAVEGAME_VERSION)).as_bytes());
    out.extend_from_slice(b", ");
    key(&mut out, "lastUpdate");
    out.extend_from_slice(json::number_to_string(last_update).as_bytes());
    out.extend_from_slice(b", ");
    key(&mut out, "mods");
    json::stringify_onto(&mut out, &Value::Array(mods.to_vec()));
    out.extend_from_slice(b",\n");
    key(&mut out, "dump");
    match dump {
        Some(Value::Object(dump)) => {
            out.extend_from_slice(b"{\n");
            let n = dump.len();
            for (i, (k, v)) in dump.iter().enumerate() {
                key(&mut out, k);
                match (k, world) {
                    ("entities", Some(world)) => {
                        write_list(&mut out, |out| world.write_entity_lines(out));
                    }
                    ("beltPaths", Some(world)) => {
                        write_list(&mut out, |out| world.write_belt_path_lines(out));
                    }
                    _ => match v {
                        Value::Array(items) if !items.is_empty() => {
                            out.extend_from_slice(b"[\n");
                            for (j, item) in items.iter().enumerate() {
                                json::stringify_onto(&mut out, item);
                                out.extend_from_slice(if j + 1 < items.len() {
                                    b",\n"
                                } else {
                                    b"\n"
                                });
                            }
                            out.push(b']');
                        }
                        v => json::stringify_onto(&mut out, v),
                    },
                }
                out.extend_from_slice(if i + 1 < n { b",\n" } else { b"\n" });
            }
            out.push(b'}');
        }
        Some(other) => json::stringify_onto(&mut out, other),
        None => out.extend_from_slice(b"null"),
    }
    out.extend_from_slice(b"\n}\n");
    String::from_utf8(out).expect("JSON text from strings is UTF-8")
}

/// Whether `file` looks like a shapez.rs text savegame (rather than
/// upstream's gzip).
pub fn is_text(file: &[u8]) -> bool {
    file.iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|&b| b == b'{')
}

/// Reads the file, strictly: the whole text must parse.
pub fn from_text(text: &str) -> Result<SavegameData, FileError> {
    let value =
        json::parse(text).map_err(|e| FileError::Invalid(format!("not valid JSON: {e}")))?;
    from_value(value)
}

/// Takes the game data out of `value` rather than copying it: on a big
/// factory a copy of the parsed file took longer than reading it.
fn from_value(mut value: Value) -> Result<SavegameData, FileError> {
    let Value::Object(o) = &mut value else {
        return Err(FileError::Invalid("not a savegame (not an object)".into()));
    };
    match o.get("format") {
        Some(Value::String(f)) if f == FORMAT => {}
        _ => return Err(FileError::Invalid("not a shapez.rs savegame".into())),
    }
    let version = match o.get("version") {
        Some(Value::Number(n)) if n.fract() == 0.0 && *n >= 0.0 => *n as u64,
        _ => return Err(FileError::Invalid("no version".into())),
    };
    if version > u64::from(SAVEGAME_VERSION) {
        return Err(FileError::Newer(version));
    }
    if version < u64::from(SAVEGAME_VERSION) {
        return Err(FileError::Older(version));
    }
    let dump = match o.get_mut("dump") {
        Some(d @ Value::Object(_)) => Some(std::mem::replace(d, Value::Null)),
        Some(Value::Null) | None => None,
        Some(other) => {
            return Err(FileError::Invalid(format!(
                "the game data is a {}, not an object",
                other.kind()
            )));
        }
    };
    Ok(SavegameData {
        dump,
        last_update: match o.get("lastUpdate") {
            Some(Value::Number(n)) => *n,
            _ => 0.0,
        },
        mods: match o.get("mods") {
            Some(Value::Array(m)) => m.clone(),
            _ => Vec::new(),
        },
    })
}

/// A dump list's name in the player's words.
fn noun(list: &str, n: usize) -> String {
    let (one, many) = match list {
        "entities" => ("building", "buildings"),
        "beltPaths" => ("belt path", "belt paths"),
        other => return format!("{other} entries"),
    };
    (if n == 1 { one } else { many }).to_owned()
}

pub(crate) fn unreadable(n: usize, list: &str) -> String {
    format!("{n} {} could not be read", noun(list, n))
}

/// What [`recover`] got back from a damaged file, and what it left out.
#[derive(Debug, Clone, PartialEq)]
pub struct Recovered {
    pub data: SavegameData,
    /// One line per thing left out, for the player.
    pub dropped: Vec<String>,
}

/// Reads as much of a damaged file as it can, line by line: each line is
/// one value (the header, one of the dump's keys, or one element of a dump
/// list), so a line that no longer parses (a cut-off save, a bad edit, bits
/// gone wrong on disk) costs only that line. Returns `None` when not even
/// the header line can be read.
pub fn recover(text: &str) -> Option<Recovered> {
    let mut dropped = Vec::new();
    let mut lines = text.lines().enumerate().peekable();
    // The header: `{"format": ..., "mods": [],` -> parse as an object.
    let (_, header) = lines.next()?;
    let header = header.trim().trim_end_matches(',');
    let mut top = match json::parse(&format!("{header}}}")) {
        Ok(Value::Object(o)) => o,
        _ => return None,
    };
    let mut dump = Object::new();
    let mut list: Option<(String, Vec<Value>, usize)> = None;
    for (n, line) in lines {
        let line = line.trim();
        let line_no = n + 1;
        if let Some((name, items, bad)) = &mut list {
            if line.starts_with(']') {
                let (name, items, bad) = list.take().expect("in a list");
                if bad > 0 {
                    dropped.push(unreadable(bad, &name));
                }
                dump.insert(name, Value::Array(items));
                continue;
            }
            let _ = name;
            match json::parse(line.trim_end_matches(',')) {
                Ok(v) => items.push(v),
                Err(_) => *bad += 1,
            }
            continue;
        }
        if line.is_empty() || line == "}" || line == "\"dump\": {" {
            continue;
        }
        // `"key": value,` or `"key": [` (a list follows, one per line).
        let Ok(Value::Object(o)) = json::parse(&format!("{{{}}}", line.trim_end_matches(',')))
        else {
            if let Some(name) = line
                .strip_suffix('[')
                .map(|k| k.trim().trim_end_matches(':').trim().trim_matches('"'))
            {
                list = Some((name.to_owned(), Vec::new(), 0));
            } else {
                dropped.push(format!("line {line_no} of the file could not be read"));
            }
            continue;
        };
        for (k, v) in o.iter() {
            // A savegame with no game in it: `"dump": null`.
            if k == "dump" && v.is_null() {
                continue;
            }
            dump.insert(k.to_owned(), v.clone());
        }
    }
    if let Some((name, items, bad)) = list {
        // The file ends inside a list: keep what was read.
        if bad > 0 {
            dropped.push(unreadable(bad, &name));
        }
        dropped.push(format!(
            "the file stops partway through the {}",
            noun(&name, 2)
        ));
        dump.insert(name, Value::Array(items));
    }
    top.insert("dump".to_owned(), Value::Object(dump));
    let data = from_value(Value::Object(top)).ok()?;
    Some(Recovered { data, dropped })
}

/// The savegame list's text (`savegames.json`): upstream's list object, a
/// line per savegame.
pub fn list_to_text(list: &SavegameList) -> String {
    let Value::Object(o) = list.to_value() else {
        unreachable!("a list is an object")
    };
    let mut out = String::from("{");
    out.push_str(&json::stringify(&Value::String("version".into())));
    out.push_str(": ");
    out.push_str(&json::stringify(o.get("version").expect("a version")));
    out.push_str(",\n");
    out.push_str(&json::stringify(&Value::String("savegames".into())));
    out.push_str(": ");
    match o.get("savegames") {
        Some(Value::Array(games)) if !games.is_empty() => {
            out.push_str("[\n");
            for (i, game) in games.iter().enumerate() {
                out.push_str(&json::stringify(game));
                out.push_str(if i + 1 < games.len() { ",\n" } else { "\n" });
            }
            out.push(']');
        }
        _ => out.push_str("[]"),
    }
    out.push_str("\n}\n");
    out
}

/// Reads `savegames.json`.
pub fn list_from_text(text: &str) -> Result<SavegameList, FileError> {
    let value =
        json::parse(text).map_err(|e| FileError::Invalid(format!("not valid JSON: {e}")))?;
    SavegameList::from_value(&value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SavegameData {
        let entity = |uid: u64| -> Value {
            Object::new()
                .with("uid", uid.into())
                .with("components", Object::new().with("x", 0.1.into()).into())
                .into()
        };
        SavegameData {
            dump: Some(
                Object::new()
                    .with(
                        "camera",
                        Object::new().with("zoomLevel", 1.25.into()).into(),
                    )
                    .with(
                        "entities",
                        Value::Array(vec![entity(10000), entity(10001), entity(10002)]),
                    )
                    .with("beltPaths", Value::Array(Vec::new()))
                    .with("hubGoals", Object::new().with("level", 3u64.into()).into())
                    .into(),
            ),
            last_update: 1733500000123.0,
            mods: Vec::new(),
        }
    }

    #[test]
    fn a_save_round_trips_and_has_a_line_per_building() {
        let data = sample();
        let text = to_text(&data);
        assert_eq!(from_text(&text).unwrap(), data);
        assert!(text.lines().any(|l| l.starts_with("{\"uid\":10001")));
        assert!(text.lines().count() >= 3 + 4);
        assert!(is_text(text.as_bytes()));
    }

    #[test]
    fn a_damaged_line_costs_only_that_building() {
        let text = to_text(&sample());
        let damaged = text.replace("{\"uid\":10001", "{\"uid\":1#0001");
        assert!(from_text(&damaged).is_err());
        let r = recover(&damaged).unwrap();
        let dump = r.data.dump.unwrap();
        let entities = dump.as_object().unwrap().get("entities").unwrap();
        assert_eq!(entities.as_array().unwrap().len(), 2);
        assert_eq!(r.dropped, vec!["1 building could not be read".to_string()]);
        // The rest is all there.
        assert!(dump.as_object().unwrap().get("hubGoals").is_some());
    }

    #[test]
    fn the_list_round_trips() {
        use crate::file::SavegameMetadata;
        let list = SavegameList {
            savegames: vec![
                SavegameMetadata {
                    internal_id: "a".into(),
                    last_update: 2.0,
                    version: 1010,
                    level: 4,
                    name: Some("base \"one\"".into()),
                },
                SavegameMetadata {
                    internal_id: "b".into(),
                    last_update: 1.0,
                    version: 1010,
                    level: 0,
                    name: None,
                },
            ],
        };
        let text = list_to_text(&list);
        assert_eq!(text.lines().count(), 6);
        assert_eq!(list_from_text(&text).unwrap(), list);
        assert_eq!(
            list_from_text(&list_to_text(&SavegameList::default())).unwrap(),
            SavegameList::default()
        );
    }

    #[test]
    fn a_cut_off_save_keeps_what_was_written() {
        let text = to_text(&sample());
        let cut = &text[..text.find("{\"uid\":10002").unwrap() + 5];
        let r = recover(cut).unwrap();
        let dump = r.data.dump.unwrap();
        let entities = dump.as_object().unwrap().get("entities").unwrap();
        assert_eq!(entities.as_array().unwrap().len(), 2);
        assert!(
            r.dropped
                .iter()
                .any(|d| d.contains("stops partway through the buildings"))
        );
    }

    /// The text written a line at a time from the game, on several threads
    /// for a big one, is the text of its dump.
    #[test]
    fn a_game_written_line_by_line_is_its_dumps_text() {
        use shapez_sim::bench;
        use shapez_sim::save::Waypoint;
        let mut extras = SaveExtras::default();
        extras.pinned_shapes.push("CuCuCuCu".into());
        extras.waypoints.push(Waypoint {
            label: Some("a \"quoted\" label".into()),
            ..extras.waypoints[0].clone()
        });
        // A new game (no belts), a small factory and one big enough to be
        // split between threads.
        for side in [0, 5, 30] {
            let mut world = World::with_defaults(7);
            for op in &bench::build(side) {
                bench::apply(&mut world, op);
            }
            for _ in 0..20 {
                world.tick();
            }
            let data = SavegameData {
                dump: Some(world.to_dump(&extras)),
                last_update: 1_733_500_000_123.0,
                mods: Vec::new(),
            };
            let streamed = world_to_text(&world, &extras, data.last_update);
            assert!(streamed == to_text(&data), "side {side}");
            assert_eq!(from_text(&streamed).unwrap().dump, data.dump);
        }
    }
}
