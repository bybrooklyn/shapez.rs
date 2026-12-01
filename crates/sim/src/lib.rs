//! `shapez-sim` — the headless, deterministic simulation core for shapez.rs.
//!
//! This crate contains no rendering, audio, windowing or platform code: it is
//! the authoritative game simulation and the save/shape data model, so it can
//! run in tests, benchmarks and differential harnesses without a GPU.
//!
//! See `docs/ARCHITECTURE.md` and `docs/PARITY.md` in the repository root for
//! how modules here map onto upstream shapez-community-edition subsystems.

pub mod color;
pub mod rng;
pub mod shape;
pub mod worldgen;

pub use color::Color;
pub use rng::Rng;
pub use shape::{Part, Shape, SubShape};
pub use worldgen::{MapResource, generate_lower_layer};
