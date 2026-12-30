//! `shapez-save`: savegame files for shapez.rs, in upstream's format.
//!
//! - [`gzip`]: the compression upstream's `CompressionStream("gzip")` uses.
//! - [`file`]: a savegame file's contents and the savegame list
//!   (`savegames.bin`), with upstream's version checks.
//! - [`store`]: a savegame folder laid out like shapez CE's, with atomic
//!   writes.
//! - [`fs`]: the file operations, kept in `localStorage` in the browser.
//! - [`settings`]: the application settings (`app_settings.bin`).
//!
//! The dump inside a savegame (`World::to_dump` / `World::from_dump`) and
//! its msgpack encoding live in `shapez_sim::save`.

pub mod file;
pub mod fs;
pub mod gzip;
pub mod packed;
pub mod settings;
pub mod store;
pub mod text;

pub use file::{FileError, SavegameData, SavegameList, SavegameMetadata};
pub use settings::{AppSettings, SettingValue};
pub use store::{Loaded, SaveStore, StoreError, default_saves_dir, upstream_saves_dir};
