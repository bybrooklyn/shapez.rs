//! A small 2D drawing API over the draw list and the atlas, close to the
//! canvas calls upstream makes (`fillText`, `drawItemCenteredClipped`,
//! `drawCachedCentered`), so ported drawing code reads like the original.

use shapez_sim::{Item, Shape};

use crate::assets::Assets;
use crate::atlas::Region;
use crate::camera::Camera;
use crate::draw::{DrawList, Rect, Rgba, Space};
use crate::text::Align;

thread_local! {
    static TEXT_LOG: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Starts keeping every string [`Canvas::text`] draws on this thread.
pub fn log_text() {
    TEXT_LOG.set(Some(Vec::new()));
}

/// The strings drawn since [`log_text`] (or the last call), still logging.
pub fn take_text_log() -> Vec<String> {
    TEXT_LOG.with_borrow_mut(|log| log.as_mut().map(std::mem::take).unwrap_or_default())
}

/// Drawing one frame.
pub struct Canvas<'a> {
    pub list: &'a mut DrawList,
    pub assets: &'a mut Assets,
    pub camera: Camera,
    /// Physical pixels per logical pixel.
    pub dpr: f32,
}

impl<'a> Canvas<'a> {
    pub fn new(list: &'a mut DrawList, assets: &'a mut Assets, camera: Camera, dpr: f32) -> Self {
        list.white = Some(assets.white());
        Canvas {
            list,
            assets,
            camera,
            dpr,
        }
    }

    /// Physical pixels per unit of `space`.
    pub fn pixels_per_unit(&self, space: Space) -> f32 {
        match space {
            Space::World => self.camera.zoom * self.dpr,
            Space::Screen => self.dpr,
        }
    }

    pub fn fill(&mut self, space: Space, rect: Rect, color: Rgba) {
        self.list.fill(space, rect, color);
    }

    pub fn sprite(&mut self, space: Space, region: &Region, rect: Rect, tint: Rgba) {
        self.list.sprite(space, region, rect, tint);
    }

    /// `backdrop-filter: blur(sigma)` over a screen rectangle.
    pub fn backdrop_blur(&mut self, rect: Rect, sigma: f32) {
        self.list.backdrop_blur(rect, sigma);
    }

    /// `backdrop-filter: blur(sigma)` over a box with rounded corners.
    pub fn backdrop_blur_rounded(&mut self, rect: Rect, sigma: f32, radius: f32) {
        self.list.backdrop_blur_rounded(rect, sigma, radius);
    }

    pub fn named(&mut self, space: Space, key: &str, rect: Rect, tint: Rgba) {
        let region = self.assets.sprite(key);
        self.list.sprite(space, &region, rect, tint);
    }

    /// [`Canvas::named_centered`] for a sprite already looked up.
    fn region_centered(
        &mut self,
        space: Space,
        region: &Region,
        x: f32,
        y: f32,
        size: f32,
        alpha: f32,
    ) {
        self.list.sprite(
            space,
            region,
            Rect::new(x - size / 2.0, y - size / 2.0, size, size),
            Rgba::WHITE.with_alpha(alpha),
        );
    }

    /// `drawCachedCentered(x, y, size)`.
    pub fn named_centered(
        &mut self,
        space: Space,
        key: &str,
        x: f32,
        y: f32,
        size: f32,
        alpha: f32,
    ) {
        self.named(
            space,
            key,
            Rect::new(x - size / 2.0, y - size / 2.0, size, size),
            Rgba::WHITE.with_alpha(alpha),
        );
    }

    /// `ShapeDefinition.drawCentered`.
    pub fn shape(
        &mut self,
        space: Space,
        shape: &Shape,
        x: f32,
        y: f32,
        diameter: f32,
        alpha: f32,
    ) {
        let px = diameter * self.pixels_per_unit(space);
        let region = self.assets.shape(shape, px);
        self.list.sprite(
            space,
            &region,
            Rect::new(x - diameter / 2.0, y - diameter / 2.0, diameter, diameter),
            Rgba::WHITE.with_alpha(alpha),
        );
    }

