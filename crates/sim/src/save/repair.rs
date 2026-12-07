//! Loading a damaged game: [`World::from_dump_repairing`].
//!
//! [`World::from_dump`] refuses a dump with anything wrong in it and says
//! where (`entities[3].components.Storage.storedCount: expected a finite
//! number, got string`). Repairing takes that path, fixes the smallest
//! thing that covers it (drops that one building, resets that one upgrade
//! level, rebuilds the belt paths, puts the camera back), notes the fix in
//! words for the player, and tries again, until the game loads or the fault
//! is one that can't be fixed without guessing (no map seed, another game
//! mode).

use super::dump::{LoadError, SaveExtras};
use super::value::{Object, Value};
use crate::World;

/// Gives up after this many fixes (each fix reloads the dump).
const MAX_FIXES: usize = 2000;

/// One step of a dump path: `entities`, `[3]`.
#[derive(Debug, PartialEq)]
enum Step<'a> {
    Key(&'a str),
    Index(usize),
}

/// `entities[3].components.X` -> `[Key(entities), Index(3), Key(components),
/// Key(X)]`.
fn steps(path: &str) -> Vec<Step<'_>> {
    let mut out = Vec::new();
    for part in path.split('.') {
        let (key, mut rest) = match part.find('[') {
            Some(at) => part.split_at(at),
            None => (part, ""),
        };
        if !key.is_empty() {
            out.push(Step::Key(key));
        }
        while let Some(body) = rest.strip_prefix('[') {
            let Some(end) = body.find(']') else { break };
            match body[..end].parse() {
                Ok(i) => out.push(Step::Index(i)),
                Err(_) => out.push(Step::Key(&body[..end])),
            }
            rest = &body[end + 1..];
        }
    }
    out
}

