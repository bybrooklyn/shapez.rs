//! A savegame folder:
//!
//! ```text
//! saves/
//!   savegames.json                  the list, a line per savegame
//!   savegame-{id}.shapez            a game (see `packed`)
//!   backups/{id}/previous.shapez    the save before the last one
//!   backups/{id}/{time}.shapez      a snapshot at most every 15 minutes
//!                                   of play saved; the newest 5 are kept
//!   backups/{id}/damaged-{time}.*   a file that had to be repaired, as it was
//!   backups/{id}/original.bin       the game's `.bin` from before it was
//!                                   first saved here
//! ```
//!
//! A folder written by shapez CE or an older shapez.rs (`savegames.bin`,
//! `savegame-{id}.bin`) opens as it is, and so does a `.shapez` file from
//! when those were readable text (see `text`); a game moves to today's file
//! the next time it is saved, and its old file goes to its backups.
//!
//! Loading repairs what it can (see `Packed::into_data`, `text::recover` and
//! `World::from_dump_repairing`) and, when the file can't be read, or has
//! lost whole blocks of the game, falls back to the newest backup that can,
//! saying what happened in [`Loaded::report`].
//!
//! A save copies what it keeps of the game (`World::snapshot`) and returns;
//! compressing and writing it happen on a background thread. A page has no
//! threads: there [`SaveStore::work`] does them, a little each frame, and
//! [`SaveStore::flush`] all at once. Files are written under temporary names
//! and renamed into place, so a crash mid-save never leaves half a file.
//! Anything that reads waits for the writes before it.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::Duration;
use web_time::{Instant, SystemTime, UNIX_EPOCH};

use shapez_sim::World;
use shapez_sim::save::compact::Snapshot;
use shapez_sim::save::{LoadError, SAVEGAME_VERSION, SaveExtras, Value};

use crate::file::{FileError, SavegameData, SavegameList, SavegameMetadata};
use crate::fs;
use crate::packed::{self, Packer};
use crate::text;

