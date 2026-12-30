//! Game graphics: upstream's sprites packed into the atlas, plus shape
//! items and glyphs added to it as they are first drawn.
//!
//! Sprites come from upstream's `res_raw/sprites` and `res/ui` (GPL-3.0
//! like this project). They're drawn at 192 pixels per tile upstream and
//! packed here at half that, with mipmaps; the binary holds them shrunk
//! already ([`crate::sprite_pack`]).

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use shapez_sim::{Color, Shape};

use crate::atlas::{Atlas, Region};
use crate::bg_video::BgVideo;
use crate::hash::FastMap;
use crate::image::{Animation, GifFrame, GifReader, Image, ImageError};
use crate::resources::Resources;
use crate::shapes::{ItemTheme, rasterize_shape_themed};
use crate::sprite_pack::Sprite;
use crate::text::Font;

/// Atlas size and mip levels.
pub const ATLAS_SIZE: u32 = 4096;
pub const ATLAS_MIPS: u32 = 4;

/// Atlas pixels per tile for building sprites.
pub const SPRITE_TILE_PX: u32 = 96;

/// Belt animation frames (`BELT_ANIM_COUNT`).
pub const BELT_ANIM_COUNT: usize = 14;

/// Building sprites (`sprites/buildings/*.png`) the ported buildings use.
pub const BUILDING_SPRITES: &[&str] = &[
    "analyzer",
    "balancer",
    "balancer-merger",
    "balancer-merger-inverse",
    "balancer-splitter",
    "balancer-splitter-inverse",
    "belt_left",
    "belt_right",
    "belt_top",
    "block",
    "comparator",
    "constant_producer",
    "constant_signal",
    "cutter",
    "cutter-quad",
    "display",
    "filter",
    "goal_acceptor",
    "hub",
    "item_producer",
    "lever",
    "logic_gate",
    "logic_gate-not",
    "logic_gate-or",
    "logic_gate-xor",
    "miner",
    "miner-chainable",
    "mixer",
    "painter",
    "painter-double",
    "painter-mirrored",
    "painter-quad",
    "reader",
    "rotator",
    "rotator-ccw",
    "rotator-rotate180",
    "stacker",
    "storage",
    "transistor",
    "transistor-mirrored",
    "trash",
    "underground_belt_entry",
    "underground_belt_entry-tier2",
    "underground_belt_exit",
    "underground_belt_exit-tier2",
    "virtual_processor",
    "virtual_processor-painter",
    "virtual_processor-rotator",
    "virtual_processor-stacker",
    "virtual_processor-unstacker",
    "wire_tunnel",
];

/// `sprites/misc/*.png` used here.
pub const MISC_SPRITES: &[&str] = &[
    "hub_direction_indicator",
    "processor_disabled",
    "processor_disconnected",
    "reader_overlay",
    "slot_bad_arrow",
    "slot_good_arrow",
    "storage_overlay",
    "waypoint",
];

/// `res/ui/building_icons/*.png` for the toolbar.
pub const BUILDING_ICONS: &[&str] = &[
    "belt",
    "balancer",
    "underground_belt",
    "miner",
    "cutter",
    "rotator",
    "stacker",
    "mixer",
    "painter",
    "trash",
    "storage",
    "reader",
    "lever",
    "filter",
    "display",
    "wire",
    "wire_tunnel",
    "constant_signal",
    "logic_gate",
    "virtual_processor",
    "analyzer",
    "comparator",
    "transistor",
    // The puzzle modes' and the sandbox's.
    "constant_producer",
    "goal_acceptor",
    "block",
    "item_producer",
];

/// `sprites/wires/*.png` drawn at a tile's size (192 px upstream), packed
/// at [`SPRITE_TILE_PX`].
pub const WIRE_TILE_SPRITES: &[&str] = &[
    "lever_on",
    "logical_acceptor",
    "logical_ejector",
    "sets/conflict_cross",
    "sets/conflict_forward",
    "sets/conflict_split",
    "sets/conflict_turn",
    "sets/first_cross",
    "sets/first_forward",
    "sets/first_split",
    "sets/first_turn",
    "sets/second_cross",
    "sets/second_forward",
    "sets/second_split",
    "sets/second_turn",
];

/// Smaller `sprites/wires/*.png`, packed as they are.
pub const WIRE_SMALL_SPRITES: &[&str] = &[
    "boolean_false",
    "boolean_true",
    "display/blue",
    "display/cyan",
    "display/green",
    "display/purple",
    "display/red",
    "display/white",
    "display/yellow",
    "network_conflict",
    "network_empty",
    "overlay_tile",
    "wires_preview",
];

/// `res/ui/icons/*.png` the HUD uses.
pub const UI_ICONS: &[&str] = &[
    "close",
    "current_goal_marker",
    "shop",
    "statistics",
    "save",
    "settings",
    "settings_menu_settings",
    "shop_active",
    "notification_info",
    "notification_saved",
    "notification_success",
    "notification_upgrade",
    "pin",
    "unpin_shape",
    "info_button",
    "blueprint_marker",
    "current_goal_marker_inverted",
    "blueprint_marker_inverted",
];

/// Where CE's resource files are on disk: `$SHAPEZ_UPSTREAM`, else the
/// copy in this crate's `assets/` (laid out as in CE's repository). The
/// game itself reads the built-in copy through [`Resources`].
pub fn resource_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SHAPEZ_UPSTREAM") {
        return PathBuf::from(dir);
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets")
}

