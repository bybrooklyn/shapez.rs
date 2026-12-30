//! CE's pictures, sounds and translations (kept in `assets/`), built into
//! the binary by `build.rs`, so the game needs no data files next to it
//! (the browser build fetches most of them after the start). Setting
//! `SHAPEZ_UPSTREAM` at run time reads them from that shapez CE checkout
//! instead (for trying edited art without rebuilding).

use std::borrow::Cow;
use std::path::PathBuf;

thread_local! {
    /// The fetched files that have arrived.
    static FETCHED: std::cell::RefCell<std::collections::HashMap<&'static str, &'static [u8]>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// The fetched files asked for before they were here, to fetch next.
    static WANTED: std::cell::RefCell<Vec<&'static str>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A fetched file's bytes, once they've arrived; until then this asks for
/// it ([`Resources::take_wanted`]).
pub(crate) fn fetched(rel: &str) -> Option<&'static [u8]> {
    if embedded::FETCHED.is_empty() {
        return None;
    }
    let bytes = FETCHED.with_borrow(|f| f.get(rel).copied());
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
                .or_else(|| fetched(rel).map(Cow::Borrowed)),
            Resources::Dir(dir) => std::fs::read(dir.join(rel)).ok().map(Cow::Owned),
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

    /// Whether `rel` is a file the browser build fetches that hasn't
    /// arrived.
    pub fn is_on_its_way(rel: &str) -> bool {
        embedded::FETCHED.binary_search(&rel).is_ok()
            && FETCHED.with_borrow(|f| !f.contains_key(rel))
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

    /// Keeps the bytes of a fetched file (one of
    /// [`Resources::fetched_names`]) for the rest of the visit.
    pub fn store_fetched(rel: &str, bytes: Vec<u8>) {
        let Ok(i) = embedded::FETCHED.binary_search(&rel) else {
            return;
        };
        FETCHED.with_borrow_mut(|f| {
            // Leaked: they'd be in the module for good otherwise.
            f.entry(embedded::FETCHED[i])
                .or_insert_with(|| Box::leak(bytes.into_boxed_slice()));
        });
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
