//! Savegames: upstream's format (version 1010), bit for bit.
//!
//! A savegame file is `gzip(msgpack({ version, dump, lastUpdate, mods }))`.
//! This module holds the parts that need the simulation:
//!
//! - [`value`]: the plain data a dump is made of (JavaScript values, with
//!   JavaScript's object key order),
//! - [`msgpack`]: the encoding upstream uses (`@msgpack/msgpack`), byte for
//!   byte,
//! - [`compact`]: the same game as blocks of bytes, what shapez.rs's own
//!   save files hold,
//! - `dump`: [`World::to_dump`](crate::World::to_dump) and
//!   [`World::from_dump`](crate::World::from_dump),
//! - `repair`: [`World::from_dump_repairing`](crate::World::from_dump_repairing),
//!   which fixes what `from_dump` refuses and says what it changed.
//!
//! Files, compression and the savegame list live in the `shapez-save`
//! crate, which needs no simulation.

pub mod compact;
mod dump;
pub mod json;
pub mod msgpack;
mod repair;
pub mod value;

pub use dump::{Camera, LoadError, MAX_COORDINATE, SaveExtras, Waypoint, item_value, round4};
pub use value::{Object, Value};

/// `SavegameInterface_V1010.getVersion()`: the savegame version this port
/// reads and writes.
pub const SAVEGAME_VERSION: u32 = 1010;
