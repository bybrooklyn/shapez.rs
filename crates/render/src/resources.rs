//! CE's pictures, sounds and translations (kept in `assets/`), built into
//! the binary by `build.rs`, so the game needs no data files next to it. Setting `SHAPEZ_UPSTREAM` at run time
//! reads them from that shapez CE checkout instead (for trying edited art
//! without rebuilding).

use std::borrow::Cow;
use std::path::PathBuf;

thread_local! {
    /// The fetched files that have arrived and weren't read yet, and those
    /// asked for and on their way.
    static FETCHED: std::cell::RefCell<std::collections::HashMap<&'static str, Vec<u8>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static WANTED: std::cell::RefCell<Vec<(&'static str, Wanted)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// How far a wanted file is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Wanted {
    Asked,
    Fetching,
    /// It couldn't be had: not asked for again.
    Failed,
}

/// A fetched file's bytes, once they've arrived. They are given out once
/// (pictures are decoded and packed, not read again and again): a file
/// wanted later is fetched again, from the browser's cache. Until it is
/// here it's put down as wanted.
fn fetched(rel: &str) -> Option<Vec<u8>> {
    let i = embedded::FETCHED.binary_search(&rel).ok()?;
    let name = embedded::FETCHED[i];
    if let Some(bytes) = FETCHED.with_borrow_mut(|f| f.remove(name)) {
        return Some(bytes);
    }
    WANTED.with_borrow_mut(|w| {
        if !w.iter().any(|(n, _)| *n == name) {
            w.push((name, Wanted::Asked));
        }
    });
    None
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
                .or_else(|| fetched(rel).map(Cow::Owned)),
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
    /// elsewhere), sorted. [`Resources::read`] finds one once
    /// [`Resources::store_fetched`] has it.
    pub fn fetched_names() -> &'static [&'static str] {
        embedded::FETCHED
    }

    /// The files [`Resources::read`] was asked for since the last call and
    /// didn't have, to be fetched.
    pub fn take_wanted() -> Vec<&'static str> {
        WANTED.with_borrow_mut(|w| {
            let asked = w.iter_mut().filter(|(_, how)| *how == Wanted::Asked);
            asked
                .map(|(name, how)| {
                    *how = Wanted::Fetching;
                    *name
                })
                .collect()
        })
    }

    /// Hands over the bytes of a wanted file, or that it can't be had.
    pub fn store_fetched(rel: &'static str, bytes: Option<Vec<u8>>) {
        WANTED.with_borrow_mut(|w| match &bytes {
            Some(_) => w.retain(|(name, _)| *name != rel),
            None => w
                .iter_mut()
                .filter(|(name, _)| *name == rel)
                .for_each(|(_, how)| *how = Wanted::Failed),
        });
        if let Some(bytes) = bytes {
            FETCHED.with_borrow_mut(|f| f.insert(rel, bytes));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_built_in() {
        let r = Resources::Embedded;
        assert!(r.read("res_raw/sprites/buildings/hub.png").is_some());
        assert!(r.read("res/ui/icons/pin.png").is_some());
        assert!(
            r.read("res/ui/interactive_tutorial.noinline/1_1_extractor.gif")
                .is_some()
        );
        assert!(r.read("res/ui/nope.png").is_none());
        // Only the browser build fetches any.
        assert!(Resources::fetched_names().is_empty());
        let names: Vec<_> = Resources::embedded_names().collect();
        assert!(names.windows(2).all(|w| w[0] < w[1]));
    }
}