    /// `BaseItem.drawItemCenteredClipped`: shapes at the diameter, colors
    /// at 60% of it.
    pub fn item(&mut self, space: Space, item: &Item, x: f32, y: f32, diameter: f32, alpha: f32) {
        match item {
            Item::Shape(shape) => self.shape(space, shape, x, y, diameter, alpha),
            Item::Color(color) => {
                let region = self.assets.color(*color);
                self.region_centered(space, &region, x, y, diameter * 0.6, alpha);
            }
            Item::Boolean(value) => {
                let region = self.assets.boolean(*value);
                self.region_centered(space, &region, x, y, diameter, alpha);
            }
        }
    }

    /// `fillText(text, x, y)` with `font = (bold) {size}px GameFont`: `y`
    /// is the alphabetic baseline.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        space: Space,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        color: Rgba,
        align: Align,
    ) {
        TEXT_LOG.with_borrow_mut(|log| {
            if let Some(log) = log {
                log.push(text.to_string());
            }
        });
        let lum = crate::text::luminance_bucket([color.0[0], color.0[1], color.0[2]]);
        let ppu = self.pixels_per_unit(space);
        let snap = space == Space::Screen;
        let px = text_px(size, ppu, snap);
        // Glyphs are rasterized at `px`; scale back to units.
        let unit = size / px;
        // Where a glyph's image goes, its pen at `x` and its baseline at
        // `y`. On screen, as Skia draws upright text: the baseline on a
        // pixel row and the pen to a quarter pixel, the image (rasterized
        // at that phase) on the pixel grid. In the world, as before: the
        // image scaled with the zoom.
        let place = |x: f32, y: f32| -> (f32, f32, u8) {
            if !snap {
                return (x, y, 0);
            }
            let dx = x * ppu;
            let mut fx = dx.floor();
            let mut phase = ((dx - fx) * 4.0).round() as u8;
            if phase == 4 {
                fx += 1.0;
                phase = 0;
            }
            (fx / ppu, (y * ppu).round() / ppu, phase)
        };
        // Image pixels to units: on screen one device pixel each.
        let image_unit = if snap { 1.0 / ppu } else { unit };
        if self.assets.font.needs_layout(text) {
            let layout = self.assets.font.layout(text, px);
            let left = match align {
                Align::Left => x,
                Align::Center => x - layout.width * unit / 2.0,
                Align::Right => x - layout.width * unit,
            };
            for g in &layout.glyphs {
                let (gx, gy, phase) = place(left + g.x * unit, y - g.y * unit);
                if let Some(glyph) = self
                    .assets
                    .glyph_indexed(g.face, g.id, px, bold, lum, phase)
                {
                    let rect = Rect::new(
                        gx + glyph.left * image_unit,
                        gy - glyph.top * image_unit,
                        glyph.region.w as f32 * image_unit,
                        glyph.region.h as f32 * image_unit,
                    );
                    self.list.sprite(space, &glyph.region, rect, color);
                }
            }
            return;
        }
        let width = self.assets.font.measure(text, px, bold) * unit;
        let mut pen = match align {
            Align::Left => x,
            Align::Center => x - width / 2.0,
            Align::Right => x - width,
        };
        let mut prev = None;
        for c in text.chars() {
            if let Some(p) = prev {
                pen += self.assets.font.kern(p, c, px) * unit;
            }
            let (gx, gy, phase) = place(pen, y);
            if let Some(g) = self.assets.glyph(c, px, bold, lum, phase) {
                let rect = Rect::new(
                    gx + g.left * image_unit,
                    gy - g.top * image_unit,
                    g.region.w as f32 * image_unit,
                    g.region.h as f32 * image_unit,
                );
                self.list.sprite(space, &g.region, rect, color);
            }
            pen += self.assets.font.advance(c, px, bold) * unit;
            prev = Some(c);
        }
    }

    /// The width `text` takes.
    pub fn measure(&self, space: Space, text: &str, size: f32, bold: bool) -> f32 {
        let px = text_px(size, self.pixels_per_unit(space), space == Space::Screen);
        self.assets.font.measure(text, px, bold) * size / px
    }

    /// A filled rectangle with rounded corners (solid color), made of a
    /// center cross and four quarter circles drawn as small quads.
    pub fn rounded_rect(&mut self, space: Space, rect: Rect, radius: f32, color: Rgba) {
        self.rounded_rect_corners(space, rect, radius, [true; 4], color);
    }

    /// A filled rectangle with only some corners rounded (top left, top
    /// right, bottom right, bottom left), as `border-top-left-radius` and
    /// friends draw. No pixel is covered twice, so translucent colors blend
    /// once.
    pub fn rounded_rect_corners(
        &mut self,
        space: Space,
        rect: Rect,
        radius: f32,
        corners: [bool; 4],
        color: Rgba,
    ) {
        let r = radius.min(rect.w / 2.0).min(rect.h / 2.0);
        if r <= 0.0 || corners == [false; 4] {
            self.fill(space, rect, color);
            return;
        }
        let [tl, tr, br, bl] = corners;
        let cut = |c: bool| if c { r } else { 0.0 };
        // Middle column, then the two side strips cut where a corner is.
        self.fill(
            space,
            Rect::new(rect.x + r, rect.y, rect.w - 2.0 * r, rect.h),
            color,
        );
        let (lt, lb) = (cut(tl), cut(bl));
        self.fill(
            space,
            Rect::new(rect.x, rect.y + lt, r, rect.h - lt - lb),
            color,
        );
        let (rt, rb) = (cut(tr), cut(br));
        self.fill(
            space,
            Rect::new(rect.x + rect.w - r, rect.y + rt, r, rect.h - rt - rb),
            color,
        );
        // Corners from the round "dot" sprite, one quadrant each.
        let dot = self.assets.sprite("ui/dot");
        let half_w = dot.w / 2;
        let half_h = dot.h / 2;
        let size = self.assets.atlas.size();
        let quads = [
            (tl, dot.sub(0, 0, half_w, half_h, size), rect.x, rect.y),
            (
                tr,
                dot.sub(half_w, 0, half_w, half_h, size),
                rect.x + rect.w - r,
                rect.y,
            ),
            (
                bl,
                dot.sub(0, half_h, half_w, half_h, size),
                rect.x,
                rect.y + rect.h - r,
            ),
            (
                br,
                dot.sub(half_w, half_h, half_w, half_h, size),
                rect.x + rect.w - r,
                rect.y + rect.h - r,
            ),
        ];
        for (on, region, x, y) in quads {
            if on {
                self.list
                    .sprite(space, &region, Rect::new(x, y, r, r), color);
            }
        }
    }
}

/// What `font = "bold ..."` does on upstream's game canvas (the canvas in
/// the page that everything in the game is drawn on): nothing. A canvas in
/// the document takes `font-synthesis: none` from `body`, so the
/// regular-only GameFont stays regular there. Canvases outside the
/// document, such as the hub's offscreen texture, do embolden
/// (`tools/parity/text_probe.mjs` draws on one of those).
pub const GAME_CANVAS_BOLD: bool = false;

/// The pixel size text of `size` units is rasterized at: on screen the
/// browser's own size (to a 64th of a pixel, as the glyph cache keys it),
/// in the world a whole pixel size (it changes with every step of the
/// zoom).
fn text_px(size: f32, ppu: f32, exact: bool) -> f32 {
    if exact {
        ((size * ppu * 64.0).round() / 64.0).max(1.0)
    } else {
        (size * ppu).round().max(1.0)
    }
}