fn key<'a>(steps: &'a [Step<'_>], i: usize) -> Option<&'a str> {
    match steps.get(i) {
        Some(Step::Key(k)) => Some(k),
        _ => None,
    }
}

fn index(steps: &[Step<'_>], i: usize) -> Option<usize> {
    match steps.get(i) {
        Some(Step::Index(n)) => Some(*n),
        _ => None,
    }
}

fn vector(x: f64, y: f64) -> Value {
    Object::new().with("x", x.into()).with("y", y.into()).into()
}

/// Where a saved building stands, as ` at (x, y)`, if that much is readable.
fn place(entity: &Value) -> String {
    let origin = entity
        .as_object()
        .and_then(|e| e.get("components"))
        .and_then(Value::as_object)
        .and_then(|c| c.get("StaticMapEntity"))
        .and_then(Value::as_object)
        .and_then(|s| s.get("origin"))
        .and_then(Value::as_object);
    let coordinate = |k| origin.and_then(|o| o.get(k)).and_then(Value::as_number);
    match (coordinate("x"), coordinate("y")) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() => format!(" at ({x}, {y})"),
        _ => String::new(),
    }
}

fn uid_of(entity: &Value) -> Option<f64> {
    entity.as_object()?.get("uid")?.as_number()
}

/// Fixes the dump at `error`'s path; the fix in words, or `None` when the
/// fault can't be repaired.
fn fix(dump: &mut Value, error: &LoadError) -> Option<String> {
    let top = dump.as_object_mut()?;
    let steps = steps(&error.path);
    let defaults = SaveExtras::default();
    match key(&steps, 0)? {
        "entities" => {
            let Some(i) = index(&steps, 1) else {
                top.insert("entities", Value::Array(Vec::new()));
                return Some("the buildings could not be read, so the map was cleared".into());
            };
            if error.message.contains("is not below entityMgr.nextUid") {
                // The counter fell behind; the building is fine.
                let list = top.get("entities")?.as_array()?;
                let next = list.iter().filter_map(uid_of).fold(0.0, f64::max) + 1.0;
                top.insert(
                    "entityMgr",
                    Object::new().with("nextUid", next.into()).into(),
                );
                return Some("the building counter was behind and was moved on".into());
            }
            let list = top.get_mut("entities")?.as_array_mut()?;
            if i >= list.len() {
                return None;
            }
            let entity = list.remove(i);
            let at = place(&entity);
            Some(if error.message.starts_with("duplicate entity uid") {
                format!("a second copy of a building{at} was removed")
            } else if error.message.starts_with("overlaps entity") {
                format!("a building{at} sat on top of another and was removed")
            } else {
                format!("a building{at} could not be read and was removed")
            })
        }
        "beltPaths" if index(&steps, 1).is_some() => {
            // One damaged path: drop it; its belts join the paths again as
            // placed belts do, and only its items are lost.
            let i = index(&steps, 1)?;
            let paths = top.get_mut("beltPaths")?.as_array_mut()?;
            if i >= paths.len() {
                return None;
            }
            let path = paths.remove(i);
            let lost = path
                .as_object()
                .and_then(|p| p.get("items"))
                .and_then(Value::as_array)
                .map_or(0, <[_]>::len);
            Some(match lost {
                0 => "a belt line was reconnected".into(),
                1 => "a belt line was reconnected; 1 item on it was lost".into(),
                n => format!("a belt line was reconnected; {n} items on it were lost"),
            })
        }
        "beltPaths" => {
            let lost: usize = top
                .get("beltPaths")
                .and_then(Value::as_array)
                .map(|paths| {
                    paths
                        .iter()
                        .filter_map(|p| p.as_object()?.get("items")?.as_array().map(<[_]>::len))
                        .sum()
                })
                .unwrap_or(0);
            top.insert("beltPaths", Value::Array(Vec::new()));
            Some(match lost {
                0 => "the belts were reconnected".into(),
                1 => "the belts were reconnected; 1 item on them was lost".into(),
                n => format!("the belts were reconnected; {n} items on them were lost"),
            })
        }
        "entityMgr" => {
            let next = top
                .get("entities")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(uid_of).fold(9999.0, f64::max) + 1.0)
                .unwrap_or(10000.0);
            top.insert(
                "entityMgr",
                Object::new().with("nextUid", next.into()).into(),
            );
            Some("the building counter could not be read and was rebuilt".into())
        }
        "time" => {
            let field = key(&steps, 1);
            match top.get_mut("time").and_then(Value::as_object_mut) {
                Some(time) if field.is_some() => time.insert(field?.to_owned(), 0.0.into()),
                _ => {
                    top.insert(
                        "time",
                        Object::new()
                            .with("timeSeconds", 0.0.into())
                            .with("realtimeSeconds", 0.0.into())
                            .into(),
                    );
                }
            }
            Some("the game clock could not be read and was reset".into())
        }
        "camera" => {
            let camera = defaults.camera;
            top.insert(
                "camera",
                Object::new()
                    .with("zoomLevel", camera.zoom_level.into())
                    .with("center", vector(camera.center.x, camera.center.y))
                    .into(),
            );
            Some("the camera was put back at the start".into())
        }
        "gameMode" => {
            if error.message.contains("isn't supported") {
                return None;
            }
            top.insert(
                "gameMode",
                Object::new()
                    .with("$", "regularMode".into())
                    .with("data", Object::new().into())
                    .into(),
            );
            Some("the game mode could not be read and was set to a regular game".into())
        }
        "hubGoals" => fix_hub_goals(top, &steps, error),
        "pinnedShapes" => {
            if let (Some("shapes"), Some(i)) = (key(&steps, 1), index(&steps, 2)) {
                let list = top
                    .get_mut("pinnedShapes")?
                    .as_object_mut()?
                    .get_mut("shapes")?
                    .as_array_mut()?;
                if i < list.len() {
                    list.remove(i);
                    return Some("a pinned shape could not be read and was unpinned".into());
                }
            }
            top.insert(
                "pinnedShapes",
                Object::new()
                    .with("shapes", Value::Array(Vec::new()))
                    .into(),
            );
            Some("the pinned shapes could not be read and were unpinned".into())
        }
        "waypoints" => {
            if let (Some("waypoints"), Some(i)) = (key(&steps, 1), index(&steps, 2)) {
                let list = top
                    .get_mut("waypoints")?
                    .as_object_mut()?
                    .get_mut("waypoints")?
                    .as_array_mut()?;
                if i < list.len() {
                    list.remove(i);
                    return Some("a marker could not be read and was removed".into());
                }
            }
            let hub = &defaults.waypoints[0];
            top.insert(
                "waypoints",
                Object::new()
                    .with(
                        "waypoints",
                        Value::Array(vec![
                            Object::new()
                                .with("label", Value::Null)
                                .with("center", vector(hub.center.x, hub.center.y))
                                .with("zoomLevel", hub.zoom_level.into())
                                .with("layer", hub.layer.name().into())
                                .into(),
                        ]),
                    )
                    .into(),
            );
            Some("the markers could not be read and were removed".into())
        }
        "modExtraData" => {
            top.remove("modExtraData");
            Some("mod data that could not be read was removed".into())
        }
        _ => None,
    }
}