/// The loaded graphics.
pub struct Assets {
    pub atlas: Atlas,
    pub font: Font,
    white: Region,
    /// The belts' animation: `belt/forward_N`, `belt/left_N`,
    /// `belt/right_N`.
    pub belts: [[Region; BELT_ANIM_COUNT]; 3],
    /// `colors/NAME`, in [`Color::ALL`]'s order.
    colors: [Region; Color::ALL.len()],
    /// `wires/boolean_false` and `wires/boolean_true`.
    booleans: [Region; 2],
    shapes: FastMap<(Shape, u32, ItemTheme), Region>,
    /// The shape last asked for: a belt's items are mostly the same one.
    last_shape: Option<(Shape, u32, ItemTheme, Region)>,
    /// `THEME.items`, which shapes are drawn with.
    pub item_theme: ItemTheme,
    /// What [`Assets::versioned`] last drew under each key, and when.
    versions: HashMap<String, (u64, u64)>,
    glyphs: FastMap<GlyphKey<char>, Option<Glyph>>,
    /// Laid-out glyphs: face, glyph id, size, bold, luminance.
    indexed_glyphs: FastMap<GlyphKey<(u16, u16)>, Option<Glyph>>,
    /// The animated GIF last asked for, its frames already scaled and
    /// clipped: `(key, frames, frame in the atlas slot, atlas generation)`.
    /// The animated GIF last asked for: its path, its frames as decoded,
    /// and the key, frame and atlas generation of the one in the atlas.
    gif: Option<GifState>,
    /// Load the GIF frames in the frame that asks for them instead of on a
    /// thread (offscreen screenshots, which draw one frame).
    pub blocking_loads: bool,
    /// Make a GIF's frames one a draw (a page has no threads).
    frame_by_frame: bool,
    resources: Resources,
    /// The sprites from upstream's atlas, with how much smaller its 0.25
    /// atlas has them and their packed size. Their pixels are read again
    /// (from the pack or `resources`) when the setting changes rather than
    /// kept (8 MB).
    lq_scales: Vec<(String, u32, u32, u32)>,
    /// Whether they are drawn at that resolution now.
    low_quality: bool,
    /// `sprites/wires/wires_preview.png`'s pixels: the layer preview's
    /// `destination-in` mask, applied on the CPU.
    pub wires_preview_mask: Image,
    /// [`Assets::pooled`]'s slots: key to region and the pool frame it was
    /// last drawn in, for the atlas generation in `pool_generation`.
    pool: HashMap<String, (Region, u64)>,
    pool_frame: u64,
    pool_generation: u64,
}

/// The tutorial GIF being shown (see [`Assets::ui_gif_frame`]): its frames
/// already scaled and rounded for the box, made off the main thread.
struct GifState {
    rel: String,
    /// The size and corner radius (in 1/100 px) the frames are made for.
    made_for: (u32, i32),
    /// Frames for an earlier size, drawn until the new ones are ready.
    frames: Animation,
    pending: Option<GifPending>,
    shown: Option<(String, usize, u64)>,
}

enum GifPending {
    Thread(std::sync::mpsc::Receiver<Animation>),
    /// A few frames at a time between the game's (the browser build, which
    /// has no threads).
    Here(Box<GifMaker>),
}

/// Decodes a GIF and scales every frame to cover `size` x `size` with
/// rounded corners: about 0.5 ms to decode and 2.5 to 5 ms to scale a frame,
/// which in a frame would stall the game each time it changes.
struct GifMaker {
    reader: GifReader,
    size: u32,
    radius: f32,
    made: Animation,
}

impl GifMaker {
    fn new(bytes: Cow<'static, [u8]>, path: &str, size: u32, radius: f32) -> Option<GifMaker> {
        Some(GifMaker {
            reader: GifReader::new(bytes, path).ok()?,
            size,
            radius,
            made: Animation::default(),
        })
    }

    /// Makes one frame; false once there are no more. (A GIF that turns out
    /// damaged shows nothing.)
    fn step(&mut self) -> bool {
        match self.reader.next_frame() {
            Ok(Some(frame)) => {
                let mut image = frame.image.cover(self.size);
                image.round_corners(self.radius);
                self.made.push(GifFrame {
                    image,
                    delay_ms: frame.delay_ms,
                });
                return true;
            }
            Ok(None) => self.made.finish(),
            Err(_) => self.made = Animation::default(),
        }
        false
    }

    fn finish(mut self) -> Animation {
        while self.step() {}
        self.made
    }
}

/// A glyph cache key: the glyph, its size in 64ths of a pixel, bold, the
/// luminance bucket and the pen's quarter-pixel phase.
type GlyphKey<G> = (G, u32, bool, u8, u8);

/// A glyph in the atlas, metrics in pixels at its raster size.
#[derive(Debug, Clone, Copy)]
pub struct Glyph {
    pub region: Region,
    pub left: f32,
    pub top: f32,
    pub advance: f32,
}

/// Where the sprite packed under `key` comes from, for one in
/// [`Assets::set_low_quality`]'s list.
fn lq_source(key: &str) -> String {
    match key.strip_prefix("belt/") {
        Some(rest) => format!("res_raw/sprites/belt/built/{rest}.png"),
        None => format!("res_raw/sprites/{key}.png"),
    }
}

fn load(res: &Resources, rel: &str, scale_to: Option<(u32, u32)>) -> Result<Image, ImageError> {
    let bytes = res.read(rel).ok_or_else(|| ImageError {
        path: rel.to_string(),
        message: "not found".into(),
    })?;
    let image = Image::decode_png_bytes(&bytes, rel)?;
    Ok(match scale_to {
        Some((w, h)) if (w, h) != (image.width, image.height) => image.resized(w, h),
        _ => image,
    })
}

