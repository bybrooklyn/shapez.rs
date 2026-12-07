//! A savegame file's contents (`Savegame.currentData`) and the savegame
//! list (`SavegameManager.currentData`), read and written as upstream does:
//! `gzip(msgpack(data))`, with upstream's version checks.

use std::fmt;

use shapez_sim::save::{Object, SAVEGAME_VERSION, Value, msgpack};

use crate::gzip::{self, GzipError};

/// `SavegameManager.getCurrentVersion()`: the savegame list's version.
pub const SAVEGAMES_LIST_VERSION: u32 = 1002;

/// The most savegames upstream keeps (`sortSavegames` deletes the oldest
/// beyond this).
pub const MAX_SAVEGAMES: usize = 30;

#[derive(Debug, Clone, PartialEq)]
pub enum FileError {
    Gzip(GzipError),
    Msgpack(msgpack::DecodeError),
    /// `internalVerifyBasicStructure` / `verify` failed.
    Invalid(String),
    /// Written by a newer game ("stored-data-is-newer").
    Newer(u64),
    /// An older savegame version (upstream: "Savegame upgrade is not
    /// supported").
    Older(u64),
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileError::Gzip(e) => write!(f, "{e}"),
            FileError::Msgpack(e) => write!(f, "{e}"),
            FileError::Invalid(why) => write!(f, "{why}"),
            FileError::Newer(v) => write!(f, "made by a newer version of the game (format {v})"),
            FileError::Older(v) => write!(
                f,
                "made by an older version of the game (format {v}); open and save it in \
                 shapez CE first"
            ),
        }
    }
}

impl std::error::Error for FileError {}

impl From<GzipError> for FileError {
    fn from(e: GzipError) -> FileError {
        FileError::Gzip(e)
    }
}

impl From<msgpack::DecodeError> for FileError {
    fn from(e: msgpack::DecodeError) -> FileError {
        FileError::Msgpack(e)
    }
}

/// `gzip(msgpack(value))`: what upstream's storage writes.
pub fn pack(value: &Value) -> Vec<u8> {
    gzip::compress(&msgpack::encode(value))
}

/// Upstream's storage read: gunzip, then msgpack.
pub fn unpack(file: &[u8]) -> Result<Value, FileError> {
    Ok(msgpack::decode(&gzip::decompress(file)?)?)
}

/// `ReadWriteProxy.internalVerifyBasicStructure` and the version check.
fn check_version(data: &Value, current: u32) -> Result<&Object, FileError> {
    let object = match data {
        Value::Object(o) => o,
        _ => return Err(FileError::Invalid("not a savegame (not an object)".into())),
    };
    let version = match object.get("version") {
        Some(Value::Number(n)) if n.fract() == 0.0 && *n >= 0.0 => *n as u64,
        other => {
            return Err(FileError::Invalid(format!(
                "invalid version {}",
                other.map_or("(missing)".into(), |v| format!("{v:?}"))
            )));
        }
    };
    if version > u64::from(current) {
        return Err(FileError::Newer(version));
    }
    if version < u64::from(current) {
        return Err(FileError::Older(version));
    }
    Ok(object)
}

/// A savegame file (`SavegameData`).
#[derive(Debug, Clone, PartialEq)]
pub struct SavegameData {
    /// The game (`null` in a savegame that was created but never saved).
    pub dump: Option<Value>,
    /// When it was saved, in milliseconds since 1970 (`Date.now()`).
    pub last_update: f64,
    /// `mods`: the mods the game was saved with (`[]` without mods).
    pub mods: Vec<Value>,
}

impl SavegameData {
    /// The file's bytes. Keys come in the order `Savegame.updateData`
    /// writes them, as in every file upstream saves after playing.
    pub fn to_bytes(&self) -> Vec<u8> {
        let value: Value = Object::new()
            .with("dump", self.dump.clone().unwrap_or(Value::Null))
            .with("lastUpdate", self.last_update.into())
            .with("version", u64::from(SAVEGAME_VERSION).into())
            .with("mods", Value::Array(self.mods.clone()))
            .into();
        pack(&value)
    }

