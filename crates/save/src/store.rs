//! A folder of savegames laid out like upstream's (`saves/` in the app's
//! data folder): `savegames.bin` lists them, and each game is
//! `savegame-{id}.bin`. Every write goes to a temporary file first and is
//! renamed into place, so a crash mid-save never leaves a half-written file
//! (upstream writes in place).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use shapez_sim::World;
use shapez_sim::save::{LoadError, SaveExtras, Value};

use crate::file::{FileError, SavegameData, SavegameList, SavegameMetadata};

/// The list's file name (`SavegameManager`).
pub const LIST_FILE: &str = "savegames.bin";

#[derive(Debug)]
pub enum StoreError {
    Io(PathBuf, io::Error),
    File(PathBuf, FileError),
    Load(PathBuf, LoadError),
    NoSuchSavegame(String),
    /// The savegame was created but never saved.
    Empty(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io(path, e) => write!(f, "{}: {e}", path.display()),
            StoreError::File(path, e) => write!(f, "{}: {e}", path.display()),
            StoreError::Load(path, e) => write!(f, "{}: {e}", path.display()),
            StoreError::NoSuchSavegame(id) => write!(f, "no savegame {id}"),
            StoreError::Empty(id) => write!(f, "savegame {id} has no game in it yet"),
        }
    }
}

impl std::error::Error for StoreError {}

type Result<T> = std::result::Result<T, StoreError>;

/// Where an app keeps its data: `$XDG_CONFIG_HOME` (or `~/.config`) on
/// Linux, `~/Library/Application Support` on macOS, `%APPDATA%` on
/// Windows (Electron's `userData` parent).
fn app_data_dir() -> Option<PathBuf> {
    let env = |key| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config")))
    }
}

/// Where a browser saves downloads: the XDG download folder on Linux
/// (`XDG_DOWNLOAD_DIR`, else `user-dirs.dirs`), else `~/Downloads`
/// (`%USERPROFILE%\Downloads` on Windows).
pub fn downloads_dir() -> Option<PathBuf> {
    let env = |key| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let home = if cfg!(windows) {
        env("USERPROFILE")
    } else {
        env("HOME")
    };
    if cfg!(all(unix, not(target_os = "macos"))) {
        if let Some(dir) = env("XDG_DOWNLOAD_DIR") {
            return Some(dir);
        }
        let config = app_data_dir()?.join("user-dirs.dirs");
        if let (Ok(text), Some(home)) = (std::fs::read_to_string(config), &home) {
            for line in text.lines() {
                if let Some(value) = line.trim().strip_prefix("XDG_DOWNLOAD_DIR=") {
                    let value = value.trim_matches('"');
                    let dir = match value.strip_prefix("$HOME") {
                        Some(rest) => home.join(rest.trim_start_matches('/')),
                        None => PathBuf::from(value),
                    };
                    return Some(dir);
                }
            }
        }
    }
    home.map(|h| h.join("Downloads"))
}

