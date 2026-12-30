//! CE's pictures, sounds and translations (kept in `assets/`), built into
//! the binary by `build.rs`, so the game needs no data files next to it
//! (the browser build fetches most of them after the start). Setting
//! `SHAPEZ_UPSTREAM` at run time reads them from that shapez CE checkout
//! instead (for trying edited art without rebuilding).

use std::borrow::Cow;
use std::path::PathBuf;

thread_local! {
    /// The fetched files that have arrived and weren't read yet.
    static FETCHED: std::cell::RefCell<std::collections::HashMap<&'static str, Vec<u8>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// Those read for the rest of the visit ([`fetched`]).
    static KEPT: std::cell::RefCell<std::collections::HashMap<&'static str, &'static [u8]>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// The fetched files asked for before they were here, to fetch next.
    static WANTED: std::cell::RefCell<Vec<&'static str>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A fetched file's bytes, kept for the rest of the visit, once they've
/// arrived; until then this asks for it ([`Resources::take_wanted`]).
pub(crate) fn fetched(rel: &str) -> Option<&'static [u8]> {
    let i = embedded::FETCHED.binary_search(&rel).ok()?;
    let name = embedded::FETCHED[i];
    if let Some(bytes) = KEPT.with_borrow(|k| k.get(name).copied()) {
        return Some(bytes);
    }
    // Leaked: they'd be in the module for good otherwise.
    let bytes: &'static [u8] = Box::leak(fetched_once(name)?.into_boxed_slice());
    KEPT.with_borrow_mut(|k| k.insert(name, bytes));
    Some(bytes)
}

/// [`fetched`], but the bytes are given away: a file wanted again is
/// fetched again, from the browser's cache.
fn fetched_once(rel: &str) -> Option<Vec<u8>> {
    if embedded::FETCHED.is_empty() {
        return None;
    }
    let bytes = FETCHED.with_borrow_mut(|f| f.remove(rel));
    if bytes.is_none() {
        Resources::want(rel);
    }
    bytes
}

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded_resources.rs"));
}

/// Where upstream's resources come from.
#[derive(Debug, Clone)]
pub enum Resources {
    /// The copy built into the binary.
    Embedded,
    /// A shapez CE checkout on disk.
    Dir(PathBuf),
}

impl Resources {
    /// `$SHAPEZ_UPSTREAM` when set, else the built-in copy.
    pub fn default_source() -> Resources {
        match std::env::var_os("SHAPEZ_UPSTREAM") {
            Some(dir) => Resources::Dir(PathBuf::from(dir)),
            None => Resources::Embedded,
        }
    }

    /// The bytes of `rel` (relative to the checkout's root, with `/`,
    /// e.g. `res/ui/icons/pin.png`), or `None` if there is no such file.
    pub fn read(&self, rel: &str) -> Option<Cow<'static, [u8]>> {
        match self {
            Resources::Embedded => embedded::FILES
                .binary_search_by(|(name, _)| (*name).cmp(rel))
                .ok()
                .map(|i| Cow::Borrowed(embedded::FILES[i].1))
                // Pictures and sounds are decoded and not read again; a
                // language's strings may be.
                .or_else(|| match rel.ends_with(".yaml") {
                    true => fetched(rel).map(Cow::Borrowed),
                    false => fetched_once(rel).map(Cow::Owned),
                }),
            Resources::Dir(dir) => std::fs::read(dir.join(rel)).ok().map(Cow::Owned),
        }
    }

    /// Lets the system take back the memory the built-in files were read
    /// into (they are pages of the program's own file, read again from it
    /// if needed), once the sprites are packed and most won't be again.
    #[cfg(target_os = "linux")]
    pub fn release_embedded() {
        // SAFETY: sysconf only reads a setting.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as usize;
        for (_, bytes) in embedded::FILES {
            // Only whole pages of the file itself: they are read-only
            // constants, so what is dropped is what the program file holds.
            let start = (bytes.as_ptr() as usize).next_multiple_of(page);
            let end = (bytes.as_ptr() as usize + bytes.len()) / page * page;
            if start < end {
                // SAFETY: the range lies within one `static` byte array,
                // which is never written; its pages are read from the
                // program's file again when next touched.
                unsafe {
                    libc::madvise(start as *mut _, end - start, libc::MADV_DONTNEED);
                }
            }
        }
    }

    /// Every built-in file name, sorted.
    pub fn embedded_names() -> impl Iterator<Item = &'static str> {
        embedded::FILES.iter().map(|(name, _)| *name)
    }

    /// The files the browser build fetches instead of building in (none
    /// elsewhere), sorted: [`Resources::read`] finds each once
    /// [`Resources::store_fetched`] has it.
    pub fn fetched_names() -> &'static [&'static str] {
        embedded::FETCHED
    }

    /// Whether `rel` is a file the browser build fetches that isn't here
    /// (it hasn't arrived, or was read already).
    pub fn is_on_its_way(rel: &str) -> bool {
        embedded::FETCHED.binary_search(&rel).is_ok()
            && FETCHED.with_borrow(|f| !f.contains_key(rel))
            && KEPT.with_borrow(|k| !k.contains_key(rel))
    }

    /// Asks for a fetched file ahead of [`Resources::read`]ing it.
    pub fn want(rel: &str) {
        if let Ok(i) = embedded::FETCHED.binary_search(&rel) {
            WANTED.with_borrow_mut(|w| {
                if !w.contains(&embedded::FETCHED[i]) {
                    w.push(embedded::FETCHED[i]);
                }
            });
        }
    }

    /// The fetched files asked for since the last call that weren't here,
    /// for the page to fetch.
    pub fn take_wanted() -> Vec<&'static str> {
        WANTED.take()
    }

    /// Hands over the bytes of a fetched file (one of
    /// [`Resources::fetched_names`]).
    pub fn store_fetched(rel: &str, bytes: Vec<u8>) {
        if let Ok(i) = embedded::FETCHED.binary_search(&rel) {
            FETCHED.with_borrow_mut(|f| f.insert(embedded::FETCHED[i], bytes));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_built_in() {
        let r = Resources::Embedded;
        assert!(r.read("res/logo.png").is_some());
        assert!(r.read("res/ui/icons/pin.png").is_some());
        assert!(
            r.read("res/ui/interactive_tutorial.noinline/1_1_extractor.gif")
                .is_some()
        );
        assert!(r.read("res/ui/nope.png").is_none());
        // Only the browser build fetches any.
        assert!(Resources::fetched_names().is_empty());
        assert!(!Resources::is_on_its_way("res/logo.png"));
        let names: Vec<_> = Resources::embedded_names().collect();
        assert!(names.windows(2).all(|w| w[0] < w[1]));
    }
}