    /// Reads a savegame file, as `Savegame.readAsync` does.
    pub fn from_bytes(file: &[u8]) -> Result<SavegameData, FileError> {
        let value = unpack(file)?;
        let object = check_version(&value, SAVEGAME_VERSION)?;
        // `verify`: a falsy dump is accepted as "no game yet".
        let dump = match object.get("dump") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => None,
            Some(Value::Number(n)) if *n == 0.0 || n.is_nan() => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(dump @ Value::Object(_)) => Some(dump.clone()),
            Some(other) => {
                return Err(FileError::Invalid(format!(
                    "the game data is a {}, not an object",
                    other.kind()
                )));
            }
        };
        let last_update = match object.get("lastUpdate") {
            Some(Value::Number(n)) => *n,
            _ => 0.0,
        };
        let mods = match object.get("mods") {
            Some(Value::Array(mods)) => mods.clone(),
            _ => Vec::new(),
        };
        Ok(SavegameData {
            dump,
            last_update,
            mods,
        })
    }
}

/// One entry of the savegame list (`SavegameMetadata`).
#[derive(Debug, Clone, PartialEq)]
pub struct SavegameMetadata {
    /// The file is `savegame-{internal_id}.bin`.
    pub internal_id: String,
    /// Milliseconds since 1970.
    pub last_update: f64,
    pub version: u64,
    /// The hub level (0 for a game without buildings).
    pub level: u64,
    /// The name the player gave it, if any.
    pub name: Option<String>,
}

/// The savegame list (`savegames.bin`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavegameList {
    pub savegames: Vec<SavegameMetadata>,
}

impl SavegameList {
    /// The file's bytes. Each entry's keys come in upstream's order
    /// (created with `lastUpdate, version, internalId`, then `level`, then
    /// `name` once named).
    pub fn to_bytes(&self) -> Vec<u8> {
        pack(&self.to_value())
    }

    /// The list object upstream writes.
    pub fn to_value(&self) -> Value {
        let games = self
            .savegames
            .iter()
            .map(|g| {
                Object::new()
                    .with("lastUpdate", g.last_update.into())
                    .with("version", g.version.into())
                    .with("internalId", g.internal_id.as_str().into())
                    .with("level", g.level.into())
                    .with("name", g.name.as_deref().map_or(Value::Null, Value::from))
                    .into()
            })
            .collect();
        Object::new()
            .with("version", u64::from(SAVEGAMES_LIST_VERSION).into())
            .with("savegames", Value::Array(games))
            .into()
    }

    /// Reads `savegames.bin`, migrating versions 1000 and 1001 as
    /// upstream does.
    pub fn from_bytes(file: &[u8]) -> Result<SavegameList, FileError> {
        SavegameList::from_value(&unpack(file)?)
    }

    /// Reads the list object, migrating older versions.
    pub fn from_value(value: &Value) -> Result<SavegameList, FileError> {
        // Older lists migrate (1000: no level; 1001: no name).
        let object = match check_version(value, SAVEGAMES_LIST_VERSION) {
            Ok(o) => o,
            Err(FileError::Older(_)) => match value {
                Value::Object(o) => o,
                _ => unreachable!("check_version checked"),
            },
            Err(e) => return Err(e),
        };
        let games = match object.get("savegames") {
            Some(Value::Array(games)) => games,
            _ => return Err(FileError::Invalid("savegames is not a list".into())),
        };
        let mut savegames = Vec::with_capacity(games.len());
        for (i, game) in games.iter().enumerate() {
            let bad = |what: &str| FileError::Invalid(format!("savegames[{i}]: {what}"));
            let Value::Object(g) = game else {
                return Err(bad("not an object"));
            };
            let internal_id = match g.get("internalId") {
                Some(Value::String(s)) => s.clone(),
                _ => return Err(bad("no internalId")),
            };
            let number = |key: &str| match g.get(key) {
                Some(Value::Number(n)) if n.is_finite() => Some(*n),
                _ => None,
            };
            savegames.push(SavegameMetadata {
                internal_id,
                last_update: number("lastUpdate").unwrap_or(0.0),
                version: number("version").map_or(0, |n| n.max(0.0) as u64),
                level: number("level").map_or(0, |n| n.max(0.0) as u64),
                name: match g.get("name") {
                    Some(Value::String(s)) => Some(s.clone()),
                    _ => None,
                },
            });
        }
        Ok(SavegameList { savegames })
    }

    /// `sortSavegames`: newest first. Returns the entries past
    /// [`MAX_SAVEGAMES`], which upstream deletes.
    pub fn sort_and_trim(&mut self) -> Vec<SavegameMetadata> {
        // `Array.prototype.sort` is stable, as is `sort_by`.
        self.savegames
            .sort_by(|a, b| b.last_update.total_cmp(&a.last_update));
        if self.savegames.len() > MAX_SAVEGAMES {
            self.savegames.split_off(MAX_SAVEGAMES)
        } else {
            Vec::new()
        }
    }
}
