//! Draw lists: what a frame draws, as sprite instances in draw order.

use crate::atlas::Region;

/// Which transform an instance uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Space {
    /// World pixels (32 per tile), moved by the camera.
    World = 0,
    /// Logical screen pixels, for the HUD.
    Screen = 1,
}

/// One sprite: the GPU instance layout of `sprite.wesl`.
/// Instance flag: sample the atlas with nearest filtering.
pub const NEAREST: u32 = 2;
/// Instance flag: invert the colors, as CSS `filter: invert(1)` does.
pub const INVERT: u32 = 4;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub center: [f32; 2],
    pub half_size: [f32; 2],
    pub rotation: [f32; 2],
    pub uv: [f32; 4],
    pub color: [f32; 4],
    /// Bit 0: [`Space`]. Bit 1: [`NEAREST`] sampling. Bit 2: [`INVERT`].
    pub flags: u32,
}

impl Instance {
    /// A sprite filling `rect`.
    pub fn sprite(space: Space, region: &Region, rect: Rect, tint: Rgba) -> Instance {
        let (cx, cy) = rect.center();
        Instance {
            center: [cx, cy],
            half_size: [rect.w / 2.0, rect.h / 2.0],
            rotation: [1.0, 0.0],
            uv: region.uv,
            color: tint.premultiplied(),
            flags: space as u32,
        }
    }

    /// A sprite filling `rect`, rotated by `angle` radians about
    /// `(pivot_x, pivot_y)`.
    pub fn sprite_rotated(
        space: Space,
        region: &Region,
        rect: Rect,
        pivot: (f32, f32),
        angle: f32,
        tint: Rgba,
    ) -> Instance {
        let (s, c) = angle.sin_cos();
        let (cx, cy) = rect.center();
        let (dx, dy) = (cx - pivot.0, cy - pivot.1);
        Instance {
            center: [pivot.0 + dx * c - dy * s, pivot.1 + dx * s + dy * c],
            half_size: [rect.w / 2.0, rect.h / 2.0],
            rotation: [c, s],
            uv: region.uv,
            color: tint.premultiplied(),
            flags: space as u32,
        }
    }
}

/// A straight (not premultiplied) RGBA color, 0..1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba(pub [f32; 4]);

impl Rgba {
    pub const WHITE: Rgba = Rgba([1.0, 1.0, 1.0, 1.0]);
    pub const BLACK: Rgba = Rgba([0.0, 0.0, 0.0, 1.0]);

    /// `#rrggbb`.
    pub const fn hex(rgb: u32) -> Rgba {
        Rgba([
            ((rgb >> 16) & 0xff) as f32 / 255.0,
            ((rgb >> 8) & 0xff) as f32 / 255.0,
            (rgb & 0xff) as f32 / 255.0,
            1.0,
        ])
    }

    /// `rgba(r, g, b, a)` with 0..255 channels.
    pub const fn from_rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
        Rgba([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a])
    }

    pub const fn with_alpha(self, a: f32) -> Rgba {
        Rgba([self.0[0], self.0[1], self.0[2], self.0[3] * a])
    }

    /// Premultiplied, for the shader.
    pub fn premultiplied(self) -> [f32; 4] {
        let [r, g, b, a] = self.0;
        [r * a, g * a, b * a, a]
    }
}

/// An axis-aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
}

/// The instances of one frame, in draw order.
#[derive(Debug, Clone, Default)]
pub struct DrawList {
    pub instances: Vec<Instance>,
    /// A white texel in the atlas, for solid fills.
    pub white: Option<Region>,
    /// CSS `backdrop-filter: blur()`s, in order: before the instance at
    /// `at` is drawn, what lies under `rect` is blurred.
    pub backdrop_blurs: Vec<BackdropBlur>,
    /// CSS `overflow: hidden` / `scroll`: screen-space sprites are cut to
    /// this rectangle (logical pixels), their texture coordinates with them.
    pub clip: Option<Rect>,
}

/// A blur of everything drawn so far under a screen rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackdropBlur {
    /// The index of the first instance drawn over the blur.
    pub at: usize,
    /// Logical screen pixels.
    pub rect: Rect,
    /// The standard deviation, in logical pixels.
    pub sigma: f32,
    /// The corners' radius, in logical pixels: the blur is cut to `rect`
    /// rounded by this much (antialiased), like `backdrop-filter` on a box
    /// with `border-radius`.
    pub radius: f32,
    /// Instead of a blur: canvas `globalCompositeOperation = "overlay"`
    /// filling `rect` with this color, its alpha as `globalAlpha`.
    pub overlay: Option<Rgba>,
}

impl DrawList {
    pub fn clear(&mut self) {
        self.instances.clear();
        self.backdrop_blurs.clear();
        self.clip = None;
    }

    /// `backdrop-filter: blur(sigma)` on `rect` (logical screen pixels):
    /// what was drawn so far is blurred there.
    pub fn backdrop_blur(&mut self, rect: Rect, sigma: f32) {
        self.backdrop_blur_rounded(rect, sigma, 0.0);
    }

    /// [`DrawList::backdrop_blur`] cut to `rect` with its corners rounded
    /// by `radius` (logical pixels).
    pub fn backdrop_blur_rounded(&mut self, rect: Rect, sigma: f32, radius: f32) {
        self.backdrop_blurs.push(BackdropBlur {
            at: self.instances.len(),
            rect,
            sigma,
            radius,
            overlay: None,
        });
    }

