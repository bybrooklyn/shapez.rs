//! `shapez-sim` — the headless, deterministic simulation core for shapez.rs.
//!
//! This crate contains no rendering, audio, windowing or platform code: it is
//! the authoritative game simulation and the save/shape data model, so it can
//! run in tests, benchmarks and differential harnesses without a GPU.
//!
//! See `docs/ARCHITECTURE.md` and `docs/PARITY.md` in the repository root for
//! how modules here map onto upstream shapez-community-edition subsystems.

pub mod acceptor_anim;
pub mod analytics;
pub mod belt;
pub mod bench;
pub mod blueprint;
pub mod building;
pub mod color;
pub mod ejector;
pub mod entity;
pub mod geometry;
pub mod hub_goals;
pub mod inline_vec;
pub mod item;
pub mod item_processor;
pub mod levels;
pub mod map;
pub mod miner;
mod parallel;
pub mod puzzle;
pub mod rng;
pub mod save;
pub mod shape;
pub mod time;
pub mod tutorial;
pub mod underground;
pub mod wires;
pub mod world;
pub mod worldgen;

pub use analytics::ProductionAnalytics;
pub use belt::{BeltPath, BeltSystem, BoundAcceptor};
pub use building::{BuildingCode, MetaBuilding, Variant};
pub use color::Color;
pub use entity::{Entity, EntityId, EntityManager, PathId};
pub use geometry::{Direction, Rotation, TileRect, TileVec, Vec2};
pub use hub_goals::{HubGoals, Improvements};
pub use item::{Item, ItemType};
pub use levels::{Reward, UpgradeId};
pub use map::{BaseMap, Layer, MapChunk};
pub use puzzle::{GameMode, GameModeId, PuzzleGame};
pub use rng::Rng;
pub use shape::{Part, Shape, SubShape};
pub use world::World;
pub use worldgen::{MapResource, Patch, generate_chunk, generate_lower_layer};