/// Every static sprite made from CE's files in `res`, at the size and in
/// the order the atlas packs them (what `res/sprites.pack` holds ready).
pub fn static_sprites(res: &Resources) -> Result<Vec<Sprite>, ImageError> {
    let sprite = |rel: String, scale_to| load(res, &format!("res_raw/sprites/{rel}"), scale_to);
    // Largest first packs best.
    let mut images = Vec::new();
    // `atlas0_lq`: upstream's sprites at 0.25 of their 192 px per tile,
    // as a fraction of the size packed here (the res/ui icons are not
    // in its atlas).
    let mut lq_scales: Vec<(String, u32)> = Vec::new();
    for name in BUILDING_SPRITES {
        let image = sprite(format!("buildings/{name}.png"), None)?;
        // 192 px per tile upstream.
        let w = image.width * SPRITE_TILE_PX / 192;
        let h = image.height * SPRITE_TILE_PX / 192;
        images.push((format!("buildings/{name}"), image.resized(w, h)));
        lq_scales.push((format!("buildings/{name}"), 2));
    }
    // Placement previews (`sprites/blueprints/*.png`), same names.
    for name in BUILDING_SPRITES.iter().filter(|n| **n != "hub") {
        let image = sprite(format!("blueprints/{name}.png"), None)?;
        let w = image.width * SPRITE_TILE_PX / 192;
        let h = image.height * SPRITE_TILE_PX / 192;
        images.push((format!("blueprints/{name}"), image.resized(w, h)));
        lq_scales.push((format!("blueprints/{name}"), 2));
    }
    for dir in ["forward", "left", "right"] {
        for i in 0..BELT_ANIM_COUNT {
            images.push((
                format!("belt/{dir}_{i}"),
                sprite(
                    format!("belt/built/{dir}_{i}.png"),
                    Some((SPRITE_TILE_PX, SPRITE_TILE_PX)),
                )?,
            ));
            lq_scales.push((format!("belt/{dir}_{i}"), 2));
        }
    }
    for color in Color::ALL {
        let image = sprite(format!("colors/{}.png", color.name()), None)?;
        images.push((format!("colors/{}", color.name()), image));
        lq_scales.push((format!("colors/{}", color.name()), 4));
    }
    for name in MISC_SPRITES {
        let image = sprite(format!("misc/{name}.png"), None)?;
        let (w, h) = (image.width / 2, image.height / 2);
        images.push((format!("misc/{name}"), image.resized(w.max(1), h.max(1))));
        lq_scales.push((format!("misc/{name}"), 2));
    }
    for name in WIRE_TILE_SPRITES {
        let image = sprite(
            format!("wires/{name}.png"),
            Some((SPRITE_TILE_PX, SPRITE_TILE_PX)),
        )?;
        images.push((format!("wires/{name}"), image));
        lq_scales.push((format!("wires/{name}"), 2));
    }
    for name in WIRE_SMALL_SPRITES {
        let image = sprite(format!("wires/{name}.png"), None)?;
        images.push((format!("wires/{name}"), image));
    }
    for name in BUILDING_ICONS {
        let rel = format!("res/ui/building_icons/{name}.png");
        images.push((format!("icons/{name}"), load(res, &rel, Some((64, 64)))?));
    }
    for name in UI_ICONS {
        let rel = format!("res/ui/icons/{name}.png");
        images.push((format!("ui/{name}"), load(res, &rel, Some((64, 64)))?));
    }
    let locked = load(res, "res/ui/locked_building.png", Some((64, 64)))?;
    images.push(("icons/locked".into(), locked));
    images.push(("ui/dot".into(), dot_image(64)));
    images.push(("ui/lock_arrow".into(), lock_arrow_image(48)));
    images.sort_by_key(|(_, i)| std::cmp::Reverse((i.height, i.width)));
    Ok(images
        .into_iter()
        .map(|(key, image)| Sprite {
            lq: lq_scales
                .iter()
                .find(|(k, _)| *k == key)
                .map_or(0, |(_, scale)| *scale),
            key,
            image,
        })
        .collect())
}

impl Assets {
    /// Loads every sprite from a shapez CE checkout at `upstream`.
    pub fn load(upstream: &Path) -> Result<Assets, ImageError> {
        Assets::load_from(Resources::Dir(upstream.to_path_buf()))
    }

    /// Loads every sprite from `res`: the built-in ones come packed and
    /// shrunk already ([`crate::sprite_pack`]).
    pub fn load_from(res: Resources) -> Result<Assets, ImageError> {
        let sprites = match &res {
            Resources::Embedded => {
                let pack = crate::sprite_pack::built_in().map_err(|message| ImageError {
                    path: "res/sprites.pack".into(),
                    message,
                })?;
                return Assets::load_streamed(res, pack, &mut |_| {});
            }
            Resources::Dir(_) => static_sprites(&res)?,
        };
        Assets::load_streamed(res, sprites, &mut |_| {})
    }

