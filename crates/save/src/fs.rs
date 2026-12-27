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
    //! after that reads come from memory and each write or delete is queued
    //! to the database (IndexedDB runs them in order). A write the browser
    //! refuses (its storage full) is reported by the next one.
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

    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::io;
    use std::path::{Path, PathBuf};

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
        static FILES: RefCell<Option<BTreeMap<String, Vec<u8>>>> = const { RefCell::new(None) };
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
    async fn db_files(db: &IdbDatabase) -> Result<Vec<(String, Vec<u8>)>, JsValue> {
        let tx = db.transaction_with_str(STORE)?;
        let store = tx.object_store(STORE)?;
        let keys = done(&store.get_all_keys()?).await?;
        let values = done(&store.get_all()?).await?;
        let keys = js_sys::Array::from(&keys);
        let values = js_sys::Array::from(&values);
        Ok(keys
            .iter()
            .zip(values.iter())
            .filter_map(|(k, v)| {
                let bytes = v.dyn_into::<js_sys::Uint8Array>().ok()?.to_vec();
                Some((k.as_string()?, bytes))
            })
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
        let mut files: BTreeMap<String, Vec<u8>> = match db_files(&db).await {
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
                        store.put_with_key(&js_sys::Uint8Array::from(&bytes[..]), &path.into())?;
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
                files.entry(path).or_insert(bytes);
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
                        Some(b) => {
                            store.put_with_key(&js_sys::Uint8Array::from(&b[..]), &path.into())?
                        }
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
                        files.insert(path, b);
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

    /// How many files have database writes still to finish.
    pub fn unfinished_writes() -> usize {
        UNFINISHED.with(|u| u.borrow().len())
    }

    /// Copies every file whose database write hasn't finished into
    /// `localStorage` (which writes at once), for the next start to put
    /// back: call it as the page goes away. Returns how many it copied.
    pub fn rescue_unfinished() -> usize {
        let Some(s) = storage() else {
            return 0;
        };
        let paths: Vec<String> = UNFINISHED.with(|u| u.borrow().keys().cloned().collect());
        let mut copied = 0;
        for path in paths {
            let value = with(|f| f.get(&path).map(|b| to_chars(b))).unwrap_or_default();
            if s.set_item(&format!("{RESCUE_PREFIX}{path}"), &value)
                .is_ok()
            {
                copied += 1;
            }
        }
        copied
    }

    fn with<R>(f: impl FnOnce(&mut BTreeMap<String, Vec<u8>>) -> R) -> R {
        FILES.with(|files| {
            let mut files = files.borrow_mut();
            let files = files.get_or_insert_with(|| local_files().into_iter().collect());
            f(files)
        })
    }

    fn not_found(path: &str) -> io::Error {
        io::Error::new(io::ErrorKind::NotFound, format!("{path}: no such file"))
    }

    fn full() -> io::Error {
        io::Error::new(
            io::ErrorKind::StorageFull,
            "the browser's storage for this page is full",
        )
    }

    /// Queues a write (or with `None` a delete) to the database; `false`
    /// if there is none.
    fn store_db(path: &str, bytes: Option<&[u8]>) -> Option<io::Result<()>> {
        DB.with(|d| {
            let d = d.borrow();
            let d = d.as_ref()?;
            let queued = (|| -> Result<(), JsValue> {
                let tx =
                    d.db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
                tx.set_onerror(Some(d.on_error.as_ref().unchecked_ref()));
                let store = tx.object_store(STORE)?;
                match bytes {
                    Some(b) => store.put_with_key(&js_sys::Uint8Array::from(b), &path.into())?,
                    None => store.delete(&path.into())?,
                };
                // Counted until it completes or aborts (an error aborts it
                // too, so each transaction ends exactly once).
                count_unfinished(path, true);
                // Handed to JavaScript, which frees them with the
                // transaction.
                let p = path.to_owned();
                let complete =
                    Closure::<dyn FnMut(web_sys::Event)>::new(move |_| count_unfinished(&p, false))
                        .into_js_value();
                let p = path.to_owned();
                let on_error = d.on_error.as_ref().clone();
                let abort = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
                    count_unfinished(&p, false);
                    let _ = on_error
                        .unchecked_ref::<js_sys::Function>()
                        .call1(&JsValue::NULL, &e);
                })
                .into_js_value();
                tx.set_oncomplete(Some(complete.unchecked_ref()));
                tx.set_onabort(Some(abort.unchecked_ref()));
                Ok(())
            })();
            Some(queued.map_err(|_| full()))
        })
    }

    fn store(path: &str, bytes: Option<&[u8]>) -> io::Result<()> {
        if let Some(refused) = REFUSED.with(|r| r.borrow_mut().take()) {
            return Err(io::Error::new(io::ErrorKind::StorageFull, refused));
        }
        if let Some(result) = store_db(path, bytes) {
            return result;
        }
        let Some(s) = storage() else {
            // No storage (a private window that refuses it): kept for
            // this visit only.
            return Ok(());
        };
        let k = format!("{LS_PREFIX}{path}");
        match bytes {
            Some(b) => s.set_item(&k, &to_chars(b)).map_err(|_| full()),
            None => s
                .remove_item(&k)
                .map_err(|_| io::Error::other("storage refused")),
        }
    }

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        let k = key(path);
        with(|f| f.get(&k).cloned()).ok_or_else(|| not_found(&k))
    }

    pub fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
        let k = key(path);
        store(&k, Some(bytes))?;
        with(|f| f.insert(k, bytes.to_vec()));
        Ok(())
    }

    pub fn create_dir_all(_: &Path) -> io::Result<()> {
        Ok(())
    }

    pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
        let bytes = read(from)?;
        write_synced(to, &bytes)?;
        remove_file(from)
    }

    pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
        let bytes = read(from)?;
        write_synced(to, &bytes)
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        let k = key(path);
        if with(|f| f.remove(&k)).is_none() {
            return Err(not_found(&k));
        }
        store(&k, None)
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
            store(&k, None)?;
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
pub use imp::{open_web_storage, rescue_unfinished, unfinished_writes};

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
