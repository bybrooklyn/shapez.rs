//! A texture atlas packed on the CPU: shelf packing, edge-extended
//! gutters and per-region mipmaps, so sprites drawn small or between
//! pixels don't bleed into their neighbours.
//!
//! Static sprites (buildings, belts, colors) are packed once at startup.
//! Dynamic entries (shape items, glyphs) are added on demand after
//! [`Atlas::seal_static`]; when the atlas fills up, [`Atlas::reset_dynamic`]
//! drops them all and they are re-added as they're drawn again, the way
//! upstream's buffer maintainer forgets cached canvases.

use std::collections::HashMap;

use crate::image::Image;

/// A packed image, in level-0 atlas pixels (without the gutter).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// `[u0, v0, u1, v1]` in normalized texture coordinates.
    pub uv: [f32; 4],
}

impl Region {
    /// A sub-rectangle in the region's own pixels.
    pub fn sub(&self, x: u32, y: u32, w: u32, h: u32, size: u32) -> Region {
        region(self.x + x, self.y + y, w, h, size)
    }
}

fn region(x: u32, y: u32, w: u32, h: u32, size: u32) -> Region {
    let s = size as f32;
    Region {
        x,
        y,
        w,
        h,
        uv: [
            x as f32 / s,
            y as f32 / s,
            (x + w) as f32 / s,
            (y + h) as f32 / s,
        ],
    }
}

/// An image waiting to be written into the GPU texture, with its mips.
#[derive(Debug, Clone)]
pub struct Upload {
    /// Level-0 position of the padded image.
    pub x: u32,
    pub y: u32,
    /// `levels[i]` is the padded image at mip level `i`.
    pub levels: Vec<Image>,
}

#[derive(Debug, Clone)]
struct Shelf {
    y: u32,
    height: u32,
    cursor: u32,
}

/// The atlas: a square texture of `size` pixels with `mip_levels` levels.
#[derive(Debug, Clone)]
pub struct Atlas {
    size: u32,
    mip_levels: u32,
    shelves: Vec<Shelf>,
    regions: HashMap<String, Region>,
    static_shelves: usize,
    static_count: usize,
    dynamic_keys: Vec<String>,
    uploads: Vec<Upload>,
    /// Bumped when [`Atlas::reset_dynamic`] runs; callers cache regions
    /// against it.
    pub generation: u64,
}