    /// [`Assets::load_from`] with the sprites to pack given, calling
    /// `packed` after each so the caller can take the atlas's uploads to
    /// the GPU as they come: all of them waiting at once take 20 MB (which
    /// a browser's page never gives back).
    pub fn load_streamed(
        res: Resources,
        sprites: impl IntoIterator<Item = Sprite>,
        packed: &mut dyn FnMut(&mut Atlas),
    ) -> Result<Assets, ImageError> {
        let mut atlas = Atlas::new(ATLAS_SIZE, ATLAS_MIPS);
        let white = atlas
            .insert("white", &Image::filled(8, 8, [255; 4]))
            .expect("atlas room");
        let mut wires_preview_mask = Image::new(1, 1);
        let mut lq_scales = Vec::new();
        for s in sprites {
            atlas
                .insert(&s.key, &s.image)
                .expect("the atlas holds every sprite");
            packed(&mut atlas);
            if s.lq > 0 {
                lq_scales.push((s.key, s.lq, s.image.width, s.image.height));
            } else if s.key == "wires/wires_preview" {
                wires_preview_mask = s.image;
            }
        }
        atlas.seal_static();
        let packed = |key: String| atlas.get(&key).expect("a sprite just packed");
        let belts = ["forward", "left", "right"]
            .map(|dir| std::array::from_fn(|i| packed(format!("belt/{dir}_{i}"))));
        let colors = Color::ALL.map(|c| packed(format!("colors/{}", c.name())));
        let booleans = ["false", "true"].map(|b| packed(format!("wires/boolean_{b}")));
        Ok(Assets {
            atlas,
            font: Font::new(),
            white,
            belts,
            colors,
            booleans,
            shapes: FastMap::default(),
            last_shape: None,
            item_theme: ItemTheme::LIGHT,
            versions: HashMap::new(),
            pool: HashMap::new(),
            pool_frame: 0,
            pool_generation: 0,
            resources: res,
            glyphs: FastMap::default(),
            indexed_glyphs: FastMap::default(),
            gif: None,
            blocking_loads: false,
            frame_by_frame: cfg!(target_arch = "wasm32"),
            lq_scales,
            low_quality: false,
            wires_preview_mask,
        })
    }

    /// `lowQualityTextures`: upstream then always draws from its 0.25
    /// atlas. The sprites from it are redrawn blurred to that resolution
    /// in place.
    pub fn set_low_quality(&mut self, on: bool) {
        if on == self.low_quality {
            return;
        }
        self.low_quality = on;
        let built_in = match self.resources {
            Resources::Embedded => crate::sprite_pack::built_in().ok(),
            Resources::Dir(_) => None,
        };
        let mut built_in: HashMap<String, Image> = built_in
            .into_iter()
            .flatten()
            .map(|s| (s.key, s.image))
            .collect();
        for (key, scale, w, h) in &self.lq_scales {
            let (w, h, scale) = (*w, *h, *scale);
            let image = match built_in.remove(key) {
                Some(image) => image,
                None => match load(&self.resources, &lq_source(key), Some((w, h))) {
                    Ok(image) => image,
                    Err(_) => continue,
                },
            };
            if on {
                // Level 0 becomes the 0.25 atlas's sprite drawn larger;
                // the mips stay, as upstream's zoomed-out frames already
                // draw from that atlas.
                let top = image
                    .resized((w / scale).max(1), (h / scale).max(1))
                    .upscaled_bilinear(w, h);
                if scale > 2 {
                    // (Colors: packed at full size, so the mips too.)
                    self.atlas.overwrite(key, &top);
                } else {
                    self.atlas.overwrite_levels(key, &top, &image);
                }
            } else {
                self.atlas.overwrite(key, &image);
            }
        }
    }

    /// Loads the built-in pictures (or `$SHAPEZ_UPSTREAM`'s).
    pub fn load_default() -> Result<Assets, ImageError> {
        Assets::load_from(Resources::default_source())
    }

    /// A 1x1-ish white region for solid fills (sampled at its center).
    pub fn white(&self) -> Region {
        self.white.sub(3, 3, 2, 2, self.atlas.size())
    }

    /// A packed sprite, e.g. `"buildings/cutter"` or `"colors/red"`.
    pub fn sprite(&self, key: &str) -> Region {
        self.atlas
            .get(key)
            .unwrap_or_else(|| panic!("no sprite {key:?}"))
    }

    /// `colors/NAME`.
    pub fn color(&self, color: Color) -> Region {
        self.colors[color as usize]
    }

    /// `wires/boolean_true` or `wires/boolean_false`.
    pub fn boolean(&self, value: bool) -> Region {
        self.booleans[usize::from(value)]
    }

    /// Call once per frame before drawing: makes room when the dynamic part
    /// of the atlas is nearly full, so no region in use goes stale mid-frame.
    pub fn begin_frame(&mut self) {
        if self.atlas.fill() > 0.92 {
            self.reset_dynamic();
        }
    }

    /// The shape drawn at least `px` pixels wide.
    pub fn shape(&mut self, shape: &Shape, px: f32) -> Region {
        let size = (px.ceil() as u32).clamp(16, 512).next_power_of_two();
        let theme = self.item_theme;
        if let Some((s, z, t, r)) = &self.last_shape
            && (*z, s, t) == (size, shape, &theme)
        {
            return *r;
        }
        if let Some(&r) = self.shapes.get(&(*shape, size, theme)) {
            self.last_shape = Some((*shape, size, theme, r));
            return r;
        }
        let image = rasterize_shape_themed(shape, size, &theme);
        let key = format!(
            "shape/{}/{size}/{:06x}",
            shape.to_short_key(),
            theme.outline
        );
        let region = match self.atlas.insert(&key, &image) {
            Some(r) => r,
            None => {
                // Full mid-frame: drop the dynamic part and accept a stale
                // frame rather than failing.
                self.reset_dynamic();
                self.atlas
                    .insert(&key, &image)
                    .expect("a shape fits an empty atlas")
            }
        };
        self.shapes.insert((*shape, size, theme), region);
        region
    }

    /// A dynamic image cached under `key`, made by `make` on a miss.
    pub fn cached(&mut self, key: &str, make: impl FnOnce() -> Image) -> Region {
        if let Some(r) = self.atlas.get(key) {
            return r;
        }
        let image = make();
        match self.atlas.insert(key, &image) {
            Some(r) => r,
            None => {
                self.reset_dynamic();
                self.atlas
                    .insert(key, &image)
                    .expect("an image fits an empty atlas")
            }
        }
    }