/// Where a download called `name` goes in `dir`, as Chromium names it:
/// `base.png`, then `base (1).png`, `base (2).png`, ...
pub fn unique_download_path(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    if !path.exists() {
        return path;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("a free name")
}

/// shapez.rs's own savegame folder.
pub fn default_saves_dir() -> Option<PathBuf> {
    app_data_dir().map(|d| d.join("shapez.rs").join("saves"))
}

/// shapez CE's savegame folder (Electron `userData` of the `shapez-ce`
/// app), to import games from.
pub fn upstream_saves_dir() -> Option<PathBuf> {
    app_data_dir().map(|d| d.join("shapez-ce").join("saves"))
}

/// `FsJobHandler.safeFileName`: anything but `a-z . 0-9 _ -` (any case)
/// becomes `_`.
pub fn safe_file_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// `Date.now()`.
pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

/// `crypto.randomUUID()`: a random version 4 UUID.
pub fn random_uuid() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut bytes = [0u8; 16];
    for (i, chunk) in bytes.chunks_mut(8).enumerate() {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.write_usize(i);
        chunk.copy_from_slice(&h.finish().to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Writes `bytes` to `path` through a temporary file in the same folder.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// `hasGameDump() ? dump.hubGoals.level : 0`.
fn level_of(dump: &Value) -> u64 {
    let Some(d) = dump.as_object() else {
        return 0;
    };
    let has_entities = d
        .get("entities")
        .and_then(Value::as_array)
        .is_some_and(|e| !e.is_empty());
    if !has_entities {
        return 0;
    }
    d.get("hubGoals")
        .and_then(Value::as_object)
        .and_then(|g| g.get("level"))
        .and_then(Value::as_number)
        .map_or(0, |n| n.max(0.0) as u64)
}

/// A savegame folder.
pub struct SaveStore {
    dir: PathBuf,
    list: SavegameList,
}

impl SaveStore {
    /// Opens (and creates) a savegame folder and reads its list; a missing
    /// list is an empty one, as upstream.
    pub fn open(dir: impl Into<PathBuf>) -> Result<SaveStore> {
        let dir = dir.into();
        fs::create_dir_all(&dir).map_err(|e| StoreError::Io(dir.clone(), e))?;
        let path = dir.join(LIST_FILE);
        let list = match fs::read(&path) {
            Ok(bytes) => SavegameList::from_bytes(&bytes).map_err(|e| StoreError::File(path, e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => SavegameList::default(),
            Err(e) => return Err(StoreError::Io(path, e)),
        };
        Ok(SaveStore { dir, list })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The savegames, newest first.
    pub fn savegames(&self) -> &[SavegameMetadata] {
        &self.list.savegames
    }

    /// `savegame-{id}.bin`, made safe as upstream does.
    pub fn path_of(&self, internal_id: &str) -> PathBuf {
        self.dir
            .join(safe_file_name(&format!("savegame-{internal_id}.bin")))
    }

    fn write_list(&mut self) -> Result<()> {
        for old in self.list.sort_and_trim() {
            let path = self.path_of(&old.internal_id);
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(StoreError::Io(path, e)),
            }
        }
        let path = self.dir.join(LIST_FILE);
        write_atomically(&path, &self.list.to_bytes()).map_err(|e| StoreError::Io(path, e))
    }

    fn entry_mut(&mut self, internal_id: &str) -> Result<&mut SavegameMetadata> {
        self.list
            .savegames
            .iter_mut()
            .find(|g| g.internal_id == internal_id)
            .ok_or_else(|| StoreError::NoSuchSavegame(internal_id.to_owned()))
    }

    /// Writes a game to a savegame file and updates the list
    /// (`Savegame.updateData` + `writeSavegameAndMetadata`).
    fn write_game(&mut self, internal_id: &str, data: &SavegameData) -> Result<()> {
        let path = self.path_of(internal_id);
        write_atomically(&path, &data.to_bytes()).map_err(|e| StoreError::Io(path, e))?;
        let level = data.dump.as_ref().map_or(0, level_of);
        let entry = self.entry_mut(internal_id)?;
        entry.last_update = now_ms();
        entry.version = u64::from(shapez_sim::save::SAVEGAME_VERSION);
        entry.level = level;
        self.write_list()
    }

    /// Saves a new game; returns its id.
    pub fn create(&mut self, world: &World, extras: &SaveExtras) -> Result<String> {
        let id = random_uuid();
        self.list.savegames.push(SavegameMetadata {
            internal_id: id.clone(),
            last_update: now_ms(),
            version: u64::from(shapez_sim::save::SAVEGAME_VERSION),
            level: 0,
            name: None,
        });
        self.save(&id, world, extras)?;
        Ok(id)
    }

    /// Saves a game over its savegame.
    pub fn save(&mut self, internal_id: &str, world: &World, extras: &SaveExtras) -> Result<()> {
        self.entry_mut(internal_id)?;
        let data = SavegameData {
            dump: Some(world.to_dump(extras)),
            last_update: now_ms(),
            mods: Vec::new(),
        };
        self.write_game(internal_id, &data)
    }

    /// Reads a savegame file.
    pub fn read(&self, internal_id: &str) -> Result<SavegameData> {
        let path = self.path_of(internal_id);
        let bytes = fs::read(&path).map_err(|e| StoreError::Io(path.clone(), e))?;
        SavegameData::from_bytes(&bytes).map_err(|e| StoreError::File(path, e))
    }

    /// Loads a game. `tick_rate` is the player's setting.
    pub fn load(&self, internal_id: &str, tick_rate: f64) -> Result<(World, SaveExtras)> {
        let data = self.read(internal_id)?;
        let dump = data
            .dump
            .ok_or_else(|| StoreError::Empty(internal_id.to_owned()))?;
        World::from_dump(&dump, tick_rate)
            .map_err(|e| StoreError::Load(self.path_of(internal_id), e))
    }

    /// Names a savegame (`null` clears the name).
    pub fn rename(&mut self, internal_id: &str, name: Option<String>) -> Result<()> {
        self.entry_mut(internal_id)?.name = name;
        self.write_list()
    }

    /// Deletes a savegame file and its entry (`SavegameManager.deleteSavegame`:
    /// a missing file doesn't stop the entry going).
    pub fn delete(&mut self, internal_id: &str) -> Result<()> {
        self.entry_mut(internal_id)?;
        let path = self.path_of(internal_id);
        if let Err(e) = fs::remove_file(&path) {
            if e.kind() != io::ErrorKind::NotFound {
                return Err(StoreError::Io(path, e));
            }
        }
        self.list.savegames.retain(|g| g.internal_id != internal_id);
        self.write_list()
    }

    /// Imports a savegame file (from shapez CE or a download) as a new
    /// savegame (`SavegameManager.importSavegame`); returns its id. The
    /// game is loaded first, so a file this port can't play is refused.
    pub fn import(&mut self, file: &[u8]) -> Result<String> {
        let source = PathBuf::from("(imported file)");
        let data =
            SavegameData::from_bytes(file).map_err(|e| StoreError::File(source.clone(), e))?;
        if let Some(dump) = &data.dump {
            World::from_dump(dump, 60.0).map_err(|e| StoreError::Load(source, e))?;
        }
        let id = random_uuid();
        self.list.savegames.push(SavegameMetadata {
            internal_id: id.clone(),
            last_update: now_ms(),
            version: u64::from(shapez_sim::save::SAVEGAME_VERSION),
            level: 0,
            name: None,
        });
        self.write_game(&id, &data)?;
        Ok(id)
    }
}