impl Atlas {
    pub fn new(size: u32, mip_levels: u32) -> Atlas {
        assert!(mip_levels >= 1 && size.is_power_of_two());
        Atlas {
            size,
            mip_levels,
            shelves: Vec::new(),
            regions: HashMap::new(),
            static_shelves: 0,
            static_count: 0,
            dynamic_keys: Vec::new(),
            uploads: Vec::new(),
            generation: 0,
        }
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn mip_levels(&self) -> u32 {
        self.mip_levels
    }

    /// Alignment (and gutter width) in level-0 pixels: one pixel at the
    /// smallest mip.
    fn align(&self) -> u32 {
        1 << (self.mip_levels - 1)
    }

    pub fn get(&self, key: &str) -> Option<Region> {
        self.regions.get(key).copied()
    }

    /// Adds an image under `key` (replacing nothing: an existing key keeps
    /// its region). Returns `None` when there is no room.
    pub fn insert(&mut self, key: &str, image: &Image) -> Option<Region> {
        if let Some(r) = self.regions.get(key) {
            return Some(*r);
        }
        let a = self.align();
        let gutter = a;
        let pw = (image.width + 2 * gutter).next_multiple_of(a);
        let ph = (image.height + 2 * gutter).next_multiple_of(a);
        let (x, y) = self.allocate(pw, ph)?;
        let padded = pad(image, gutter, pw, ph);
        let mut levels = vec![padded];
        for _ in 1..self.mip_levels {
            let next = levels.last().unwrap().half();
            levels.push(next);
        }
        self.uploads.push(Upload { x, y, levels });
        let r = region(x + gutter, y + gutter, image.width, image.height, self.size);
        self.regions.insert(key.to_string(), r);
        if self.static_shelves == usize::MAX {
            self.dynamic_keys.push(key.to_string());
        }
        Some(r)
    }

    /// Replaces the pixels under `key` with `image` when it is the same
    /// size (an animation drawn into one slot), otherwise adds it like
    /// [`Atlas::insert`].
    pub fn overwrite(&mut self, key: &str, image: &Image) -> Option<Region> {
        self.overwrite_levels(key, image, image)
    }

    /// [`Atlas::overwrite`] with level 0 from `top` and the smaller mips
    /// from `mips` (both the slot's size).
    pub fn overwrite_levels(&mut self, key: &str, top: &Image, mips: &Image) -> Option<Region> {
        let image = mips;
        let Some(r) = self.regions.get(key).copied() else {
            return self.insert(key, image);
        };
        if (r.w, r.h) != (image.width, image.height) {
            return None;
        }
        let a = self.align();
        let gutter = a;
        let pw = (image.width + 2 * gutter).next_multiple_of(a);
        let ph = (image.height + 2 * gutter).next_multiple_of(a);
        let mut levels = vec![pad(image, gutter, pw, ph)];
        for _ in 1..self.mip_levels {
            let next = levels.last().unwrap().half();
            levels.push(next);
        }
        levels[0] = pad(top, gutter, pw, ph);
        self.uploads.push(Upload {
            x: r.x - gutter,
            y: r.y - gutter,
            levels,
        });
        Some(r)
    }

    /// Moves the dynamic entry `old` to the key `new`, keeping its slot,
    /// for a caller that reuses same-sized slots ([`Atlas::overwrite`]
    /// then fills it). `None` when `old` isn't there or `new` already is.
    pub fn rename(&mut self, old: &str, new: &str) -> Option<Region> {
        if self.regions.contains_key(new) {
            return None;
        }
        let r = self.regions.remove(old)?;
        self.regions.insert(new.to_string(), r);
        if let Some(k) = self.dynamic_keys.iter_mut().find(|k| *k == old) {
            *k = new.to_string();
        }
        Some(r)
    }

    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w > self.size || h > self.size {
            return None;
        }
        let first = if self.static_shelves == usize::MAX {
            self.static_count
        } else {
            0
        };
        // The tightest existing shelf that fits.
        let mut best: Option<usize> = None;
        for (i, s) in self.shelves.iter().enumerate().skip(first) {
            if s.height >= h
                && s.height <= h * 2
                && s.cursor + w <= self.size
                && best.is_none_or(|b| self.shelves[b].height > s.height)
            {
                best = Some(i);
            }
        }
        if let Some(i) = best {
            let s = &mut self.shelves[i];
            let pos = (s.cursor, s.y);
            s.cursor += w;
            return Some(pos);
        }
        let y = self.shelves.last().map_or(0, |s| s.y + s.height);
        if y + h > self.size {
            return None;
        }
        self.shelves.push(Shelf {
            y,
            height: h,
            cursor: w,
        });
        Some((0, y))
    }

    /// Ends the static part: later inserts are dynamic and go on shelves of
    /// their own, which [`Atlas::reset_dynamic`] can drop.
    pub fn seal_static(&mut self) {
        self.join_uploads();
        self.static_count = self.shelves.len();
        self.static_shelves = usize::MAX;
    }