    /// Starts a new frame for [`Assets::pooled`].
    pub fn next_pool_frame(&mut self) {
        self.pool_frame += 1;
    }

    fn sync_pool(&mut self) {
        if self.pool_generation != self.atlas.generation {
            self.pool.clear();
            self.pool_generation = self.atlas.generation;
        }
    }

    /// [`Assets::cached`] for images of one size that come into and go out
    /// of view as the camera moves (the map overview's aggregates): a new
    /// one takes over the slot of the one drawn longest ago (not this frame
    /// or the last), instead of filling the atlas until it has to drop
    /// every glyph and shape and redraw them all in one frame.
    pub fn pooled(&mut self, key: &str, make: impl FnOnce() -> Image) -> Region {
        self.sync_pool();
        let frame = self.pool_frame;
        if let Some((r, used)) = self.pool.get_mut(key) {
            *used = frame;
            return *r;
        }
        let image = make();
        let stale = self
            .pool
            .iter()
            .filter(|(_, (r, used))| used + 1 < frame && (r.w, r.h) == (image.width, image.height))
            .min_by_key(|(_, (_, used))| *used)
            .map(|(k, _)| k.clone());
        if let Some(old) = stale {
            self.pool.remove(&old);
            if self.atlas.rename(&old, key).is_some()
                && let Some(r) = self.atlas.overwrite(key, &image)
            {
                self.pool.insert(key.to_string(), (r, frame));
                return r;
            }
        }
        let r = self.cached(key, || image);
        self.sync_pool();
        self.pool.insert(key.to_string(), (r, frame));
        r
    }

    /// Whether [`Assets::pooled`] holds `key`; marks it as used this frame
    /// when it does, so it is kept.
    pub fn pooled_touch(&mut self, key: &str) -> bool {
        self.sync_pool();
        let frame = self.pool_frame;
        match self.pool.get_mut(key) {
            Some((_, used)) => {
                *used = frame;
                true
            }
            None => false,
        }
    }

    /// A dynamic image under `key` that changes over time (a statistics
    /// graph): `make` runs when `version` differs from the one last drawn
    /// there, or the atlas dropped it, and its pixels replace the old ones.
    pub fn versioned(&mut self, key: &str, version: u64, make: impl FnOnce() -> Image) -> Region {
        let generation = self.atlas.generation;
        if self.versions.get(key) == Some(&(version, generation))
            && let Some(r) = self.atlas.get(key)
        {
            return r;
        }
        let image = make();
        let region = match self.atlas.overwrite(key, &image) {
            Some(r) => r,
            None => {
                self.reset_dynamic();
                self.atlas
                    .insert(key, &image)
                    .expect("an image fits an empty atlas")
            }
        };
        self.versions
            .insert(key.to_string(), (version, self.atlas.generation));
        region
    }

    /// A picture from upstream's `res/ui` (`rel` is relative to it), scaled
    /// to `w` x `h` pixels and kept in the atlas's dynamic part; `None`
    /// when the file can't be read.
    pub fn ui_image(&mut self, rel: &str, w: u32, h: u32) -> Option<Region> {
        let key = format!("res_ui/{rel}@{w}x{h}");
        if let Some(r) = self.atlas.get(&key) {
            return Some(r);
        }
        let image = load(&self.resources, &format!("res/ui/{rel}"), Some((w, h))).ok()?;
        Some(self.cached(&key, || image))
    }

    /// [`Assets::ui_image`] with its corners rounded by `radius` pixels
    /// (`border-radius` on a background image).
    pub fn ui_image_rounded(&mut self, rel: &str, w: u32, h: u32, radius: f32) -> Option<Region> {
        let key = format!("res_ui_rounded/{rel}@{w}x{h}r{}", (radius * 100.0).round());
        if let Some(r) = self.atlas.get(&key) {
            return Some(r);
        }
        let mut image = load(&self.resources, &format!("res/ui/{rel}"), Some((w, h))).ok()?;
        image.round_corners(radius);
        Some(self.cached(&key, || image))
    }

    /// A PNG anywhere in upstream's checkout (`path` from its root, e.g.
    /// `res/logo.png`), scaled to `w` x `h` pixels.
    pub fn res_image(&mut self, path: &str, w: u32, h: u32) -> Option<Region> {
        let key = format!("res/{path}@{w}x{h}");
        if let Some(r) = self.atlas.get(&key) {
            return Some(r);
        }
        let image = load(&self.resources, path, Some((w, h))).ok()?;
        Some(self.cached(&key, || image))
    }

    /// An SVG in upstream's checkout (`path` from its root) rendered at
    /// `w` x `h` pixels.
    pub fn svg(&mut self, path: &str, w: u32, h: u32) -> Option<Region> {
        let key = format!("svg/{path}@{w}x{h}");
        if let Some(r) = self.atlas.get(&key) {
            return Some(r);
        }
        let bytes = self.resources.read(path)?;
        let image = Image::render_svg(&bytes, path, w, h).ok()?;
        Some(self.cached(&key, || image))
    }

    /// [`Assets::svg`] with its corners cut to `radius` pixels
    /// (`border-radius` on a background image; half the size is a circle).
    pub fn svg_rounded(&mut self, path: &str, w: u32, h: u32, radius: f32) -> Option<Region> {
        let key = format!("svg/{path}@{w}x{h}r{}", (radius * 100.0).round());
        if let Some(r) = self.atlas.get(&key) {
            return Some(r);
        }
        let bytes = self.resources.read(path)?;
        let mut image = Image::render_svg(&bytes, path, w, h).ok()?;
        image.round_corners(radius);
        Some(self.cached(&key, || image))
    }

