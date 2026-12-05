//! `shapez-save`: savegame files for shapez.rs, in upstream's format.
//!
//! - [`gzip`]: the compression upstream's `CompressionStream("gzip")` uses.
//! - [`file`]: a savegame file's contents and the savegame list
//!   (`savegames.bin`), with upstream's version checks.
//! - [`store`]: a savegame folder laid out like shapez CE's, with atomic
//!   writes.
//!
//! The dump inside a savegame (`World::to_dump` / `World::from_dump`) and
//! its msgpack encoding live in `shapez_sim::save`.

pub mod file;
pub mod gzip;
pub mod store;

pub use file::{FileError, SavegameData, SavegameList, SavegameMetadata};
pub use store::{SaveStore, StoreError, default_saves_dir, upstream_saves_dir};
