//! `HUDLayerPreview` (`hud/parts/layer_preview.js`): while a building that
//! shows it (`getShowWiresLayerPreview`: filter, display, item producer,
//! reader, lever) is being placed on the regular layer, the wires under
//! the mouse show through a round window at 30%.
//!
//! Upstream draws the wires' silhouettes into an offscreen canvas and masks
//! it with `sprites/wires/wires_preview.png` (`destination-in`); this
//! rasterizes the same canvas on the CPU (rectangles with area coverage,
//! the mask scaled bilinearly) and draws it as one sprite.

use std::hash::{DefaultHasher, Hash, Hasher};

use shapez_render::camera::{Camera, TILE_SIZE};
use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba, Space};
use shapez_render::image::Image;
use shapez_render::scene::{Theme, wires_overview_tile};
use shapez_sim::World;
use shapez_sim::building::MetaBuilding;
use shapez_sim::map::Layer;

/// `getShowWiresLayerPreview()`.
pub fn shows_preview(meta: MetaBuilding) -> bool {
    matches!(
        meta,
        MetaBuilding::Filter | MetaBuilding::Display | MetaBuilding::Reader | MetaBuilding::Lever
    )
}

/// `previewSize`: 80% of the smaller side, at most 1024.
fn preview_size(viewport: [f32; 2]) -> u32 {
    (1024f32).min(viewport[0].min(viewport[1]) * 0.8).round() as u32
}

/// The canvas `prepareCanvasForPreview` fills, before it is drawn.
struct Window {
    size: u32,
    zoom: f32,
    start: (f32, f32),
    start_tile: (i32, i32),
    tiles: i32,
}

impl Window {
    fn new(world_pos: (f32, f32), camera: &Camera) -> Window {
        let size = preview_size(camera.viewport);
        let scale = 1.0 / camera.zoom;
        let dimensions = scale * size as f32;
        let start = (
            world_pos.0 - dimensions / 2.0,
            world_pos.1 - dimensions / 2.0,
        );
        Window {
            size,
            zoom: camera.zoom,
            start,
            start_tile: (
                (start.0 / TILE_SIZE).floor() as i32,
                (start.1 / TILE_SIZE).floor() as i32,
            ),
            tiles: (dimensions / TILE_SIZE).ceil() as i32,
        }
    }

    /// The wires-layer tiles the window covers, with their tile offsets.
    fn contents<'w>(
        &self,
        world: &'w World,
    ) -> impl Iterator<Item = (i32, i32, &'w shapez_sim::Entity)> + 'w {
        let (sx, sy) = self.start_tile;
        let n = self.tiles;
        (0..n).flat_map(move |dx| {
            (0..n).filter_map(move |dy| {
                let id = world.map.layer_content_xy(sx + dx, sy + dy, Layer::Wires)?;
                Some((dx, dy, world.entities.get(id)?))
            })
        })
    }

    fn version(&self, world: &World, theme: &Theme) -> u64 {
        let mut h = DefaultHasher::new();
        self.size.hash(&mut h);
        self.zoom.to_bits().hash(&mut h);
        self.start.0.to_bits().hash(&mut h);
        self.start.1.to_bits().hash(&mut h);
        for c in theme.wires_preview.0 {
            c.to_bits().hash(&mut h);
        }
        for (dx, dy, e) in self.contents(world) {
            (dx, dy, e.static_map.code.0).hash(&mut h);
            e.static_map.rotation.degrees().hash(&mut h);
            e.wire().as_ref().map(|w| w.wire_type.name()).hash(&mut h);
        }
        h.finish()
    }

    fn rasterize(&self, world: &World, theme: &Theme, mask: &Image) -> Image {
        let size = self.size as usize;
        // Premultiplied RGBA, 0..1.
        let [r, g, b, a] = theme.wires_preview.0;
        let mut px = vec![[r * a, g * a, b * a, a]; size * size];
        // `scale(1 / scale)` then `translate(startTile * tileSize - start)`.
        let ox = self.start_tile.0 as f32 * TILE_SIZE - self.start.0;
        let oy = self.start_tile.1 as f32 * TILE_SIZE - self.start.1;
        for (dx, dy, entity) in self.contents(world) {
            let (rects, color) = wires_overview_tile(theme, entity);
            let rgb = [
                ((color >> 16) & 0xff) as f32 / 255.0,
                ((color >> 8) & 0xff) as f32 / 255.0,
                (color & 0xff) as f32 / 255.0,
            ];
            for [x, y, w, h] in rects {
                let x0 = (ox + (dx as f32 + x) * TILE_SIZE) * self.zoom;
                let y0 = (oy + (dy as f32 + y) * TILE_SIZE) * self.zoom;
                fill(
                    &mut px,
                    size,
                    [
                        x0,
                        y0,
                        x0 + w * TILE_SIZE * self.zoom,
                        y0 + h * TILE_SIZE * self.zoom,
                    ],
                    rgb,
                );
            }
        }
        // `destination-in` with the mask drawn over the whole canvas.
        let mut image = Image::new(self.size, self.size);
        for y in 0..size {
            for x in 0..size {
                let m = sample_alpha(
                    mask,
                    (x as f32 + 0.5) / size as f32,
                    (y as f32 + 0.5) / size as f32,
                );
                let p = px[y * size + x];
                let i = (y * size + x) * 4;
                for c in 0..4 {
                    image.data[i + c] = (p[c] * m * 255.0).round() as u8;
                }
            }
        }
        image
    }
}