    /// Frame `index` of the main menu's background video, in one atlas
    /// slot that each new frame overwrites.
    pub fn bg_video_frame(&mut self, video: &BgVideo, index: usize) -> Region {
        self.versioned("bg_render", index as u64, || {
            Image::decode_jpeg_bytes(video.jpeg(index), "bg_render.pack")
                .expect("the built-in video frames decode")
        })
    }

    /// [`Assets::ui_image`] scaled to `tile` x `tile` pixels and repeated
    /// `count` times each way (`background-repeat: repeat`), so a pattern
    /// covers the screen with few sprites.
    pub fn ui_image_tiled(&mut self, rel: &str, tile: u32, count: u32) -> Option<Region> {
        let key = format!("res_ui_tiled/{rel}@{tile}x{count}");
        if let Some(r) = self.atlas.get(&key) {
            return Some(r);
        }
        let one = load(
            &self.resources,
            &format!("res/ui/{rel}"),
            Some((tile, tile)),
        )
        .ok()?;
        let size = tile * count;
        let mut image = Image::new(size, size);
        let row = (tile * 4) as usize;
        for y in 0..size {
            let src = ((y % tile) * tile * 4) as usize;
            for k in 0..count {
                let dst = ((y * size + k * tile) * 4) as usize;
                image.data[dst..dst + row].copy_from_slice(&one.data[src..src + row]);
            }
        }
        Some(self.cached(&key, || image))
    }

    /// [`Assets::ui_image`] through CSS `filter: invert(1)`.
    pub fn ui_image_inverted(&mut self, rel: &str, w: u32, h: u32) -> Option<Region> {
        let key = format!("res_ui_inverted/{rel}@{w}x{h}");
        if let Some(r) = self.atlas.get(&key) {
            return Some(r);
        }
        let mut image = load(&self.resources, &format!("res/ui/{rel}"), Some((w, h))).ok()?;
        // Premultiplied: (1 - c / a) * a = a - c.
        for px in image.data.as_chunks_mut::<4>().0 {
            let a = px[3];
            for c in &mut px[..3] {
                *c = a.saturating_sub(*c);
            }
        }
        Some(self.cached(&key, || image))
    }

    /// Empties the atlas's dynamic part and every cache of regions in it
    /// (shapes and both glyph caches), which would otherwise point at
    /// slots now holding something else.
    pub fn reset_dynamic(&mut self) {
        self.atlas.reset_dynamic();
        self.shapes.clear();
        self.last_shape = None;
        self.glyphs.clear();
        self.indexed_glyphs.clear();
    }

