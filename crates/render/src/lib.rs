//! The shapez.rs renderer.
pub mod assets;
pub mod atlas;
pub mod bg_video;
pub mod camera;
pub mod canvas;
pub mod draw;
pub mod fallback;
pub mod format;
pub mod gpu;
pub mod hash;
pub mod image;
pub mod resources;
pub mod scene;
pub mod scene_cache;
pub mod shapes;
pub mod sprite_pack;
pub mod strings;
pub mod text;
pub mod translations;

/// The sprite shader, compiled from WESL by the build script.
pub const SPRITE_WGSL: &str = include_str!(concat!(env!("OUT_DIR"), "/sprite.wgsl"));

/// The backdrop blur and blit shaders.
pub const BACKDROP_WGSL: &str = include_str!(concat!(env!("OUT_DIR"), "/backdrop.wgsl"));
