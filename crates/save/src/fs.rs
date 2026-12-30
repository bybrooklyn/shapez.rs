//! The few file operations the savegame folder needs. On a desktop they
//! are the system's; in the browser build there are no files, so the same
//! paths are kept in the page's IndexedDB (read into memory at start), and
//! the store works unchanged.

use std::io;
use std::path::{Path, PathBuf};

/// A short tag that keeps temporary file names apart.
pub fn tmp_tag() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::process::id().to_string()
    }
    #[cfg(target_arch = "wasm32")]
    {
        "web".to_string()
    }
}

/// Some randomness for ids (the system's where it gives any).
pub fn random_u64() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        let hi = (js_sys::Math::random() * 4294967296.0) as u64;
        let lo = (js_sys::Math::random() * 4294967296.0) as u64;
        (hi << 32) | lo
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.finish()
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::fs;
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    pub fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = fs::File::create(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    pub fn create_dir_all(path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
        fs::copy(from, to).map(|_| ())
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    pub fn remove_dir_all(path: &Path) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    pub fn read_dir(path: &Path) -> io::Result<Vec<PathBuf>> {
        fs::read_dir(path)?.map(|e| e.map(|e| e.path())).collect()
    }

    pub fn exists(path: &Path) -> bool {
        path.exists()
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    //! Files in the page's IndexedDB (database [`DB_NAME`], store
    //! [`STORE`]: the path as the key, the bytes as the value), as the
    //! browser version of shapez kept its savegames. All of them are read
    //! into memory once, before the game starts ([`open_web_storage`]);
    //! after that reads, writes, renames and deletes happen in memory, and
    //! what they changed goes to the database right after the frame, in one
    //! transaction ([`write_now`]). So a save, which writes a temporary
    //! file and moves two others round, copies its text once inside the
    //! frame instead of six times, and the database holds either all of a
    //! save or none of it. A write the browser refuses (its storage full)
    //! is reported by the next one.
    //!
    //! Saves from before kept in `localStorage` (the key [`LS_PREFIX`] and
    //! the path, the value the deflated bytes one character per byte) are
    //! moved into the database when it opens. Where IndexedDB can't be had
    //! (some private windows), files go to `localStorage` as before, or
    //! last for the visit only if that is refused too. Folders are implied
    //! by the paths.
    //!
    //! IndexedDB finishes its writes after the call that queued them, and
    //! a tab that closes or reloads can cut them off. So the writes not yet
    //! finished are counted, and [`rescue_unfinished`] (called as the page
    //! goes away) copies those files into `localStorage`, which writes at
    //! once, under [`RESCUE_PREFIX`]; the next start puts them back over
    //! the database's older copies.

    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, BTreeSet};
    use std::io;
    use std::path::{Path, PathBuf};

    use js_sys::Uint8Array;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{IdbDatabase, IdbRequest, IdbTransactionMode};

    const LS_PREFIX: &str = "shapez.rs:";
    /// `localStorage` copies of files whose database write hadn't finished
    /// when the page went away (an empty value: the file was deleted).
    const RESCUE_PREFIX: &str = "shapez.rs-rescue:";
    const DB_NAME: &str = "shapez.rs";
    const STORE: &str = "files";

    struct Db {
        db: IdbDatabase,
        /// Notes a refused transaction (shared by all of them).
        on_error: Closure<dyn FnMut(web_sys::Event)>,
    }

    thread_local! {
        /// Every file, its bytes kept by JavaScript: files are copied and
        /// renamed without copying them, and the module's own memory (which
        /// never shrinks) doesn't grow with them. Never changed in place.
        static FILES: RefCell<Option<BTreeMap<String, Uint8Array>>> = const { RefCell::new(None) };
        /// Paths changed since the last [`write_now`].
        static CHANGED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
        /// The transactions still under way.
        static UNDER_WAY: RefCell<Vec<web_sys::IdbTransaction>> = const { RefCell::new(Vec::new()) };
        /// Whether files were copied into `localStorage` by
        /// [`rescue_unfinished`] and the page then lived on.
        static RESCUED: Cell<bool> = const { Cell::new(false) };
        /// Whether a [`write_now`] is coming after the frame.
        static SCHEDULED: Cell<bool> = const { Cell::new(false) };
        static DB: RefCell<Option<Db>> = const { RefCell::new(None) };
        static REFUSED: RefCell<Option<String>> = const { RefCell::new(None) };
        /// Paths with database writes or deletes not yet finished, and how
        /// many.
        static UNFINISHED: RefCell<BTreeMap<String, u32>> = const { RefCell::new(BTreeMap::new()) };
    }

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    fn key(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    fn to_chars(bytes: &[u8]) -> String {
        miniz_oxide::deflate::compress_to_vec(bytes, 6)
            .into_iter()
            .map(char::from)
            .collect()
    }

    fn from_chars(text: &str) -> Option<Vec<u8>> {
        let bytes: Option<Vec<u8>> = text.chars().map(|c| u8::try_from(c).ok()).collect();
        miniz_oxide::inflate::decompress_to_vec(&bytes?).ok()
    }

    /// The `localStorage` files (path, bytes).
    fn local_files() -> Vec<(String, Vec<u8>)> {
        local_entries(LS_PREFIX)
            .into_iter()
            .filter_map(|(path, bytes)| Some((path, bytes?)))
            .collect()
    }

    /// The `localStorage` entries under `prefix` (path, bytes; `None` for
    /// an empty value).
    fn local_entries(prefix: &str) -> Vec<(String, Option<Vec<u8>>)> {
        let Some(s) = storage() else {
            return Vec::new();
        };
        let n = s.length().unwrap_or(0);
        // Keys first: reading them while removing would skip some.
        let keys: Vec<String> = (0..n).filter_map(|i| s.key(i).ok().flatten()).collect();
        keys.into_iter()
            .filter_map(|k| {
                let path = k.strip_prefix(prefix)?.to_owned();
                let value = s.get_item(&k).ok().flatten()?;
                if value.is_empty() {
                    return Some((path, None));
                }
                Some((path, Some(from_chars(&value)?)))
            })
            .collect()
    }

    /// Waits for a transaction to finish; whether it did.
    async fn finished(tx: &web_sys::IdbTransaction) -> bool {
        let promise = js_sys::Promise::new(&mut |resolve, reject| {
            tx.set_oncomplete(Some(&resolve));
            tx.set_onerror(Some(&reject));
            tx.set_onabort(Some(&reject));
        });
        JsFuture::from(promise).await.is_ok()
    }

    /// Waits for an IndexedDB request; its result.
    async fn done(req: &IdbRequest) -> Result<JsValue, JsValue> {
        let promise = js_sys::Promise::new(&mut |resolve, reject| {
            req.set_onsuccess(Some(&resolve));
            req.set_onerror(Some(&reject));
        });
        JsFuture::from(promise).await?;
        req.result()
    }

    async fn open_db() -> Result<IdbDatabase, JsValue> {
        let factory = web_sys::window()
            .ok_or("no window")?
            .indexed_db()?
            .ok_or("no IndexedDB")?;
        let req = factory.open_with_u32(DB_NAME, 1)?;
        let upgrading = req.clone();
        let upgrade = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            if let Ok(db) = upgrading.result().and_then(|r| r.dyn_into::<IdbDatabase>())
                && !db.object_store_names().contains(STORE)
            {
                let _ = db.create_object_store(STORE);
            }
        });
        req.set_onupgradeneeded(Some(upgrade.as_ref().unchecked_ref()));
        let db = done(&req).await?.dyn_into::<IdbDatabase>()?;
        drop(upgrade);
        Ok(db)
    }

    /// Every file in the database (path, bytes).
    async fn db_files(db: &IdbDatabase) -> Result<Vec<(String, Uint8Array)>, JsValue> {
        let tx = db.transaction_with_str(STORE)?;
        let store = tx.object_store(STORE)?;
        let keys = done(&store.get_all_keys()?).await?;
        let values = done(&store.get_all()?).await?;
        let keys = js_sys::Array::from(&keys);
        let values = js_sys::Array::from(&values);
        Ok(keys
            .iter()
            .zip(values.iter())
            .filter_map(|(k, v)| Some((k.as_string()?, v.dyn_into::<Uint8Array>().ok()?)))
            .collect())
    }

    /// Opens the browser's storage and reads every file into memory; call
    /// (and wait for) it once before anything reads or writes a file.
    /// `localStorage` files from before are moved into IndexedDB (the
    /// copies there go once the database has them).
    pub async fn open_web_storage() {
        let db = match open_db().await {
            Ok(db) => db,
            Err(e) => {
                web_sys::console::warn_2(
                    &"shapez.rs: no IndexedDB, saving to localStorage:".into(),
                    &e,
                );
                return;
            }
        };
        let mut files: BTreeMap<String, Uint8Array> = match db_files(&db).await {
            Ok(f) => f.into_iter().collect(),
            Err(e) => {
                web_sys::console::warn_2(
                    &"shapez.rs: IndexedDB unreadable, saving to localStorage:".into(),
                    &e,
                );
                return;
            }
        };
        let on_error = Closure::<dyn FnMut(web_sys::Event)>::new(|_| {
            REFUSED.with(|r| {
                *r.borrow_mut() =
                    Some("the browser refused to save (its storage may be full)".into())
            });
        });
        let old = local_files();
        if !old.is_empty() {
            let moved = (|| -> Result<web_sys::IdbTransaction, JsValue> {
                let tx = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
                let store = tx.object_store(STORE)?;
                for (path, bytes) in &old {
                    // A newer copy in the database wins.
                    if !files.contains_key(path) {
                        store.put_with_key(&Uint8Array::from(&bytes[..]), &path.into())?;
                    }
                }
                Ok(tx)
            })();
            let finished = match moved {
                Ok(tx) => finished(&tx).await,
                Err(_) => false,
            };
            // Not moved, they are read from `localStorage` again next time.
            if finished && let Some(s) = storage() {
                for (path, _) in &old {
                    let _ = s.remove_item(&format!("{LS_PREFIX}{path}"));
                }
            }
            for (path, bytes) in old {
                files
                    .entry(path)
                    .or_insert_with(|| Uint8Array::from(&bytes[..]));
            }
        }
        // Files the last visit couldn't finish writing: newer than the
        // database's copies.
        let rescued = local_entries(RESCUE_PREFIX);
        if !rescued.is_empty() {
            let put = (|| -> Result<web_sys::IdbTransaction, JsValue> {
                let tx = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
                let store = tx.object_store(STORE)?;
                for (path, bytes) in &rescued {
                    match bytes {
                        Some(b) => store.put_with_key(&Uint8Array::from(&b[..]), &path.into())?,
                        None => store.delete(&path.into())?,
                    };
                }
                Ok(tx)
            })();
            let done = match put {
                Ok(tx) => finished(&tx).await,
                Err(_) => false,
            };
            // Removed once the database has them, so a later visit doesn't
            // put them back over newer saves.
            if done && let Some(s) = storage() {
                for (path, _) in &rescued {
                    let _ = s.remove_item(&format!("{RESCUE_PREFIX}{path}"));
                }
            }
            web_sys::console::info_1(
                &format!(
                    "shapez.rs: put back {} file(s) the last visit hadn't finished saving",
                    rescued.len()
                )
                .into(),
            );
            for (path, bytes) in rescued {
                match bytes {
                    Some(b) => {
                        files.insert(path, Uint8Array::from(&b[..]));
                    }
                    None => {
                        files.remove(&path);
                    }
                }
            }
        }
        FILES.with(|f| *f.borrow_mut() = Some(files));
        DB.with(|d| *d.borrow_mut() = Some(Db { db, on_error }));
    }

    /// Notes that a database write to `path` was queued (`+1`) or ended.
    fn count_unfinished(path: &str, queued: bool) {
        UNFINISHED.with(|u| {
            let mut u = u.borrow_mut();
            if queued {
                *u.entry(path.to_owned()).or_default() += 1;
            } else if let Some(n) = u.get_mut(path) {
                *n -= 1;
                if *n == 0 {
                    u.remove(path);
                }
            }
        });
    }

    /// The files whose last change the database doesn't have yet.
    fn unfinished() -> BTreeSet<String> {
        let mut paths = CHANGED.with(|c| c.borrow().clone());
        UNFINISHED.with(|u| paths.extend(u.borrow().keys().cloned()));
        paths
    }

    /// How many files have database writes still to finish.
    pub fn unfinished_writes() -> usize {
        unfinished().len()
    }

    /// Copies every file whose database write hasn't finished into
    /// `localStorage` (which writes at once), for the next start to put
    /// back: call it as the page goes away. Returns how many it copied.
    ///
    /// `kept`: the browser puts the page away whole, to show it again if
    /// the player comes back to it. A write still under way then never
    /// ends, and in Safari's engine the next visit waited for it for ever
    /// before it could read its saves; so it's called off, the copies
    /// having been made.
    pub fn rescue_unfinished(kept: bool) -> usize {
        write_now();
        let Some(s) = storage() else {
            return 0;
        };
        let paths = unfinished();
        let mut copied = 0;
        for path in &paths {
            let value = with(|f| f.get(path).map(|b| to_chars(&b.to_vec()))).unwrap_or_default();
            if s.set_item(&format!("{RESCUE_PREFIX}{path}"), &value)
                .is_ok()
            {
                copied += 1;
            }
        }
        if copied > 0 {
            RESCUED.set(true);
        }
        if kept && copied == paths.len() {
            for tx in UNDER_WAY.take() {
                let _ = tx.abort();
            }
        }
        copied
    }

    /// The page is shown again after [`rescue_unfinished`]: what it called
    /// off is written, and the copies, older than the next save, go.
    pub fn write_rescued() {
        if RESCUED.get() {
            CHANGED.with(|c| {
                let paths = local_entries(RESCUE_PREFIX).into_iter().map(|(p, _)| p);
                c.borrow_mut().extend(paths);
            });
            write_now();
        }
    }

    fn with<R>(f: impl FnOnce(&mut BTreeMap<String, Uint8Array>) -> R) -> R {
        FILES.with(|files| {
            let mut files = files.borrow_mut();
            let files = files.get_or_insert_with(|| {
                local_files()
                    .into_iter()
                    .map(|(path, bytes)| (path, Uint8Array::from(&bytes[..])))
                    .collect()
            });
            f(files)
        })
    }

    fn not_found(path: &str) -> io::Error {
        io::Error::new(io::ErrorKind::NotFound, format!("{path}: no such file"))
    }

    fn refuse(why: &str) {
        REFUSED.with(|r| *r.borrow_mut() = Some(why.into()));
    }

    const FULL: &str = "the browser's storage for this page is full";

    /// Notes that `paths` changed, to be written once the frame is over.
    /// An error from an earlier write comes back here.
    fn changed<const N: usize>(paths: [String; N]) -> io::Result<()> {
        CHANGED.with(|c| c.borrow_mut().extend(paths));
        if !SCHEDULED.replace(true) {
            let later = Closure::once_into_js(write_now);
            let set = web_sys::window().and_then(|w| {
                w.set_timeout_with_callback_and_timeout_and_arguments_0(later.unchecked_ref(), 0)
                    .ok()
            });
            if set.is_none() {
                write_now();
            }
        }
        match REFUSED.with(|r| r.borrow_mut().take()) {
            Some(refused) => Err(io::Error::new(io::ErrorKind::StorageFull, refused)),
            None => Ok(()),
        }
    }

    /// Hands the changes so far to the browser's storage. This happens by
    /// itself after the frame; a page being hidden or closed does it at
    /// once, as it may not run again.
    pub fn write_now() {
        SCHEDULED.set(false);
        let paths = CHANGED.take();
        if paths.is_empty() {
            return;
        }
        let files: Vec<(String, Option<Uint8Array>)> = with(|f| {
            paths
                .into_iter()
                .map(|p| {
                    let bytes = f.get(&p).cloned();
                    (p, bytes)
                })
                .collect()
        });
        let to_db = DB.with(|d| d.borrow().as_ref().map(|d| store_db(d, &files)));
        match to_db {
            Some(Ok(())) => {}
            Some(Err(_)) => refuse(FULL),
            None => store_locally(&files),
        }
    }

    /// Queues one transaction that writes `files` (or with `None` deletes
    /// them).
    fn store_db(d: &Db, files: &[(String, Option<Uint8Array>)]) -> Result<(), JsValue> {
        let tx =
            d.db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        tx.set_onerror(Some(d.on_error.as_ref().unchecked_ref()));
        let store = tx.object_store(STORE)?;
        for (path, bytes) in files {
            match bytes {
                Some(b) => store.put_with_key(b, &path.into())?,
                None => store.delete(&path.into())?,
            };
        }
        // Counted until it completes or aborts (an error aborts it too, so
        // each transaction ends exactly once).
        let paths: Vec<String> = files.iter().map(|(p, _)| p.clone()).collect();
        for path in &paths {
            count_unfinished(path, true);
        }
        let this = tx.clone();
        let ended = move |aborted: bool| {
            UNDER_WAY.with(|u| u.borrow_mut().retain(|t| *t != this));
            for path in &paths {
                count_unfinished(path, false);
                if !aborted && RESCUED.get() {
                    // The database has it now.
                    if let Some(s) = storage() {
                        let _ = s.remove_item(&format!("{RESCUE_PREFIX}{path}"));
                    }
                }
            }
            if aborted {
                // They go with the next write.
                CHANGED.with(|c| c.borrow_mut().extend(paths.iter().cloned()));
            }
        };
        // Handed to JavaScript, which frees them with the transaction.
        let done = ended.clone();
        let complete =
            Closure::<dyn FnMut(web_sys::Event)>::new(move |_| done(false)).into_js_value();
        let on_error = d.on_error.as_ref().clone();
        let this_too = tx.clone();
        let abort = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            let called_off = !UNDER_WAY.with(|u| u.borrow().contains(&this_too));
            ended(true);
            if called_off {
                return;
            }
            let _ = on_error
                .unchecked_ref::<js_sys::Function>()
                .call1(&JsValue::NULL, &e);
        })
        .into_js_value();
        tx.set_oncomplete(Some(complete.unchecked_ref()));
        tx.set_onabort(Some(abort.unchecked_ref()));
        UNDER_WAY.with(|u| u.borrow_mut().push(tx));
        Ok(())
    }

    /// The same into `localStorage`, where there's no database. With no
    /// storage at all (a private window that refuses it) the files last for
    /// this visit only.
    fn store_locally(files: &[(String, Option<Uint8Array>)]) {
        let Some(s) = storage() else {
            return;
        };
        // What goes first, for the room.
        for (path, _) in files.iter().filter(|(_, b)| b.is_none()) {
            if s.remove_item(&format!("{LS_PREFIX}{path}")).is_err() {
                refuse("storage refused");
            }
        }
        for (path, bytes) in files {
            if let Some(b) = bytes
                && s.set_item(&format!("{LS_PREFIX}{path}"), &to_chars(&b.to_vec()))
                    .is_err()
            {
                refuse(FULL);
            }
        }
    }

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        let k = key(path);
        with(|f| f.get(&k).map(Uint8Array::to_vec)).ok_or_else(|| not_found(&k))
    }

    pub fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
        let k = key(path);
        with(|f| f.insert(k.clone(), Uint8Array::from(bytes)));
        changed([k])
    }

    pub fn create_dir_all(_: &Path) -> io::Result<()> {
        Ok(())
    }

    pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (key(from), key(to));
        let bytes = with(|f| f.remove(&from)).ok_or_else(|| not_found(&from))?;
        with(|f| f.insert(to.clone(), bytes));
        changed([from, to])
    }

    pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (key(from), key(to));
        let bytes = with(|f| f.get(&from).cloned()).ok_or_else(|| not_found(&from))?;
        with(|f| f.insert(to.clone(), bytes));
        changed([to])
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        let k = key(path);
        if with(|f| f.remove(&k)).is_none() {
            return Err(not_found(&k));
        }
        changed([k])
    }

    pub fn remove_dir_all(path: &Path) -> io::Result<()> {
        let dir = format!("{}/", key(path));
        let gone: Vec<String> = with(|f| {
            let keys: Vec<String> = f.keys().filter(|k| k.starts_with(&dir)).cloned().collect();
            for k in &keys {
                f.remove(k);
            }
            keys
        });
        if gone.is_empty() {
            return Err(not_found(&dir));
        }
        for k in gone {
            changed([k])?;
        }
        Ok(())
    }

    /// The files and folders right inside `path`.
    pub fn read_dir(path: &Path) -> io::Result<Vec<PathBuf>> {
        let dir = format!("{}/", key(path));
        let mut out: Vec<PathBuf> = with(|f| {
            f.keys()
                .filter_map(|k| k.strip_prefix(&dir))
                .map(|rest| rest.split('/').next().unwrap_or(rest))
                .map(|name| path.join(name))
                .collect()
        });
        out.dedup();
        Ok(out)
    }

    pub fn exists(path: &Path) -> bool {
        let k = key(path);
        let dir = format!("{k}/");
        with(|f| f.contains_key(&k) || f.keys().any(|p| p.starts_with(&dir)))
    }
}

#[cfg(target_arch = "wasm32")]
pub use imp::{open_web_storage, rescue_unfinished, unfinished_writes, write_now, write_rescued};

pub use imp::{
    copy, create_dir_all, exists, read, read_dir, remove_dir_all, remove_file, rename, write_synced,
};

/// The file at `path` as text.
pub fn read_to_string(path: &Path) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Writes through a temporary file next to `path`, then renames it into
/// place, so a cut-off write never leaves half a file.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp: PathBuf = dir.join(format!(".{name}.{}.tmp", tmp_tag()));
    let result = write_synced(&tmp, bytes).and_then(|()| rename(&tmp, path));
    if result.is_err() {
        let _ = remove_file(&tmp);
    }
    result
}