    /// The frame showing `t_ms` milliseconds into an animated GIF from
    /// upstream's `res/ui`, as `background: center / cover` puts it in a
    /// `size` x `size` box (scaled to fill it, the overflow cut off evenly;
    /// not every GIF is square) with corners rounded by `radius`. Every
    /// frame shares one atlas slot. Only one GIF is kept decoded at a time.
    pub fn ui_gif_frame(&mut self, rel: &str, size: u32, radius: f32, t_ms: f64) -> Option<Region> {
        let made_for = (size, (radius * 100.0).round() as i32);
        let stale = match &self.gif {
            Some(g) => g.rel != rel || (g.made_for != made_for && g.pending.is_none()),
            None => true,
        };
        if stale {
            let path = format!("res/ui/{rel}");
            // Not here yet (the browser build fetches it): try again on a
            // later frame rather than keep an empty animation.
            let bytes = self.resources.read(&path)?;
            let frames = match &self.gif {
                Some(g) if g.rel == rel => std::mem::take(&mut self.gif.as_mut()?.frames),
                _ => Animation::default(),
            };
            let maker = GifMaker::new(bytes, &path, size, radius);
            let pending = match maker {
                None => None,
                Some(maker) if self.frame_by_frame => Some(GifPending::Here(Box::new(maker))),
                Some(maker) => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    if self.blocking_loads {
                        let _ = tx.send(maker.finish());
                    } else {
                        std::thread::spawn(move || {
                            let _ = tx.send(maker.finish());
                        });
                    }
                    Some(GifPending::Thread(rx))
                }
            };
            self.gif = Some(GifState {
                rel: rel.to_string(),
                made_for,
                frames,
                pending,
                shown: None,
            });
        }
        let gif = self.gif.as_mut()?;
        let made = match &mut gif.pending {
            None => None,
            Some(GifPending::Thread(rx)) => match rx.try_recv() {
                Ok(frames) => Some(frames),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Animation::default()),
            },
            Some(GifPending::Here(maker)) => {
                // One a frame: one alone takes a few milliseconds.
                (!maker.step()).then(|| std::mem::take(&mut maker.made))
            }
        };
        if let Some(frames) = made {
            gif.pending = None;
            if !frames.is_empty() {
                gif.frames = frames;
                gif.shown = None;
            }
        }
        // Until the frames are ready the box shows none, as the page does
        // while the browser loads the image; or those made so far, where
        // they are made a frame at a time.
        let (frames, index) = match &mut gif.pending {
            Some(GifPending::Here(maker)) if gif.frames.is_empty() => {
                let index = maker.made.frame_so_far(t_ms);
                (&mut maker.made, index)
            }
            _ => {
                let index = gif.frames.frame_at(t_ms);
                (&mut gif.frames, index)
            }
        };
        if frames.is_empty() {
            return None;
        }
        // The frames' own size: until new ones are ready, older ones are
        // drawn into the new box.
        let key = format!("res_ui_gif/{rel}@{}", frames.width());
        let generation = self.atlas.generation;
        if gif.shown.as_ref() == Some(&(key.clone(), index, generation))
            && let Some(r) = self.atlas.get(&key)
        {
            return Some(r);
        }
        let image = frames.image(index);
        let region = match self.atlas.overwrite(&key, image) {
            Some(r) => r,
            None => {
                let image = image.clone();
                self.reset_dynamic();
                self.atlas.insert(&key, &image)?
            }
        };
        if let Some(g) = self.gif.as_mut() {
            g.shown = Some((key, index, self.atlas.generation));
        }
        Some(region)
    }

    /// A white CSS `box-shadow` mask (see [`Image::box_shadow`]) for a box
    /// of `w` x `h` pixels whose shadow is drawn `offset_y` lower, and the
    /// margin around the box inside it.
    pub fn box_shadow(
        &mut self,
        w: f32,
        h: f32,
        radius: f32,
        spread: f32,
        blur: f32,
        offset_y: f32,
    ) -> (Region, f32) {
        let q = |v: f32| (v * 4.0).round() as i32;
        let key = format!(
            "box_shadow/{}x{}/{}/{}/{}/{}",
            q(w),
            q(h),
            q(radius),
            q(spread),
            q(blur),
            q(offset_y)
        );
        let region = self.cached(&key, || {
            Image::box_shadow(w, h, radius, spread, blur, offset_y).0
        });
        (region, Image::box_shadow_margin(spread, blur))
    }

    /// `c` rasterized at `px` pixels (to a 64th), its pen `phase`
    /// quarter pixels into its pixel, with luminance bucket `lum`'s
    /// coverage table, or `None` for blank glyphs.
    pub fn glyph(&mut self, c: char, px: f32, bold: bool, lum: u8, phase: u8) -> Option<Glyph> {
        let px_key = ((px * 64.0).round() as u32).clamp(256, 16384);
        if let Some(g) = self.glyphs.get(&(c, px_key, bold, lum, phase)) {
            return *g;
        }
        let mut raster = self
            .font
            .rasterize_glyph(c, px_key as f32 / 64.0, bold, u32::from(phase));
        crate::text::apply_coverage_table(&mut raster.image, &crate::text::coverage_table(lum));
        let glyph = if raster.image.width == 0 || raster.image.height == 0 {
            None
        } else {
            let key = format!("glyph/{}/{px_key}/{bold}/{lum}/{phase}", c as u32);
            let region = match self.atlas.insert(&key, &raster.image) {
                Some(r) => r,
                None => {
                    self.reset_dynamic();
                    self.atlas.insert(&key, &raster.image)?
                }
            };
            Some(Glyph {
                region,
                left: raster.left,
                top: raster.top,
                advance: raster.advance,
            })
        };
        self.glyphs.insert((c, px_key, bold, lum, phase), glyph);
        glyph
    }

    /// Glyph `id` of font `face` (see [`crate::text::Placed`]), cached like
    /// [`Assets::glyph`].
    pub fn glyph_indexed(
        &mut self,
        face: u16,
        id: u16,
        px: f32,
        bold: bool,
        lum: u8,
        phase: u8,
    ) -> Option<Glyph> {
        let px_key = ((px * 64.0).round() as u32).clamp(256, 16384);
        let cache_key = ((face, id), px_key, bold, lum, phase);
        if let Some(g) = self.indexed_glyphs.get(&cache_key) {
            return *g;
        }
        let mut raster =
            self.font
                .rasterize_indexed(face, id, px_key as f32 / 64.0, bold, u32::from(phase));
        crate::text::apply_coverage_table(&mut raster.image, &crate::text::coverage_table(lum));
        let glyph = if raster.image.width == 0 || raster.image.height == 0 {
            None
        } else {
            let key = format!("glyphi/{face}/{id}/{px_key}/{bold}/{lum}/{phase}");
            let region = match self.atlas.insert(&key, &raster.image) {
                Some(r) => r,
                None => {
                    self.reset_dynamic();
                    self.atlas.insert(&key, &raster.image)?
                }
            };
            Some(Glyph {
                region,
                left: raster.left,
                top: raster.top,
                advance: 0.0,
            })
        };
        self.indexed_glyphs.insert(cache_key, glyph);
        glyph
    }
}

/// A white anti-aliased disc filling a `size` square.
fn dot_image(size: u32) -> Image {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("dot pixmap");
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    paint.anti_alias = true;
    let r = size as f32 / 2.0;
    let circle = tiny_skia::PathBuilder::from_circle(r, r, r).expect("circle");
    pixmap.fill_path(
        &circle,
        &paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );
    Image {
        width: size,
        height: size,
        data: pixmap.take(),
    }
}