    /// `globalCompositeOperation = "overlay"` and `fillRect(rect)` with
    /// `color` at `color`'s alpha (`globalAlpha`), over what was drawn so
    /// far. `rect` is in logical screen pixels.
    pub fn backdrop_overlay(&mut self, rect: Rect, color: Rgba) {
        self.backdrop_blurs.push(BackdropBlur {
            at: self.instances.len(),
            rect,
            sigma: 0.0,
            radius: 0.0,
            overlay: Some(color),
        });
    }

    pub fn len(&self) -> usize {
        self.instances.len()
    }

    /// CSS `filter: invert(1)` on an element: inverts the colors of every
    /// instance drawn since `start` (from [`DrawList::len`]).
    pub fn invert_from(&mut self, start: usize) {
        for instance in &mut self.instances[start..] {
            instance.flags |= INVERT;
        }
    }

    /// CSS `opacity` on an element, per instance: multiplies the alpha of
    /// every instance drawn since `start`.
    pub fn fade_from(&mut self, start: usize, opacity: f32) {
        if opacity >= 1.0 {
            return;
        }
        for instance in &mut self.instances[start..] {
            instance.color[3] *= opacity;
        }
    }

    /// CSS `transform: translate()` on an element: moves every instance
    /// drawn since `start`.
    pub fn translate_from(&mut self, start: usize, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        for instance in &mut self.instances[start..] {
            instance.center[0] += dx;
            instance.center[1] += dy;
        }
    }

    /// CSS `transform: scale(k)` about `(cx, cy)`: grows or shrinks every
    /// instance drawn since `start`.
    pub fn scale_from(&mut self, start: usize, cx: f32, cy: f32, k: f32) {
        if k == 1.0 {
            return;
        }
        for inst in &mut self.instances[start..] {
            inst.center = [
                cx + (inst.center[0] - cx) * k,
                cy + (inst.center[1] - cy) * k,
            ];
            inst.half_size = [inst.half_size[0] * k, inst.half_size[1] * k];
        }
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Turns everything drawn since `start` by `angle` radians about
    /// `pivot` (a canvas `rotate()` around a block of drawing).
    pub fn rotate_from(&mut self, start: usize, pivot: (f32, f32), angle: f32) {
        let (s, c) = angle.sin_cos();
        for inst in &mut self.instances[start..] {
            let (dx, dy) = (inst.center[0] - pivot.0, inst.center[1] - pivot.1);
            inst.center = [pivot.0 + dx * c - dy * s, pivot.1 + dx * s + dy * c];
            let [rc, rs] = inst.rotation;
            inst.rotation = [rc * c - rs * s, rs * c + rc * s];
        }
    }

    /// A sprite filling `rect`, rotated by `angle` radians about
    /// `(pivot_x, pivot_y)`.
    #[allow(clippy::too_many_arguments)]
    pub fn sprite_rotated(
        &mut self,
        space: Space,
        region: &Region,
        rect: Rect,
        pivot: (f32, f32),
        angle: f32,
        tint: Rgba,
    ) {
        self.instances.push(Instance::sprite_rotated(
            space, region, rect, pivot, angle, tint,
        ));
    }

    /// A sprite filling `rect`.
    pub fn sprite(&mut self, space: Space, region: &Region, rect: Rect, tint: Rgba) {
        let mut rect = rect;
        let mut uv = region.uv;
        if space == Space::Screen
            && let Some(clip) = self.clip
        {
            let x0 = rect.x.max(clip.x);
            let y0 = rect.y.max(clip.y);
            let x1 = (rect.x + rect.w).min(clip.x + clip.w);
            let y1 = (rect.y + rect.h).min(clip.y + clip.h);
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            let du = (uv[2] - uv[0]) / rect.w;
            let dv = (uv[3] - uv[1]) / rect.h;
            uv = [
                uv[0] + (x0 - rect.x) * du,
                uv[1] + (y0 - rect.y) * dv,
                uv[0] + (x1 - rect.x) * du,
                uv[1] + (y1 - rect.y) * dv,
            ];
            rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
        }
        let (cx, cy) = rect.center();
        self.instances.push(Instance {
            center: [cx, cy],
            half_size: [rect.w / 2.0, rect.h / 2.0],
            rotation: [1.0, 0.0],
            uv,
            color: tint.premultiplied(),
            flags: space as u32,
        });
    }

    /// A sprite filling `rect`, sampled without smoothing
    /// (`imageSmoothingEnabled = false`).
    pub fn sprite_crisp(&mut self, space: Space, region: &Region, rect: Rect, tint: Rgba) {
        self.sprite(space, region, rect, tint);
        if let Some(last) = self.instances.last_mut() {
            last.flags |= NEAREST;
        }
    }

    /// A solid rectangle turned by `angle` (radians, clockwise on screen)
    /// about its center: CSS `transform: rotate()`.
    pub fn fill_rotated(&mut self, space: Space, rect: Rect, angle: f32, color: Rgba) {
        let white = self.white.expect("draw list has no white texel");
        self.sprite_rotated(space, &white, rect, rect.center(), angle, color);
    }

    /// A solid rectangle.
    pub fn fill(&mut self, space: Space, rect: Rect, color: Rgba) {
        let white = self.white.expect("draw list has no white texel");
        self.sprite(space, &white, rect, color);
    }
}