/// `fillRect` with an opaque color, antialiased by area coverage.
fn fill(px: &mut [[f32; 4]], size: usize, [x0, y0, x1, y1]: [f32; 4], rgb: [f32; 3]) {
    let clamp = |v: f32| v.clamp(0.0, size as f32);
    let (x0, y0, x1, y1) = (clamp(x0), clamp(y0), clamp(x1), clamp(y1));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for iy in y0.floor() as usize..(y1.ceil() as usize).min(size) {
        let cy = (y1.min(iy as f32 + 1.0) - y0.max(iy as f32)).max(0.0);
        for ix in x0.floor() as usize..(x1.ceil() as usize).min(size) {
            let cx = (x1.min(ix as f32 + 1.0) - x0.max(ix as f32)).max(0.0);
            let cov = cx * cy;
            let p = &mut px[iy * size + ix];
            for c in 0..3 {
                p[c] = rgb[c] * cov + p[c] * (1.0 - cov);
            }
            p[3] = cov + p[3] * (1.0 - cov);
        }
    }
}

/// The mask's alpha at `(u, v)` (0..1 across it), bilinear like a smoothed
/// `drawImage`.
fn sample_alpha(mask: &Image, u: f32, v: f32) -> f32 {
    let (w, h) = (mask.width as f32, mask.height as f32);
    let fx = (u * w - 0.5).clamp(0.0, w - 1.0);
    let fy = (v * h - 0.5).clamp(0.0, h - 1.0);
    let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(mask.width - 1), (y0 + 1).min(mask.height - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let at = |x: u32, y: u32| mask.data[((y * mask.width + x) * 4 + 3) as usize] as f32 / 255.0;
    let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
    let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
    top * (1.0 - ty) + bottom * ty
}

/// `renderPreview(parameters, worldPos, 1 / zoomLevel)` at the mouse.
pub fn draw(
    canvas: &mut Canvas,
    world: &World,
    camera: &Camera,
    theme: &Theme,
    mouse: Option<[f32; 2]>,
) {
    if world.current_layer != Layer::Regular {
        return;
    }
    let Some([mx, my]) = mouse else {
        return;
    };
    let pos = camera.screen_to_world(mx, my);
    let window = Window::new(pos, camera);
    if window.size == 0 {
        return;
    }
    let version = window.version(world, theme);
    let mask = canvas.assets.wires_preview_mask.clone();
    let region = canvas.assets.versioned("hud/layer_preview", version, || {
        window.rasterize(world, theme, &mask)
    });
    let dimensions = window.size as f32 / camera.zoom;
    canvas.list.sprite(
        Space::World,
        &region,
        Rect::new(
            pos.0 - dimensions / 2.0,
            pos.1 - dimensions / 2.0,
            dimensions,
            dimensions,
        ),
        Rgba::WHITE.with_alpha(0.3),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_fill_blends_partial_pixels() {
        let mut px = vec![[0.0; 4]; 4];
        fill(&mut px, 2, [0.5, 0.0, 2.0, 1.0], [1.0, 0.0, 0.0]);
        assert_eq!(px[0], [0.5, 0.0, 0.0, 0.5]);
        assert_eq!(px[1], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(px[2], [0.0; 4]);
    }

    #[test]
    fn preview_is_80_percent_of_the_smaller_side_up_to_1024() {
        assert_eq!(preview_size([1600.0, 900.0]), 720);
        assert_eq!(preview_size([3000.0, 2000.0]), 1024);
    }
}