/// `HUDBuildingPlacer.makeLockIndicatorSprite`: the direction lock's arrow,
/// a filled and stroked triangle, here in white to be tinted per layer.
fn lock_arrow_image(dims: u32) -> Image {
    let mut pixmap = tiny_skia::Pixmap::new(dims, dims).expect("arrow pixmap");
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    paint.anti_alias = true;
    let d = dims as f32;
    let padding = 5.0;
    let height = d * 0.5;
    let bottom = (d + height) / 2.0;
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(padding, bottom);
    pb.line_to(d / 2.0, bottom - height);
    pb.line_to(d - padding, bottom);
    pb.close();
    let path = pb.finish().expect("arrow path");
    let stroke = tiny_skia::Stroke {
        width: 2.0,
        ..Default::default()
    };
    pixmap.stroke_path(
        &path,
        &paint,
        &stroke,
        tiny_skia::Transform::identity(),
        None,
    );
    pixmap.fill_path(
        &path,
        &paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );
    Image {
        width: dims,
        height: dims,
        data: pixmap.take(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page makes a GIF's frames one a draw: it plays from the first
    /// draw, ends with the frames a thread would have made, and shows the
    /// old ones while it makes another size's.
    #[test]
    fn a_gif_made_a_frame_a_draw_plays_at_once_and_ends_the_same() {
        let rel = "interactive_tutorial.noinline/1_1_extractor.gif";
        let mut assets = Assets::load_default().unwrap();
        assets.frame_by_frame = true;
        let same = |assets: &mut Assets, size: u32| {
            let path = format!("res/ui/{rel}");
            let bytes = assets.resources.read(&path).unwrap();
            let mut whole = GifMaker::new(bytes, &path, size, 4.0).unwrap().finish();
            let gif = assets.gif.as_mut().unwrap();
            assert!(gif.pending.is_none() && gif.frames.len() == whole.len());
            for i in 0..whole.len() {
                assert!(gif.frames.image(i) == whole.image(i));
            }
            whole.len()
        };
        assert!(assets.ui_gif_frame(rel, 60, 4.0, 0.0).is_some());
        let shown = |assets: &Assets| assets.gif.as_ref().unwrap().shown.as_ref().unwrap().1;
        assert_eq!(shown(&assets), 0);
        // Far ahead of what's made: the newest is held.
        assert!(assets.ui_gif_frame(rel, 60, 4.0, 1e6).is_some());
        assert_eq!(shown(&assets), 1);
        for i in 0..200 {
            assert!(assets.ui_gif_frame(rel, 60, 4.0, i as f64 * 16.0).is_some());
        }
        let count = same(&mut assets, 60);
        assert!(assets.ui_gif_frame(rel, 90, 4.0, 0.0).is_some());
        let gif = assets.gif.as_ref().unwrap();
        assert_eq!((gif.frames.len(), gif.frames.width()), (count, 60));
        for i in 0..200 {
            assert!(assets.ui_gif_frame(rel, 90, 4.0, i as f64 * 16.0).is_some());
        }
        same(&mut assets, 90);
    }

    /// `res/sprites.pack` is what CE's files give today, pixel for pixel.
    /// If this fails after a change to a sprite or to how they're shrunk,
    /// run `tools/assets/sprites.sh`.
    #[test]
    fn the_sprite_pack_holds_upstreams_files() {
        let fresh = static_sprites(&Resources::Dir(resource_dir())).expect("CE's files");
        let pack = crate::sprite_pack::built_in()
            .expect("the pack")
            .collect::<Vec<_>>();
        assert_eq!(pack.len(), fresh.len());
        for (p, f) in pack.iter().zip(&fresh) {
            assert_eq!((&p.key, p.lq), (&f.key, f.lq));
            assert!(p.image == f.image, "{} differs", p.key);
        }
    }

    #[test]
    fn low_quality_sprites_read_back_the_pixels_that_were_packed() {
        let mut assets = Assets::load_default().expect("sprites load");
        let uploads = assets.atlas.take_uploads();
        assert!(!assets.lq_scales.is_empty());
        for (key, _, w, h) in &assets.lq_scales {
            let region = assets.atlas.get(key).expect("packed");
            let files = Resources::Dir(resource_dir());
            let image = load(&files, &lq_source(key), Some((*w, *h)))
                .unwrap_or_else(|e| panic!("{key}: {e:?}"));
            assert_eq!((image.width, image.height), (region.w, region.h), "{key}");
            // The upload whose padded image holds the region.
            let up = uploads
                .iter()
                .find(|u| {
                    let l = &u.levels[0];
                    u.x <= region.x
                        && u.y <= region.y
                        && region.x + region.w <= u.x + l.width
                        && region.y + region.h <= u.y + l.height
                })
                .expect("uploaded");
            let l = &up.levels[0];
            let (ox, oy) = (region.x - up.x, region.y - up.y);
            for y in 0..region.h {
                let a = ((oy + y) * l.width + ox) as usize * 4;
                let b = (y * image.width) as usize * 4;
                let n = region.w as usize * 4;
                assert!(l.data[a..a + n] == image.data[b..b + n], "{key} row {y}");
            }
        }
    }

    #[test]
    fn every_sprite_loads_and_leaves_room_for_shapes_and_glyphs() {
        let assets = Assets::load_default().expect("sprites load");
        for name in BUILDING_SPRITES {
            assets.sprite(&format!("buildings/{name}"));
        }
        for name in WIRE_TILE_SPRITES.iter().chain(WIRE_SMALL_SPRITES) {
            assets.sprite(&format!("wires/{name}"));
        }
        let fill = assets.atlas.fill();
        eprintln!("static atlas fill: {fill:.3}");
        assert!(fill < 0.6, "the static sprites fill {fill:.3} of the atlas");
    }

    #[test]
    fn a_pooled_image_takes_over_the_slot_of_one_no_longer_drawn() {
        let mut assets = Assets::load_default().expect("sprites load");
        let image = |v: u8| {
            let mut i = Image::new(16, 16);
            i.data.fill(v);
            i
        };
        assets.next_pool_frame();
        let a = assets.pooled("a", || image(1));
        let b = assets.pooled("b", || image(2));
        assert_ne!(a, b);
        // Drawn this frame or the last: kept.
        assets.next_pool_frame();
        assert_eq!(assets.pooled("b", || unreachable!()), b);
        let c = assets.pooled("c", || image(3));
        assert!(c != a && c != b);
        // "a" was last drawn two frames ago: "d" reuses its slot.
        assets.next_pool_frame();
        assets.atlas.take_uploads();
        let d = assets.pooled("d", || image(4));
        assert_eq!(d, a);
        assert_eq!(assets.atlas.get("a"), None);
        assert_eq!(assets.atlas.get("d"), Some(a));
        let uploads = assets.atlas.take_uploads();
        assert_eq!(uploads.len(), 1);
        assert!(uploads[0].levels[0].data.contains(&4));
    }
}
