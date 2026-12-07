//! The few file operations the savegame folder needs. On a desktop they
//! are the system's; in the browser build there are no files, so the same
//! paths are kept in the page's `localStorage` (each file deflated), and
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
    //! Files as `localStorage` entries: the key is [`PREFIX`] and the path,
    //! the value the deflated bytes, one character per byte (`localStorage`
    //! counts characters, so this is as small as a string can hold them).
    //! Folders are implied by the paths.

    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::io;
    use std::path::{Path, PathBuf};

    const PREFIX: &str = "shapez.rs:";

    thread_local! {
        static FILES: RefCell<Option<BTreeMap<String, Vec<u8>>>> = const { RefCell::new(None) };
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

    fn with<R>(f: impl FnOnce(&mut BTreeMap<String, Vec<u8>>) -> R) -> R {
        FILES.with(|files| {
            let mut files = files.borrow_mut();
            let files = files.get_or_insert_with(|| {
                let mut found = BTreeMap::new();
                if let Some(s) = storage() {
                    let n = s.length().unwrap_or(0);
                    for i in 0..n {
                        let Ok(Some(k)) = s.key(i) else { continue };
                        let Some(path) = k.strip_prefix(PREFIX) else {
                            continue;
                        };
                        if let Some(bytes) =
                            s.get_item(&k).ok().flatten().and_then(|v| from_chars(&v))
                        {
                            found.insert(path.to_owned(), bytes);
                        }
                    }
                }
                found
            });
            f(files)
        })
    }

    fn not_found(path: &str) -> io::Error {
        io::Error::new(io::ErrorKind::NotFound, format!("{path}: no such file"))
    }

    fn store(path: &str, bytes: Option<&[u8]>) -> io::Result<()> {
        let Some(s) = storage() else {
            // No storage (a private window that refuses it): kept for
            // this visit only.
            return Ok(());
        };
        let k = format!("{PREFIX}{path}");
        match bytes {
            Some(b) => s.set_item(&k, &to_chars(b)).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::StorageFull,
                    "the browser's storage for this page is full",
                )
            }),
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
