//! `hud/parts/screenshot_exporter.js` (F3, `exportScreenshot`): after a
//! warning, the whole base drawn small (at most 128 px per chunk, less
//! when it spans more than 128 chunks) into one image, downloaded as
//! `base.png`. The game builds the draw list; the window renders it.

use std::path::PathBuf;

use shapez_render::assets::Assets;
use shapez_render::camera::Camera;
use shapez_render::canvas::Canvas;
use shapez_render::draw::DrawList;
use shapez_render::image::Image;
use shapez_render::scene::Scene;
use shapez_sim::World;
use shapez_sim::map::CHUNK_SIZE;

/// `globalConfig.mapChunkWorldSize`: a chunk in world pixels.
const CHUNK_WORLD_SIZE: f32 = CHUNK_SIZE as f32 * 32.0;

/// A base to render: its draw list, the camera over it and the image size.
pub struct Export {
    pub list: DrawList,
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
}

/// `doExport`'s extents: the chunks every building touches (and the
/// origin's), the pixels per chunk, and the camera that shows them.
pub fn plan(world: &World) -> (Camera, u32, u32) {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (0, 0, 0, 0);
    for e in world.entities.iter() {
        let b = e.static_map.tile_space_bounds();
        min_x = min_x.min(b.x);
        min_y = min_y.min(b.y);
        max_x = max_x.max(b.x + b.w);
        max_y = max_y.max(b.y + b.h);
    }
    let floor = |v: i32| (v as f64 / CHUNK_SIZE as f64).floor() as i32;
    let ceil = |v: i32| (v as f64 / CHUNK_SIZE as f64).ceil() as i32;
    let (min_cx, min_cy) = (floor(min_x), floor(min_y));
    let (dx, dy) = (ceil(max_x) - min_cx, ceil(max_y) - min_cy);
    let max_dimensions = dx.max(dy);
    let mut chunk_px = 128;
    if max_dimensions > 128 {
        chunk_px = ((128.0 * (128.0 / max_dimensions as f64)).floor() as i32).max(1);
    }
    let scale = chunk_px as f32 / CHUNK_WORLD_SIZE;
    let (width, height) = ((dx * chunk_px) as u32, (dy * chunk_px) as u32);
    let left = min_cx as f32 * CHUNK_WORLD_SIZE;
    let top = min_cy as f32 * CHUNK_WORLD_SIZE;
    let camera = Camera {
        center: [
            left + dx as f32 * CHUNK_WORLD_SIZE / 2.0,
            top + dy as f32 * CHUNK_WORLD_SIZE / 2.0,
        ],
        zoom: scale,
        viewport: [width as f32, height as f32],
    };
    (camera, width.max(1), height.max(1))
}

/// Draws the base for [`plan`]'s camera: `drawBackground` and
/// `drawForeground`.
pub fn build(scene: &Scene, world: &World, assets: &mut Assets, realtime: f64) -> Export {
    let (camera, width, height) = plan(world);
    let mut list = DrawList::default();
    let mut canvas = Canvas::new(&mut list, assets, camera, 1.0);
    scene.draw_export(&mut canvas, world, realtime);
    Export {
        list,
        camera,
        width,
        height,
    }
}

/// `link.download = "base.png"; link.click()`: into the downloads folder,
/// named as a browser names a second download (`base (1).png`).
pub fn save(image: &Image) -> Result<PathBuf, String> {
    let dir = shapez_save::store::downloads_dir().ok_or("no downloads folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = shapez_save::store::unique_download_path(&dir, "base.png");
    std::fs::write(&path, image.to_png()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shapez_sim::building::{MetaBuilding, Variant};
    use shapez_sim::{Rotation, TileVec};

    #[test]
    fn a_fresh_base_is_the_hubs_chunks() {
        let world = World::new_game(1234, 60.0, Default::default());
        let (camera, w, h) = plan(&world);
        // The hub spans tiles -2..2: chunks -1..1, 128 px each.
        assert_eq!((w, h), (256, 256));
        assert_eq!(camera.center, [0.0, 0.0]);
        assert_eq!(camera.zoom, 0.25);
    }

    #[test]
    fn a_wide_base_shrinks_its_chunks() {
        let mut world = World::new_game(1234, 60.0, Default::default());
        world
            .place_building_like_player(
                MetaBuilding::Belt,
                TileVec::new(16 * 200, 0),
                Rotation::R0,
                Variant::Default,
            )
            .expect("a belt far away");
        let (camera, w, h) = plan(&world);
        // Chunks -1..201: 202 wide, floor(128 * 128 / 202) = 81 px each.
        assert_eq!((w, h), (202 * 81, 2 * 81));
        assert_eq!(camera.zoom, 81.0 / 512.0);
    }
}