    /// Makes one upload of the queued ones that stand side by side on a
    /// shelf: a browser spends longer on each upload than on its pixels.
    pub fn join_uploads(&mut self) {
        let mut uploads = std::mem::take(&mut self.uploads);
        uploads.sort_by_key(|u| (u.y, u.x));
        let mut rest = uploads.into_iter().peekable();
        while let Some(first) = rest.next() {
            let (x, y) = (first.x, first.y);
            let (mut width, mut height) = (first.levels[0].width, first.levels[0].height);
            let mut run = vec![first];
            while let Some(next) = rest.next_if(|u| u.y == y && u.x == x + width) {
                width += next.levels[0].width;
                height = height.max(next.levels[0].height);
                run.push(next);
            }
            if run.len() == 1 {
                self.uploads.extend(run);
                continue;
            }
            let mut levels: Vec<Image> = (0..self.mip_levels)
                .map(|l| Image::new(width >> l, height >> l))
                .collect();
            for u in run {
                for (l, (to, from)) in levels.iter_mut().zip(&u.levels).enumerate() {
                    to.blit(from, (u.x - x) >> l, 0);
                }
            }
            self.uploads.push(Upload { x, y, levels });
        }
    }

    /// Forgets every dynamic entry.
    pub fn reset_dynamic(&mut self) {
        self.shelves.truncate(self.static_count);
        for key in self.dynamic_keys.drain(..) {
            self.regions.remove(&key);
        }
        // Uploads of dropped dynamic entries are pointless now; static ones
        // (still pending at startup) must stay.
        let static_end = self.shelves.last().map_or(0, |s| s.y + s.height);
        self.uploads.retain(|u| u.y < static_end);
        self.generation += 1;
    }

    /// How many bytes the queued uploads hold.
    pub fn queued_bytes(&self) -> usize {
        let levels = self.uploads.iter().flat_map(|u| &u.levels);
        levels.map(|l| l.data.len()).sum()
    }

    /// The uploads queued since the last call.
    pub fn take_uploads(&mut self) -> Vec<Upload> {
        std::mem::take(&mut self.uploads)
    }

    /// Fraction of the atlas height in use.
    pub fn fill(&self) -> f32 {
        self.shelves
            .last()
            .map_or(0.0, |s| (s.y + s.height) as f32 / self.size as f32)
    }
}