/// The list's file name.
pub const LIST_FILE: &str = "savegames.json";
/// Upstream's list (`SavegameManager`), read when there is no
/// `savegames.json`.
pub const LEGACY_LIST_FILE: &str = "savegames.bin";
/// How far apart (in milliseconds) the timed snapshots of a game are.
pub const SNAPSHOT_EVERY_MS: f64 = 15.0 * 60.0 * 1000.0;
/// How many timed snapshots of a game are kept.
/// (Two in the browser, whose storage is small.)
pub const SNAPSHOTS_KEPT: usize = if cfg!(target_arch = "wasm32") { 2 } else { 5 };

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
        if let (Ok(text), Some(home)) = (fs::read_to_string(&config), &home) {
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
    if !fs::exists(&path) {
        return path;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !fs::exists(p))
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
    let mut bytes = [0u8; 16];
    for chunk in bytes.chunks_mut(8) {
        chunk.copy_from_slice(&fs::random_u64().to_le_bytes());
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

pub use crate::fs::write_atomically;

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

// ------------------------------------------------------------ reading files

/// A loaded game, and what had to be done to load it (empty when the file
/// was sound), in words for the player.
pub struct Loaded {
    pub world: World,
    pub extras: SaveExtras,
    pub report: Vec<String>,
}

/// Reads a savegame file, shapez.rs's own (today's or the older text) or
/// upstream's gzip, keeping what can be read of a damaged one of ours; also
/// returns what was left out.
pub fn read_file(bytes: &[u8]) -> std::result::Result<(SavegameData, Vec<String>), FileError> {
    if packed::is_packed(bytes) {
        return Ok(packed::read(bytes)?.into_data());
    }
    if !text::is_text(bytes) {
        return Ok((SavegameData::from_bytes(bytes)?, Vec::new()));
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        // Bytes gone wrong: read what is still text.
        let lossy = String::from_utf8_lossy(bytes);
        return match text::recover(&lossy) {
            Some(r) => Ok((r.data, r.dropped)),
            None => Err(FileError::Invalid("not a readable savegame".into())),
        };
    };
    match text::from_text(text) {
        Ok(data) => Ok((data, Vec::new())),
        Err(e @ (FileError::Newer(_) | FileError::Older(_))) => Err(e),
        Err(e) => match text::recover(text) {
            Some(r) => Ok((r.data, r.dropped)),
            None => Err(e),
        },
    }
}

/// When the game in a savegame file was saved, and its level.
fn peek(bytes: &[u8]) -> std::result::Result<(f64, u64), FileError> {
    if packed::is_packed(bytes) {
        return packed::peek(bytes);
    }
    let (data, _) = read_file(bytes)?;
    Ok((data.last_update, data.dump.as_ref().map_or(0, level_of)))
}

/// Loads a savegame file, repairing what can be repaired.
pub fn load_file(path: &Path, bytes: &[u8], tick_rate: f64) -> Result<Loaded> {
    // Nearly always: a whole file of ours, read straight into a game.
    if packed::is_packed(bytes)
        && let Ok(file) = packed::read(bytes)
        && file.is_whole()
        && let Some((world, extras)) = World::from_snapshot(&file.snapshot, tick_rate)
    {
        return Ok(Loaded {
            world,
            extras,
            report: Vec::new(),
        });
    }
    let (data, mut report) = read_file(bytes).map_err(|e| StoreError::File(path.to_owned(), e))?;
    let dump = data
        .dump
        .ok_or_else(|| StoreError::Empty(path.display().to_string()))?;
    let (world, extras, fixes) = World::from_dump_repairing(&dump, tick_rate)
        .map_err(|e| StoreError::Load(path.to_owned(), e))?;
    report.extend(fixes);
    Ok(Loaded {
        world,
        extras,
        report,
    })
}

/// "3 minutes", "2 hours", for how much older a backup is.
fn age(ms: f64) -> String {
    let minutes = (ms / 60_000.0).round().max(0.0) as u64;
    match minutes {
        0 => "moments".into(),
        1 => "1 minute".into(),
        2..=119 => format!("{minutes} minutes"),
        _ => format!("{} hours", minutes / 60),
    }
}

// -------------------------------------------------------- the writer thread

/// A piece of work on the folder. Each call does some of it; it is done when
/// one returns a result.
type Job = Box<dyn FnMut() -> Option<Result<()>> + Send>;

/// A [`Job`] of one step.
fn at_once(f: impl FnOnce() -> Result<()> + Send + 'static) -> Job {
    let mut f = Some(f);
    Box::new(move || Some(f.take().map_or(Ok(()), |f| f())))
}

#[derive(Default)]
struct WriterState {
    pending: usize,
    error: Option<StoreError>,
}

#[derive(Default)]
struct Shared {
    /// The jobs to do, where there is no thread to send them to.
    queue: Mutex<VecDeque<Job>>,
    state: Mutex<WriterState>,
    idle: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, WriterState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn finish(&self, result: Result<()>) {
        let mut state = self.lock();
        state.pending -= 1;
        if let Err(e) = result {
            state.error.get_or_insert(e);
        }
        drop(state);
        self.idle.notify_all();
    }
}

/// Runs the folder's writes in order, on a thread of their own or, where
/// threads can't be made (the browser), when asked to ([`Writer::work`]).
struct Writer {
    tx: Option<mpsc::Sender<Job>>,
    thread: Option<thread::JoinHandle<()>>,
    shared: Arc<Shared>,
}

impl Writer {
    fn new() -> Writer {
        let shared = Arc::new(Shared::default());
        let (tx, rx) = mpsc::channel::<Job>();
        let worker = shared.clone();
        let thread = thread::Builder::new()
            .name("savegame writer".into())
            .spawn(move || {
                for mut job in rx {
                    let result = loop {
                        if let Some(result) = job() {
                            break result;
                        }
                    };
                    worker.finish(result);
                }
            })
            .ok();
        Writer {
            tx: thread.as_ref().map(|_| tx),
            thread,
            shared,
        }
    }

    /// A writer without a thread, as in the browser.
    #[cfg(test)]
    fn without_a_thread() -> Writer {
        Writer {
            tx: None,
            thread: None,
            shared: Arc::default(),
        }
    }

    fn submit(&self, job: Job) {
        self.shared.lock().pending += 1;
        let job = match &self.tx {
            Some(tx) => match tx.send(job) {
                Ok(()) => return,
                Err(mpsc::SendError(job)) => job,
            },
            None => job,
        };
        self.queue().push_back(job);
    }

    fn queue(&self) -> MutexGuard<'_, VecDeque<Job>> {
        self.shared.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Does what waits for this thread: a step at least, then as many as
    /// start within `budget`.
    fn work(&self, budget: Duration) {
        let mut queue = self.queue();
        if queue.is_empty() {
            return;
        }
        let start = Instant::now();
        while let Some(job) = queue.front_mut() {
            if let Some(result) = job() {
                queue.pop_front();
                self.shared.finish(result);
            }
            if start.elapsed() >= budget {
                return;
            }
        }
    }

    /// Waits for every write so far; the first that failed since the last
    /// flush, if any.
    fn flush(&self) -> Result<()> {
        self.work(Duration::MAX);
        let mut state = self.shared.lock();
        while state.pending > 0 {
            state = self
                .shared
                .idle
                .wait(state)
                .unwrap_or_else(|e| e.into_inner());
        }
        state.error.take().map_or(Ok(()), Err)
    }

    /// The first write that failed since the last check, without waiting.
    fn take_error(&self) -> Result<()> {
        self.shared.lock().error.take().map_or(Ok(()), Err)
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.work(Duration::MAX);
        drop(self.tx.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |e| StoreError::Io(path.to_owned(), e)
}

fn remove_if_there(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(StoreError::Io(path.to_owned(), e)),
    }
}

/// The timed snapshots in a backups folder, newest first, by the time in
/// their names.
fn snapshots(backups: &Path) -> Vec<(u64, PathBuf)> {
    let mut found: Vec<(u64, PathBuf)> = fs::read_dir(backups)
        .into_iter()
        .flatten()
        .filter_map(|path| {
            let stem = path.file_name()?.to_str()?.strip_suffix(".shapez")?;
            Some((stem.parse().ok()?, path))
        })
        .collect();
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found
}

/// Writes a game's file, keeping the last one as `previous.shapez`, a
/// timed snapshot when the newest is old enough, and a `.bin` it replaces as
/// `original.bin`.
fn write_game_file(
    path: &Path,
    legacy: &Path,
    backups: &Path,
    bytes: &[u8],
    now: f64,
) -> Result<()> {
    fs::create_dir_all(backups).map_err(io_err(backups))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.{}.tmp", fs::tmp_tag()));
    if let Err(e) = fs::write_synced(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(StoreError::Io(tmp, e));
    }
    if fs::exists(path) {
        // A copy, so that the save is there at every moment until the new
        // one takes its place.
        let previous = backups.join("previous.shapez");
        let last = fs::read(path).map_err(io_err(path))?;
        write_atomically(&previous, &last).map_err(io_err(&previous))?;
    } else if fs::exists(legacy) {
        let original = backups.join("original.bin");
        if fs::exists(&original) {
            remove_if_there(legacy)?;
        } else {
            fs::rename(legacy, &original).map_err(io_err(&original))?;
        }
    }
    fs::rename(&tmp, path).map_err(io_err(path))?;
    let kept = snapshots(backups);
    if kept
        .first()
        .is_none_or(|(at, _)| now - *at as f64 >= SNAPSHOT_EVERY_MS)
    {
        let snapshot = backups.join(format!("{}.shapez", now as u64));
        fs::copy(path, &snapshot).map_err(io_err(&snapshot))?;
    }
    for (_, old) in snapshots(backups).into_iter().skip(SNAPSHOTS_KEPT) {
        remove_if_there(&old)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- the store

/// A savegame folder.
pub struct SaveStore {
    dir: PathBuf,
    list: SavegameList,
    writer: Writer,
}

impl SaveStore {
    /// Opens (and creates) a savegame folder and reads its list. With no
    /// list, or one that can't be read, the list is rebuilt from the game
    /// files in the folder (their names are lost).
    pub fn open(dir: impl Into<PathBuf>) -> Result<SaveStore> {
        let dir = dir.into();
        fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        let read = |name: &str| match fs::read(&dir.join(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(StoreError::Io(dir.join(name), e)),
        };
        let list = if let Some(bytes) = read(LIST_FILE)? {
            std::str::from_utf8(&bytes)
                .ok()
                .and_then(|t| text::list_from_text(t).ok())
        } else if let Some(bytes) = read(LEGACY_LIST_FILE)? {
            SavegameList::from_bytes(&bytes).ok()
        } else {
            None
        };
        let list = match list {
            Some(list) => list,
            None => Self::scan(&dir),
        };
        Ok(SaveStore {
            dir,
            list,
            writer: Writer::new(),
        })
    }

    /// A list made from the game files in `dir`.
    fn scan(dir: &Path) -> SavegameList {
        let mut savegames: Vec<SavegameMetadata> = Vec::new();
        let mut entries: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().collect();
        // `.shapez` before `.bin`, so a game in both is listed from its
        // newer file.
        entries.sort_by_key(|p| p.extension().is_some_and(|e| e == "bin"));
        for path in entries {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some(id) = name
                .strip_prefix("savegame-")
                .and_then(|n| n.strip_suffix(".shapez").or_else(|| n.strip_suffix(".bin")))
            else {
                continue;
            };
            if savegames.iter().any(|g| g.internal_id == id) {
                continue;
            }
            let Some((last_update, level)) = fs::read(&path).ok().and_then(|b| peek(&b).ok())
            else {
                continue;
            };
            savegames.push(SavegameMetadata {
                internal_id: id.to_owned(),
                last_update,
                version: u64::from(SAVEGAME_VERSION),
                level,
                name: None,
            });
        }
        let mut list = SavegameList { savegames };
        list.sort_and_trim();
        list
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The savegames, newest first.
    pub fn savegames(&self) -> &[SavegameMetadata] {
        &self.list.savegames
    }

    /// `savegame-{id}.shapez`, made safe as upstream does.
    pub fn path_of(&self, internal_id: &str) -> PathBuf {
        self.dir.join(safe_file_name(&format!(
            "savegame-{internal_id}.{}",
            text::EXTENSION
        )))
    }

    /// Upstream's `savegame-{id}.bin`, read until the game is next saved.
    pub fn legacy_path_of(&self, internal_id: &str) -> PathBuf {
        self.dir
            .join(safe_file_name(&format!("savegame-{internal_id}.bin")))
    }

    /// The game's backups folder.
    pub fn backups_of(&self, internal_id: &str) -> PathBuf {
        self.dir.join("backups").join(safe_file_name(internal_id))
    }

    /// The file a game is in now (its text file, else its old one).
    fn current_file(&self, internal_id: &str) -> PathBuf {
        let path = self.path_of(internal_id);
        if fs::exists(&path) {
            return path;
        }
        let legacy = self.legacy_path_of(internal_id);
        if fs::exists(&legacy) { legacy } else { path }
    }

    /// Writes the list (trimming it to the newest games, whose files go).
    fn write_list(&mut self) {
        for old in self.list.sort_and_trim() {
            self.remove_files(&old.internal_id);
        }
        let path = self.dir.join(LIST_FILE);
        let text = text::list_to_text(&self.list);
        self.writer.submit(at_once(move || {
            write_atomically(&path, text.as_bytes()).map_err(io_err(&path))
        }));
    }

    fn remove_files(&self, internal_id: &str) {
        let files = [self.path_of(internal_id), self.legacy_path_of(internal_id)];
        let backups = self.backups_of(internal_id);
        self.writer.submit(at_once(move || {
            for file in &files {
                remove_if_there(file)?;
            }
            match fs::remove_dir_all(&backups) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(StoreError::Io(backups, e)),
            }
        }));
    }

    fn entry_mut(&mut self, internal_id: &str) -> Result<&mut SavegameMetadata> {
        self.list
            .savegames
            .iter_mut()
            .find(|g| g.internal_id == internal_id)
            .ok_or_else(|| StoreError::NoSuchSavegame(internal_id.to_owned()))
    }

    /// Writes a game to its file (in the background) and updates the list
    /// (`Savegame.updateData` + `writeSavegameAndMetadata`). `file` makes the
    /// file's bytes, a step a call.
    fn write_game(
        &mut self,
        internal_id: &str,
        now: f64,
        level: u64,
        mut file: impl FnMut() -> Option<Vec<u8>> + Send + 'static,
    ) -> Result<()> {
        let entry = self.entry_mut(internal_id)?;
        entry.last_update = now;
        entry.version = u64::from(SAVEGAME_VERSION);
        entry.level = level;
        let path = self.path_of(internal_id);
        let legacy = self.legacy_path_of(internal_id);
        let backups = self.backups_of(internal_id);
        self.writer.submit(Box::new(move || {
            let bytes = file()?;
            Some(write_game_file(&path, &legacy, &backups, &bytes, now))
        }));
        self.write_list();
        // An earlier write that failed is reported now.
        self.writer.take_error()
    }

    /// [`SaveStore::write_game`] of a snapshot.
    fn write_snapshot(
        &mut self,
        internal_id: &str,
        snapshot: Snapshot,
        level: u64,
        mods: Vec<Value>,
    ) -> Result<()> {
        let now = now_ms();
        // The packer is made in the first step too, away from the frame
        // that saves: writing out the head is most of a small game's save.
        let mut snapshot = Some((snapshot, mods));
        let mut packer = None;
        self.write_game(internal_id, now, level, move || {
            if let Some((snapshot, mods)) = snapshot.take() {
                packer = Some(Packer::new(snapshot, now, mods));
            }
            if packer.as_mut()?.step() {
                return None;
            }
            packer.take().map(Packer::finish)
        })
    }

    /// Saves a new game; returns its id.
    pub fn create(&mut self, world: &World, extras: &SaveExtras) -> Result<String> {
        let id = random_uuid();
        self.list.savegames.push(SavegameMetadata {
            internal_id: id.clone(),
            last_update: now_ms(),
            version: u64::from(SAVEGAME_VERSION),
            level: 0,
            name: None,
        });
        self.save(&id, world, extras)?;
        Ok(id)
    }

    /// Saves a game over its savegame. The file is written in the
    /// background; an error from an earlier write comes back here, and
    /// [`SaveStore::flush`] waits for the writes.
    pub fn save(&mut self, internal_id: &str, world: &World, extras: &SaveExtras) -> Result<()> {
        self.entry_mut(internal_id)?;
        let snapshot = world.snapshot(extras);
        let level = if world.entities.is_empty() {
            0
        } else {
            world.hub_goals.level
        };
        self.write_snapshot(internal_id, snapshot, level, Vec::new())
    }

    /// Where there are no threads (the browser), does some of the writing
    /// that waits, for about `budget`; to be called every frame.
    pub fn work(&self, budget: Duration) {
        self.writer.work(budget);
    }

    /// Waits until everything saved so far is on disk.
    pub fn flush(&self) -> Result<()> {
        self.writer.flush()
    }

    /// Reads a game's file (what can be read of it).
    pub fn read(&self, internal_id: &str) -> Result<SavegameData> {
        self.flush()?;
        let path = self.current_file(internal_id);
        let bytes = fs::read(&path).map_err(io_err(&path))?;
        read_file(&bytes)
            .map(|(data, _)| data)
            .map_err(|e| StoreError::File(path, e))
    }

    /// The game as upstream's file (`savegame.bin`, which shapez CE can
    /// import).
    pub fn export(&self, internal_id: &str) -> Result<Vec<u8>> {
        Ok(self.read(internal_id)?.to_bytes())
    }

    /// Loads a game, repairing it or falling back to its newest readable
    /// backup if need be; [`Loaded::report`] says what was done. A file
    /// that needed repair is kept in the backups as it was. `tick_rate` is
    /// the player's setting.
    pub fn load(&self, internal_id: &str, tick_rate: f64) -> Result<Loaded> {
        self.flush()?;
        let path = self.current_file(internal_id);
        let loaded = fs::read(&path).map_err(io_err(&path)).and_then(|bytes| {
            let loaded = load_file(&path, &bytes, tick_rate)?;
            // A block lost from a packed file is thousands of buildings:
            // more than the minutes since a whole backup.
            let lost_blocks = !loaded.report.is_empty()
                && packed::is_packed(&bytes)
                && packed::read(&bytes).is_ok_and(|p| !p.is_whole());
            Ok((loaded, lost_blocks))
        });
        let (partly, error) = match loaded {
            Ok((loaded, true)) => (Some(loaded), None),
            Ok((loaded, false)) => {
                if !loaded.report.is_empty() {
                    self.keep_damaged(internal_id, &path);
                }
                return Ok(loaded);
            }
            Err(e) => (None, Some(e)),
        };
        let saved_at = self
            .list
            .savegames
            .iter()
            .find(|g| g.internal_id == internal_id)
            .map_or(0.0, |g| g.last_update);
        for backup in self.backups(internal_id) {
            let Ok(bytes) = fs::read(&backup) else {
                continue;
            };
            let Ok(mut loaded) = load_file(&backup, &bytes, tick_rate) else {
                continue;
            };
            if partly.is_some() && !loaded.report.is_empty() {
                continue;
            }
            let backup_time = peek(&bytes).map_or(0.0, |(at, _)| at);
            let why = match &error {
                None => "part of the save file was lost".to_owned(),
                Some(StoreError::Io(_, e)) if e.kind() == io::ErrorKind::NotFound => {
                    "the save file is missing".to_owned()
                }
                Some(StoreError::Load(_, e)) => {
                    format!("the save could not be repaired ({})", e.message)
                }
                Some(_) => "the save file could not be read".to_owned(),
            };
            loaded.report.insert(
                0,
                format!(
                    "{why}, so the backup from {} before your last save was loaded",
                    age(saved_at - backup_time)
                ),
            );
            if fs::exists(&path) {
                self.keep_damaged(internal_id, &path);
            }
            return Ok(loaded);
        }
        match (partly, error) {
            (Some(loaded), _) => {
                self.keep_damaged(internal_id, &path);
                Ok(loaded)
            }
            (None, Some(error)) => Err(error),
            (None, None) => unreachable!("one or the other"),
        }
    }

    /// The backups to fall back on, best first: the save before the last,
    /// the timed snapshots newest first, then the `.bin` it came from.
    fn backups(&self, internal_id: &str) -> Vec<PathBuf> {
        let dir = self.backups_of(internal_id);
        let mut out = vec![dir.join("previous.shapez")];
        out.extend(snapshots(&dir).into_iter().map(|(_, p)| p));
        out.push(dir.join("original.bin"));
        out.retain(|p| fs::exists(p));
        out
    }

    /// Copies a file that needed repair into the backups, as it was (if
    /// that fails, the game still loads).
    fn keep_damaged(&self, internal_id: &str, path: &Path) {
        let backups = self.backups_of(internal_id);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("shapez");
        let copy = backups.join(format!("damaged-{}.{ext}", now_ms() as u64));
        let _ = fs::create_dir_all(&backups).and_then(|()| fs::copy(path, &copy));
    }

    /// Names a savegame (`null` clears the name).
    pub fn rename(&mut self, internal_id: &str, name: Option<String>) -> Result<()> {
        self.entry_mut(internal_id)?.name = name;
        self.write_list();
        self.flush()
    }

    /// Deletes a savegame, its backups and its entry
    /// (`SavegameManager.deleteSavegame`: a missing file doesn't stop the
    /// entry going).
    pub fn delete(&mut self, internal_id: &str) -> Result<()> {
        self.entry_mut(internal_id)?;
        self.remove_files(internal_id);
        self.list.savegames.retain(|g| g.internal_id != internal_id);
        self.write_list();
        self.flush()
    }

    /// Imports a savegame file (from shapez CE, a download, or a `.shapez`
    /// file) as a new savegame (`SavegameManager.importSavegame`); returns
    /// its id. A file that can't be played even after repair is refused;
    /// what repair would change is reported when the game is loaded.
    pub fn import(&mut self, file: &[u8]) -> Result<String> {
        let source = PathBuf::from("(imported file)");
        let (data, _) = read_file(file).map_err(|e| StoreError::File(source.clone(), e))?;
        // A sound game is written as one saved here is; one that needs
        // repair, or without a game in it, as the text that keeps it as it
        // came.
        let mut snapshot = None;
        if let Some(dump) = &data.dump {
            match World::from_dump(dump, 60.0) {
                Ok((world, _)) => snapshot = Some(Snapshot::of_loaded_dump(dump, &world)),
                Err(_) => {
                    World::from_dump_repairing(dump, 60.0)
                        .map_err(|e| StoreError::Load(source, e))?;
                }
            }
        }
        let level = data.dump.as_ref().map_or(0, level_of);
        let id = random_uuid();
        self.list.savegames.push(SavegameMetadata {
            internal_id: id.clone(),
            last_update: now_ms(),
            version: u64::from(SAVEGAME_VERSION),
            level: 0,
            name: None,
        });
        match snapshot {
            Some(snapshot) => self.write_snapshot(&id, snapshot, level, data.mods)?,
            None => self.write_game(&id, now_ms(), level, move || {
                Some(text::to_text(&data).into_bytes())
            })?,
        }
        self.flush()?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As in the browser: nothing is written until the store is told to
    /// work, and then a step at a time.
    #[test]
    fn without_threads_a_save_waits_for_work() {
        let dir = std::env::temp_dir().join(format!("shapez-save-work-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut store = SaveStore::open(&dir).unwrap();
        store.writer = Writer::without_a_thread();
        let world = World::new_game(1, 60.0, Default::default());
        let extras = SaveExtras::default();
        let id = store.create(&world, &extras).unwrap();
        let path = store.path_of(&id);
        assert!(!fs::exists(&path));
        let mut steps = 0;
        while !store.writer.queue().is_empty() {
            store.work(Duration::ZERO);
            steps += 1;
        }
        assert!(steps >= 2, "the game and the list: {steps}");
        assert!(fs::exists(&path) && fs::exists(&dir.join(LIST_FILE)));

        // Reading, flushing and closing the folder do all of it.
        store.save(&id, &world, &extras).unwrap();
        assert!(store.load(&id, 60.0).unwrap().report.is_empty());
        assert!(store.writer.queue().is_empty());
        fs::remove_file(&path).unwrap();
        store.save(&id, &world, &extras).unwrap();
        store.flush().unwrap();
        assert!(fs::exists(&path));
        fs::remove_file(&path).unwrap();
        store.save(&id, &world, &extras).unwrap();
        drop(store);
        assert!(fs::exists(&path));
        fs::remove_dir_all(&dir).unwrap();
    }
}