fn fix_hub_goals(top: &mut Object, steps: &[Step<'_>], error: &LoadError) -> Option<String> {
    let fresh = || -> Value {
        Object::new()
            .with("level", 1u64.into())
            .with("storedShapes", Object::new().into())
            .with("upgradeLevels", Object::new().into())
            .with("gainedRewards", Value::Array(Vec::new()))
            .into()
    };
    let Some(goals) = top.get_mut("hubGoals").and_then(Value::as_object_mut) else {
        top.insert("hubGoals", fresh());
        return Some("the hub's progress could not be read and was reset".into());
    };
    match key(steps, 1) {
        Some("level") => {
            goals.insert("level", 1u64.into());
            Some("the level could not be read and was set to 1".into())
        }
        Some("storedShapes") => {
            if let Some(shape) = key(steps, 2)
                && let Some(Value::Object(stored)) = goals.get_mut("storedShapes")
                && stored.remove(shape).is_some()
            {
                return Some(format!(
                    "the hub's count of {shape} could not be read and was removed"
                ));
            }
            goals.insert("storedShapes", Object::new().into());
            Some("the hub's stored shapes could not be read and were cleared".into())
        }
        Some("upgradeLevels") => {
            if let Some(upgrade) = key(steps, 2)
                && let Some(Value::Object(levels)) = goals.get_mut("upgradeLevels")
            {
                // `level 9 is past the last tier (7)`: keep the last tier.
                let last = error
                    .message
                    .split("last tier (")
                    .nth(1)
                    .and_then(|r| r.trim_end_matches(')').parse::<u64>().ok());
                if let Some(last) = last {
                    levels.insert(upgrade.to_owned(), last.into());
                    return Some(format!(
                        "the {upgrade} upgrade was past its last tier and was set to it"
                    ));
                }
                if levels.remove(upgrade).is_some() {
                    return Some(format!(
                        "the {upgrade} upgrade could not be read and was reset"
                    ));
                }
            }
            goals.insert("upgradeLevels", Object::new().into());
            Some("the upgrades could not be read and were reset".into())
        }
        Some("gainedRewards") => {
            if let Some(i) = index(steps, 2)
                && let Some(Value::Array(rewards)) = goals.get_mut("gainedRewards")
                && i < rewards.len()
            {
                rewards.remove(i);
                return Some("an unlock could not be read and was removed".into());
            }
            goals.insert("gainedRewards", Value::Array(Vec::new()));
            Some("the unlocks could not be read and were reset".into())
        }
        _ => {
            top.insert("hubGoals", fresh());
            Some("the hub's progress could not be read and was reset".into())
        }
    }
}

/// How many values the dump holds, to tell a fix that removed something.
fn size(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(size).sum(),
        Value::Object(o) => o.iter().map(|(_, v)| size(v)).sum(),
        _ => 0,
    }
}

impl World {
    /// [`World::from_dump`], fixing what it refuses where that can be done
    /// without guessing: returns the game and what was changed, in words
    /// for the player (empty when the dump was sound). Fails, with the
    /// error that stopped it, when a fault can't be fixed.
    pub fn from_dump_repairing(
        dump: &Value,
        tick_rate: f64,
    ) -> Result<(World, SaveExtras, Vec<String>), LoadError> {
        let first = match World::from_dump(dump, tick_rate) {
            Ok((world, extras)) => return Ok((world, extras, Vec::new())),
            Err(e) => e,
        };
        let mut dump = dump.clone();
        let mut fixes = Vec::new();
        let mut error = first;
        let mut adopt = false;
        let mut last_size = size(&dump);
        loop {
            if fixes.len() >= MAX_FIXES {
                return Err(error);
            }
            if !adopt && error.path == "beltPaths" && error.message.ends_with("is in no path") {
                // Belts left out of the saved paths (a dropped path, a
                // damaged file) join them as placed belts do.
                adopt = true;
            } else {
                let Some(note) = fix(&mut dump, &error) else {
                    return Err(error);
                };
                fixes.push(note);
            }
            let size = size(&dump);
            match World::from_dump_with(&dump, tick_rate, adopt) {
                Ok((world, extras)) => return Ok((world, extras, fixes)),
                // A fix that put something in place and got the same error
                // back would loop forever (one that removed something makes
                // the dump smaller each time, so it ends).
                Err(next) if next == error && size >= last_size => return Err(next),
                Err(next) => error = next,
            }
            last_size = size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_split_into_keys_and_indices() {
        assert_eq!(
            steps("entities[3].components.Storage"),
            vec![
                Step::Key("entities"),
                Step::Index(3),
                Step::Key("components"),
                Step::Key("Storage")
            ]
        );
        assert_eq!(
            steps("beltPaths[2].items[0][1]"),
            vec![
                Step::Key("beltPaths"),
                Step::Index(2),
                Step::Key("items"),
                Step::Index(0),
                Step::Index(1)
            ]
        );
        assert!(steps("").is_empty());
    }
}