/// The image centered in a `pw` x `ph` canvas, its edge pixels repeated
/// into the gutter so filtering at the border samples the sprite's own
/// edge colors.
fn pad(image: &Image, gutter: u32, pw: u32, ph: u32) -> Image {
    let mut out = Image::new(pw, ph);
    if image.width == 0 || image.height == 0 {
        return out;
    }
    let (w, h) = (image.width as usize, image.height as usize);
    let (g, stride) = (gutter as usize, pw as usize * 4);
    for (y, to) in out.data.chunks_exact_mut(stride).enumerate() {
        let sy = y.saturating_sub(g).min(h - 1);
        let from = &image.data[sy * w * 4..][..w * 4];
        let (left, rest) = to.split_at_mut(g * 4);
        let (middle, right) = rest.split_at_mut(w * 4);
        for px in left.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&from[..4]);
        }
        middle.copy_from_slice(from);
        for px in right.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&from[(w - 1) * 4..]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_without_overlap_and_resets_dynamic() {
        let mut atlas = Atlas::new(256, 3);
        let a = atlas.insert("a", &Image::filled(30, 20, [255; 4])).unwrap();
        let b = atlas.insert("b", &Image::filled(30, 20, [255; 4])).unwrap();
        assert!(a.x + a.w <= b.x || b.y >= a.y + a.h);
        assert_eq!(a.x % 4, 0);
        atlas.seal_static();
        let c = atlas.insert("c", &Image::filled(10, 10, [255; 4])).unwrap();
        assert!(c.y >= a.y + a.h, "dynamic entries get their own shelves");
        atlas.reset_dynamic();
        assert!(atlas.get("c").is_none());
        assert!(atlas.get("a").is_some());
        // The static ones, a shelf at a time.
        let uploads = atlas.take_uploads();
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].levels[0].width, b.x + b.w + 6);
        assert_eq!(uploads[0].levels.len(), 3);
        assert_eq!(uploads[0].levels[2].width * 4, uploads[0].levels[0].width);
    }

    #[test]
    fn a_shelf_holds_its_sprites_pixels_at_every_level() {
        let images: Vec<Image> = [(30, 20), (17, 20), (9, 5), (1, 1)]
            .into_iter()
            .enumerate()
            .map(|(i, (w, h))| {
                let mut image = Image::new(w, h);
                for (at, v) in image.data.iter_mut().enumerate() {
                    *v = (at * 31 + i * 7) as u8;
                }
                image
            })
            .collect();
        let mut apart = Atlas::new(128, 3);
        for (i, image) in images.iter().enumerate() {
            apart.insert(&i.to_string(), image).unwrap();
        }
        let mut sealed = apart.clone();
        sealed.seal_static();
        let shelves = sealed.take_uploads();
        assert!(shelves.len() < images.len());
        for (u, image) in apart.take_uploads().iter().zip(&images) {
            // The gutter repeats the sprite's edge pixels.
            let top = &u.levels[0];
            for y in 0..top.height {
                for x in 0..top.width {
                    let at = |v: u32, n: u32| (v as i64 - 4).clamp(0, n as i64 - 1) as u32;
                    let (sx, sy) = (at(x, image.width), at(y, image.height));
                    assert_eq!(top.pixel(x, y), image.pixel(sx, sy));
                }
            }
            let shelf = shelves.iter().find(|s| s.y == u.y).unwrap();
            for (l, (from, to)) in u.levels.iter().zip(&shelf.levels).enumerate() {
                for y in 0..from.height {
                    for x in 0..from.width {
                        assert_eq!(from.pixel(x, y), to.pixel((u.x >> l) + x, y));
                    }
                }
            }
        }
    }

    #[test]
    fn a_renamed_slot_keeps_its_place_and_is_dropped_with_the_dynamic_ones() {
        let mut atlas = Atlas::new(256, 3);
        atlas.seal_static();
        let a = atlas.insert("a", &Image::new(8, 8)).unwrap();
        assert_eq!(atlas.rename("a", "b"), Some(a));
        assert_eq!(atlas.get("a"), None);
        assert_eq!(atlas.get("b"), Some(a));
        assert_eq!(atlas.rename("missing", "c"), None);
        atlas.reset_dynamic();
        assert_eq!(atlas.get("b"), None);
    }

    #[test]
    fn overwrite_levels_takes_the_top_from_one_image_and_mips_from_another() {
        let mut atlas = Atlas::new(256, 3);
        atlas.insert("a", &Image::filled(32, 32, [255; 4])).unwrap();
        atlas.take_uploads();
        let top = Image::filled(32, 32, [10, 10, 10, 255]);
        let mips = Image::filled(32, 32, [200, 200, 200, 255]);
        atlas.overwrite_levels("a", &top, &mips).unwrap();
        let up = atlas.take_uploads().pop().unwrap();
        let mid = |i: &Image| i.pixel(i.width / 2, i.height / 2);
        assert_eq!(mid(&up.levels[0]), [10, 10, 10, 255]);
        assert_eq!(mid(&up.levels[1]), [200, 200, 200, 255]);
        assert_eq!(mid(&up.levels[2]), [200, 200, 200, 255]);
    }

    #[test]
    fn the_gutter_repeats_the_nearest_pixel() {
        let mut image = Image::new(5, 3);
        for (i, v) in image.data.iter_mut().enumerate() {
            *v = i as u8;
        }
        let padded = pad(&image, 4, 16, 12);
        for y in 0..12i32 {
            for x in 0..16i32 {
                let near = image.pixel((x - 4).clamp(0, 4) as u32, (y - 4).clamp(0, 2) as u32);
                assert_eq!(padded.pixel(x as u32, y as u32), near, "{x},{y}");
            }
        }
    }

    #[test]
    fn refuses_when_full() {
        let mut atlas = Atlas::new(64, 1);
        assert!(atlas.insert("big", &Image::new(65, 1)).is_none());
        assert!(atlas.insert("a", &Image::new(60, 60)).is_some());
        assert!(atlas.insert("b", &Image::new(1, 1)).is_none());
    }
}
