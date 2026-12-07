//! CE's pictures, sounds and translations (kept in `assets/`), built into
//! the binary by `build.rs`, so the game needs no data files next to it. Setting `SHAPEZ_UPSTREAM` at run time
//! reads them from that shapez CE checkout instead (for trying edited art
//! without rebuilding).

use std::borrow::Cow;
use std::path::PathBuf;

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
                .map(|i| Cow::Borrowed(embedded::FILES[i].1)),
            Resources::Dir(dir) => std::fs::read(dir.join(rel)).ok().map(Cow::Owned),
        }
    }

    /// Every built-in file name, sorted.
    pub fn embedded_names() -> impl Iterator<Item = &'static str> {
        embedded::FILES.iter().map(|(name, _)| *name)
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
        let names: Vec<_> = Resources::embedded_names().collect();
        assert!(names.windows(2).all(|w| w[0] < w[1]));
    }
}
