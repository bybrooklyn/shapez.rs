//! Text: glyphs rasterized with fontdue from the game font and cached in
//! the atlas per pixel size, laid out with the font's advances and
//! kerning. Canvas "bold" on a regular-only font is synthetic in browsers;
//! [`rasterize_glyph`] emboldens the same way (a stroke a fraction of the
//! font size wide, per Skia's fake-bold table).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::hash::FastMap;
use crate::image::Image;

/// The game font: upstream's `GameFont.woff2` is Barlow Regular (SIL Open
/// Font License 1.1), converted to TTF.
pub const GAME_FONT: &[u8] = include_bytes!("../assets/fonts/Barlow-Regular.ttf");

/// What a browser falls back to for the one character upstream's English
/// text uses that Barlow lacks (the "→" in the shop's "Speed x1 → x2"):
/// the arrows of DejaVu Sans (Bitstream Vera license, kept in the font's
/// name table), subset and renamed "Shapez Arrows" as that license asks.
pub const FALLBACK_FONT: &[u8] = include_bytes!("../assets/fonts/ShapezArrows.ttf");

/// Horizontal alignment (`context.textAlign`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A rasterized glyph.
#[derive(Debug, Clone)]
pub struct GlyphImage {
    /// White, coverage in alpha (premultiplied).
    pub image: Image,
    /// Offset of the image's left edge from the pen, in pixels.
    pub left: f32,
    /// Offset of the image's top edge above the baseline, in pixels.
    pub top: f32,
    pub advance: f32,
}

/// Skia's text gamma and contrast in Chromium's Linux builds
/// (`SK_GAMMA_EXPONENT=1.2`, `SK_GAMMA_CONTRAST=0.2`): glyph coverage is
/// remapped per text luminance so text keeps its weight after blending.
pub const TEXT_GAMMA: f32 = 1.2;
pub const TEXT_CONTRAST: f32 = 0.2;

/// `SkColorSpaceLuminance::computeLuminance` reduced to the 3 bits
/// `SkMaskGamma` keeps: which of 8 coverage tables text of color `rgb`
/// (straight, 0 to 1) uses.
pub fn luminance_bucket(rgb: [f32; 3]) -> u8 {
    let to = |v: f32| v.clamp(0.0, 1.0).powf(TEXT_GAMMA);
    let luma = 0.2126 * to(rgb[0]) + 0.7152 * to(rgb[1]) + 0.0722 * to(rgb[2]);
    let lum = (luma.powf(1.0 / TEXT_GAMMA) * 255.0).round() as u32;
    (lum.min(255) >> 5) as u8
}

/// `SkTMaskGamma_build_correcting_lut` for luminance bucket `bucket`:
/// maps raw coverage to the coverage Skia blends with.
pub fn coverage_table(bucket: u8) -> [u8; 256] {
    let b = bucket as u32 & 7;
    let src = ((b << 5) | (b << 2) | (b >> 1)) as f32 / 255.0;
    let lin_src = src.powf(TEXT_GAMMA);
    let dst = 1.0 - src;
    let lin_dst = dst.powf(TEXT_GAMMA);
    let contrast = TEXT_CONTRAST * lin_dst;
    let apply = |a: f32| a + (1.0 - a) * contrast * a;
    let mut table = [0u8; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let raw = i as f32 / 255.0;
        let srca = apply(raw);
        let v = if (src - dst).abs() < 1.0 / 256.0 {
            srca
        } else {
            let lin_out = lin_src * srca + (1.0 - srca) * lin_dst;
            let out = lin_out.powf(1.0 / TEXT_GAMMA);
            (out - dst) / (src - dst)
        };
        *t = (v * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    table
}

/// Remaps a glyph image's coverage through `table`.
pub fn apply_coverage_table(image: &mut Image, table: &[u8; 256]) {
    for px in image.data.as_chunks_mut::<4>().0 {
        let a = table[px[3] as usize];
        *px = [a; 4];
    }
}

/// Skia's fake-bold stroke width as a fraction of the size: 1/24 at 9px
/// and below, 1/32 at 36px and above, linear in between.
pub fn fake_bold_extra(px: f32) -> f32 {
    let t = ((px - 9.0) / 27.0).clamp(0.0, 1.0);
    px * (1.0 / 24.0 + (1.0 / 32.0 - 1.0 / 24.0) * t)
}

/// The game font.
pub struct Font {
    font: fontdue::Font,
    fallback: fontdue::Font,
    kerning: GposKerning,
    /// Lines laid out by [`Font::layout`], by text and pixel size, and the
    /// [`crate::fallback::generation`] they were laid out with.
    layouts: Mutex<(u64, Layouts)>,
    /// Kerning by pair and size, and advances by character and size: asked
    /// for with every line of text of every frame, and read out of the
    /// font's tables each time otherwise.
    kerns: Mutex<FastMap<(char, char, u32), f32>>,
    advances: Mutex<FastMap<(char, u32), f32>>,
    /// The ASCII characters [`Font::needs_layout`] needn't look up.
    plain: [bool; 128],
}

/// The most of either kept (world text takes a new size with every step of
/// the zoom).
const MAX_KEPT_METRICS: usize = 1 << 14;

/// What `map` holds for `key`, worked out by `make` the first time.
fn kept<K: std::hash::Hash + Eq>(
    map: &Mutex<FastMap<K, f32>>,
    key: K,
    make: impl FnOnce() -> f32,
) -> f32 {
    let mut map = map.lock().unwrap();
    if let Some(&v) = map.get(&key) {
        return v;
    }
    if map.len() >= MAX_KEPT_METRICS {
        map.clear();
    }
    let v = make();
    map.insert(key, v);
    v
}

/// Laid-out lines by text and pixel size (`f32::to_bits`).
type Layouts = HashMap<(String, u32), Arc<Layout>>;

/// One glyph of a laid-out line, in pixels from the line's start (`x`)
/// and up from the baseline (`y`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// 0 the game font, 1 the arrows, 2 and up a system font
    /// ([`crate::fallback`]).
    pub face: u16,
    pub id: u16,
    pub x: f32,
    pub y: f32,
}

/// A line shaped glyph by glyph, in visual order.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub glyphs: Vec<Placed>,
    pub width: f32,
}

/// Whether `text` has right-to-left letters (Arabic, Hebrew).
pub fn has_rtl(text: &str) -> bool {
    text.chars().any(is_rtl)
}

/// Whether `c` is written right to left.
fn is_rtl(c: char) -> bool {
    use unicode_bidi::BidiClass::{AL, R};
    matches!(unicode_bidi::bidi_class(c), R | AL)
}

/// Shapes `text` (one direction, one face) and appends its glyphs from
/// `pen`; returns the pen after it.
#[allow(clippy::too_many_arguments)]
fn shape_into(
    data: &[u8],
    index: u32,
    face_id: u16,
    text: &str,
    rtl: bool,
    px: f32,
    mut pen: f32,
    out: &mut Vec<Placed>,
) -> f32 {
    let Some(face) = rustybuzz::Face::from_slice(data, index) else {
        return pen;
    };
    let scale = px / face.units_per_em() as f32;
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.set_direction(if rtl {
        rustybuzz::Direction::RightToLeft
    } else {
        rustybuzz::Direction::LeftToRight
    });
    let glyphs = rustybuzz::shape(&face, &[], buffer);
    for (info, pos) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
        out.push(Placed {
            face: face_id,
            id: info.glyph_id as u16,
            x: pen + pos.x_offset as f32 * scale,
            y: pos.y_offset as f32 * scale,
        });
        pen += pos.x_advance as f32 * scale;
    }
    pen
}

/// The game font's pair kerning from its GPOS `kern` feature, as a
/// browser's shaper applies it: Barlow has no legacy `kern` table, which
/// is all fontdue reads.
struct GposKerning {
    face: ttf_parser::Face<'static>,
    /// The pair-adjustment subtables of each `kern` lookup, lookups in
    /// order.
    lookups: Vec<Vec<ttf_parser::gpos::PairAdjustment<'static>>>,
}

impl GposKerning {
    fn new(data: &'static [u8]) -> GposKerning {
        let face = ttf_parser::Face::parse(data, 0).expect("game font");
        let mut lookups = Vec::new();
        if let Some(gpos) = face.tables().gpos {
            let mut indices: Vec<u16> = gpos
                .features
                .into_iter()
                .filter(|f| f.tag == ttf_parser::Tag::from_bytes(b"kern"))
                .flat_map(|f| f.lookup_indices.into_iter())
                .collect();
            indices.sort_unstable();
            indices.dedup();
            for i in indices {
                let Some(lookup) = gpos.lookups.get(i) else {
                    continue;
                };
                let pairs = lookup
                    .subtables
                    .into_iter::<ttf_parser::gpos::PositioningSubtable>()
                    .filter_map(|t| match t {
                        ttf_parser::gpos::PositioningSubtable::Pair(p) => Some(p),
                        _ => None,
                    })
                    .collect();
                lookups.push(pairs);
            }
        }
        GposKerning { face, lookups }
    }

    /// The advance adjustment between `a` and `b`, in font units: in each
    /// lookup the first subtable that covers the pair applies, and the
    /// lookups add up.
    fn units(&self, a: char, b: char) -> i32 {
        use ttf_parser::gpos::PairAdjustment;
        let (Some(ga), Some(gb)) = (self.face.glyph_index(a), self.face.glyph_index(b)) else {
            return 0;
        };
        let mut total = 0;
        for lookup in &self.lookups {
            for sub in lookup {
                let found = match sub {
                    PairAdjustment::Format1 { coverage, sets } => coverage
                        .get(ga)
                        .and_then(|i| sets.get(i))
                        .and_then(|set| set.get(gb)),
                    PairAdjustment::Format2 {
                        coverage,
                        classes,
                        matrix,
                    } => {
                        if coverage.contains(ga) {
                            matrix.get((classes.0.get(ga), classes.1.get(gb)))
                        } else {
                            None
                        }
                    }
                };
                if let Some((first, _)) = found {
                    total += i32::from(first.x_advance);
                    break;
                }
            }
        }
        total
    }

    fn kern(&self, a: char, b: char, px: f32) -> f32 {
        self.units(a, b) as f32 * px / f32::from(self.face.units_per_em())
    }
}

impl Default for Font {
    fn default() -> Self {
        Font::new()
    }
}

impl Font {
    pub fn new() -> Font {
        let mut font = Font {
            font: fontdue::Font::from_bytes(GAME_FONT, fontdue::FontSettings::default())
                .expect("game font"),
            fallback: fontdue::Font::from_bytes(FALLBACK_FONT, fontdue::FontSettings::default())
                .expect("fallback font"),
            kerning: GposKerning::new(GAME_FONT),
            layouts: Mutex::new((0, HashMap::new())),
            kerns: Mutex::default(),
            advances: Mutex::default(),
            plain: [false; 128],
        };
        font.plain = std::array::from_fn(|c| !font.char_needs_layout(c as u8 as char));
        font
    }

    /// The face (as in [`Placed::face`]) that draws `c`: the game font,
    /// the arrows, then the system's fonts.
    fn face_of(&self, c: char) -> u16 {
        if self.font.lookup_glyph_index(c) != 0 {
            0
        } else if self.fallback.lookup_glyph_index(c) != 0 {
            1
        } else {
            crate::fallback::face_for(c).map_or(0, |i| i as u16 + 2)
        }
    }

    fn face_has(&self, face: u16, c: char) -> bool {
        match face {
            0 => self.font.lookup_glyph_index(c) != 0,
            1 => self.fallback.lookup_glyph_index(c) != 0,
            n => crate::fallback::with_face(n as usize - 2, |data, index| {
                ttf_parser::Face::parse(data, index)
                    .ok()
                    .and_then(|f| f.glyph_index(c))
                    .is_some()
            })
            .unwrap_or(false),
        }
    }

    /// Whether `text` needs [`Font::layout`]: it has characters the game
    /// font and the arrows lack, or right-to-left ones.
    pub fn needs_layout(&self, text: &str) -> bool {
        text.chars().any(|c| match self.plain.get(c as usize) {
            Some(true) => false,
            _ => self.char_needs_layout(c),
        })
    }

    fn char_needs_layout(&self, c: char) -> bool {
        is_rtl(c)
            || (!c.is_control()
                && self.font.lookup_glyph_index(c) == 0
                && self.fallback.lookup_glyph_index(c) == 0)
    }

    /// `text` at `px` as a browser lays out a line of `dir="ltr"` text: the
    /// bidi algorithm puts its runs in visual order, each run is split
    /// where the font that draws it changes, and each piece is shaped
    /// (Arabic letters join, marks sit on their letters).
    pub fn layout(&self, text: &str, px: f32) -> Arc<Layout> {
        let key = (text.to_string(), px.to_bits());
        {
            let mut cache = self.layouts.lock().unwrap();
            // A font added since (the browser fetches some after the
            // start) may draw what showed as boxes.
            let generation = crate::fallback::generation();
            if cache.0 != generation {
                *cache = (generation, HashMap::new());
            }
            if let Some(l) = cache.1.get(&key) {
                return l.clone();
            }
        }
        let mut glyphs = Vec::new();
        let mut pen = 0.0;
        let info = unicode_bidi::BidiInfo::new(text, Some(unicode_bidi::Level::ltr()));
        for para in &info.paragraphs {
            let (levels, runs) = info.visual_runs(para, para.range.clone());
            for run in runs {
                let rtl = levels[run.start].is_rtl();
                // Pieces by face; spaces and punctuation stay with the
                // face before them when it has them.
                let mut pieces: Vec<(u16, std::ops::Range<usize>)> = Vec::new();
                for (i, c) in text[run.clone()].char_indices() {
                    let at = run.start + i;
                    let end = at + c.len_utf8();
                    if let Some((face, range)) = pieces.last_mut()
                        && (self.face_of(c) == *face
                            || (!c.is_alphanumeric() && self.face_has(*face, c)))
                    {
                        range.end = end;
                        continue;
                    }
                    pieces.push((self.face_of(c), at..end));
                }
                if rtl {
                    pieces.reverse();
                }
                for (face, range) in pieces {
                    let piece = &text[range];
                    pen = match face {
                        0 => shape_into(GAME_FONT, 0, 0, piece, rtl, px, pen, &mut glyphs),
                        1 => shape_into(FALLBACK_FONT, 0, 1, piece, rtl, px, pen, &mut glyphs),
                        n => crate::fallback::with_face(n as usize - 2, |data, index| {
                            let mut out = Vec::new();
                            let end = shape_into(data, index, n, piece, rtl, px, pen, &mut out);
                            (end, out)
                        })
                        .map_or(pen, |(end, out)| {
                            glyphs.extend(out);
                            end
                        }),
                    };
                }
            }
        }
        let layout = Arc::new(Layout { glyphs, width: pen });
        let mut cache = self.layouts.lock().unwrap();
        if cache.1.len() > 4096 {
            cache.1.clear();
        }
        cache.1.insert(key, layout.clone());
        layout
    }

    /// Glyph `id` of `face` at `px` pixels, its pen `phase` quarter
    /// pixels right of a pixel edge (see [`Font::rasterize_glyph`]).
    pub fn rasterize_indexed(
        &self,
        face: u16,
        id: u16,
        px: f32,
        bold: bool,
        phase: u32,
    ) -> GlyphImage {
        let (src, left4, top4) = match face {
            0 | 1 => {
                let font = if face == 0 {
                    &self.font
                } else {
                    &self.fallback
                };
                let (m, coverage) = font.rasterize_indexed(id, px * 4.0);
                (
                    coverage_image(m.width as u32, m.height as u32, &coverage),
                    m.xmin,
                    m.height as i32 + m.ymin,
                )
            }
            n => crate::fallback::with_face(n as usize - 2, |data, index| {
                ttf_parser::Face::parse(data, index)
                    .map(|f| crate::fallback::rasterize(&f, id, px * 4.0))
                    .ok()
            })
            .flatten()
            .map_or((Image::new(0, 0), 0, 0), |(image, left, top)| {
                (image, left as i32, top as i32)
            }),
        };
        let (image, left, top) = finish_glyph(src, left4, top4, px, bold, phase);
        GlyphImage {
            image,
            left,
            top,
            advance: 0.0,
        }
    }

    /// The face that draws `c`: the game font, or the fallback for the
    /// characters only it has.
    fn face(&self, c: char) -> &fontdue::Font {
        if self.font.lookup_glyph_index(c) == 0 && self.fallback.lookup_glyph_index(c) != 0 {
            &self.fallback
        } else {
            &self.font
        }
    }

    /// Ascent and descent (both positive) at `px`, from the font's
    /// horizontal header, as browsers lay out a line box.
    pub fn line_metrics(&self, px: f32) -> (f32, f32) {
        let m = self
            .font
            .horizontal_line_metrics(px)
            .expect("horizontal font");
        (m.ascent, -m.descent)
    }

    /// [`Font::line_metrics`] as Blink lays out DOM text: `SimpleFontData`
    /// rounds the ascent and descent to whole pixels.
    pub fn dom_line_metrics(&self, px: f32) -> (f32, f32) {
        let (asc, desc) = self.line_metrics(px);
        (asc.round(), desc.round())
    }

    /// The baseline of DOM text at `px` in a line box of height `line_h`
    /// whose top is `top`: Blink floors the half-leading above the text
    /// (`CalculateLeadingSpace`) and adds the rounded ascent.
    pub fn dom_baseline(&self, top: f32, line_h: f32, px: f32) -> f32 {
        let (asc, desc) = self.dom_line_metrics(px);
        top + ((line_h - (asc + desc)) / 2.0).floor() + asc
    }

    /// How far below `y` canvas puts the baseline of text drawn with
    /// `textBaseline = "middle"` at `px`: Blink centers the em box, the
    /// typographic ascent and descent scaled to add up to the size.
    pub fn middle_baseline(&self, px: f32) -> f32 {
        let face = ttf_parser::Face::parse(GAME_FONT, 0).expect("game font");
        let (asc, desc) = match (face.typographic_ascender(), face.typographic_descender()) {
            (Some(a), Some(d)) if a > d => (f32::from(a), -f32::from(d)),
            _ => (f32::from(face.ascender()), -f32::from(face.descender())),
        };
        (asc - desc) / (asc + desc) / 2.0 * px
    }

    /// Kerning between two characters at `px`.
    pub fn kern(&self, a: char, b: char, px: f32) -> f32 {
        kept(&self.kerns, (a, b, px.to_bits()), || {
            self.read_kern(a, b, px)
        })
    }

    fn read_kern(&self, a: char, b: char, px: f32) -> f32 {
        if !std::ptr::eq(self.face(a), &self.font) || !std::ptr::eq(self.face(b), &self.font) {
            return 0.0;
        }
        self.font.horizontal_kern(a, b, px).unwrap_or(0.0) + self.kerning.kern(a, b, px)
    }

    /// The advance of `c` at `px`.
    pub fn advance(&self, c: char, px: f32, _bold: bool) -> f32 {
        // Fake bold keeps the advance (canvas text upstream measures the
        // same bold or not).
        kept(&self.advances, (c, px.to_bits()), || {
            self.face(c).metrics(c, px).advance_width
        })
    }

    /// The width of `text` at `px`.
    pub fn measure(&self, text: &str, px: f32, bold: bool) -> f32 {
        if self.needs_layout(text) {
            return self.layout(text, px).width;
        }
        let mut width = 0.0;
        let mut prev = None;
        for c in text.chars() {
            if let Some(p) = prev {
                width += self.kern(p, c, px);
            }
            width += self.advance(c, px, bold);
            prev = Some(c);
        }
        width
    }

    /// `c` at `px` pixels, its pen `phase` quarter pixels right of a
    /// pixel edge. Skia on Linux positions glyphs to a quarter pixel across
    /// and puts the baseline on a pixel row, so the image comes back on the
    /// pixel grid: `left` and `top` are whole pixels, to be drawn from the
    /// pixel left of the pen.
    pub fn rasterize_glyph(&self, c: char, px: f32, bold: bool, phase: u32) -> GlyphImage {
        let (m, coverage) = self.face(c).rasterize(c, px * 4.0);
        let src = coverage_image(m.width as u32, m.height as u32, &coverage);
        let (image, left, top) =
            finish_glyph(src, m.xmin, m.height as i32 + m.ymin, px, bold, phase);
        GlyphImage {
            image,
            left,
            top,
            advance: m.advance_width / 4.0,
        }
    }
}

/// A glyph rasterized at four times its size (its left edge `left4` and
/// its top `top4` above the baseline, in those pixels) made bold if asked
/// and brought down to its size on the pixel grid, the pen `phase` quarter
/// pixels into its pixel. Fake bold strokes the outline `extra` wide (an
/// outset of half that), which at four times the size rounds to a quarter
/// pixel. Each pixel is the mean of its sixteen samples, so the coverage
/// is the exact area the outline covers.
fn finish_glyph(
    src: Image,
    left4: i32,
    top4: i32,
    px: f32,
    bold: bool,
    phase: u32,
) -> (Image, f32, f32) {
    let (src, left4, top4) = if bold {
        // The outset falls between two whole sample widths: mix the two.
        let outset = fake_bold_extra(px) / 2.0 * 4.0;
        let r0 = outset.floor() as u32;
        let t = outset - r0 as f32;
        let r = r0 + 1;
        let (outer, inner) = (dilate(&src, r), dilate(&src, r0));
        let mut mixed = outer;
        for y in 0..inner.height {
            for x in 0..inner.width {
                let o = (((y + 1) * mixed.width + x + 1) * 4) as usize;
                let a = inner.data[((y * inner.width + x) * 4 + 3) as usize] as f32;
                let b = mixed.data[o + 3] as f32;
                let v = (a + (b - a) * t).round() as u8;
                mixed.data[o..o + 4].copy_from_slice(&[v; 4]);
            }
        }
        // The ring only the outer one covers.
        for y in 0..mixed.height {
            for x in 0..mixed.width {
                if x >= 1 && y >= 1 && x <= inner.width && y <= inner.height {
                    continue;
                }
                let o = ((y * mixed.width + x) * 4) as usize;
                let v = (mixed.data[o + 3] as f32 * t).round() as u8;
                mixed.data[o..o + 4].copy_from_slice(&[v; 4]);
            }
        }
        (mixed, left4 - r as i32, top4 + r as i32)
    } else {
        (src, left4, top4)
    };
    if src.width == 0 || src.height == 0 {
        return (Image::new(0, 0), 0.0, 0.0);
    }
    let left4 = left4 + phase as i32;
    let pad_l = left4.rem_euclid(4) as u32;
    let pad_t = (-top4).rem_euclid(4) as u32;
    let w = (src.width + pad_l).div_ceil(4);
    let h = (src.height + pad_t).div_ceil(4);
    let mut out = Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0u32;
            for dy in 0..4 {
                let sy = (y * 4 + dy) as i64 - pad_t as i64;
                if sy < 0 || sy >= src.height as i64 {
                    continue;
                }
                for dx in 0..4 {
                    let sx = (x * 4 + dx) as i64 - pad_l as i64;
                    if sx < 0 || sx >= src.width as i64 {
                        continue;
                    }
                    sum += src.data[((sy as u32 * src.width + sx as u32) * 4 + 3) as usize] as u32;
                }
            }
            let a = ((sum + 8) / 16) as u8;
            let o = ((y * w + x) * 4) as usize;
            out.data[o..o + 4].copy_from_slice(&[a; 4]);
        }
    }
    let left = (left4 - pad_l as i32) / 4;
    let top = (top4 + pad_t as i32) / 4;
    (out, left as f32, top as f32)
}

fn coverage_image(w: u32, h: u32, coverage: &[u8]) -> Image {
    let mut image = Image::new(w, h);
    for (px, &a) in image.data.as_chunks_mut::<4>().0.iter_mut().zip(coverage) {
        px.copy_from_slice(&[a, a, a, a]);
    }
    image
}

/// Grows the coverage by `r` pixels with a round max filter.
fn dilate(src: &Image, r: u32) -> Image {
    let w = src.width + 2 * r;
    let h = src.height + 2 * r;
    let mut out = Image::new(w, h);
    let ri = r as i64;
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let mut best = 0u8;
            for dy in -ri..=ri {
                for dx in -ri..=ri {
                    if dx * dx + dy * dy > ri * ri {
                        continue;
                    }
                    let sx = x - ri + dx;
                    let sy = y - ri + dy;
                    if sx >= 0 && sy >= 0 && (sx as u32) < src.width && (sy as u32) < src.height {
                        best = best
                            .max(src.data[((sy as u32 * src.width + sx as u32) * 4) as usize + 3]);
                    }
                }
            }
            let o = ((y as u32 * w + x as u32) * 4) as usize;
            out.data[o..o + 4].copy_from_slice(&[best; 4]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_tables_keep_the_ends_and_thicken_light_text() {
        for b in 0..8 {
            let t = coverage_table(b);
            assert_eq!((t[0], t[255]), (0, 255));
        }
        assert_eq!(luminance_bucket([1.0; 3]), 7);
        assert_eq!(luminance_bucket([0.0; 3]), 0);
        // White text is drawn heavier, dark text near as rasterized.
        assert!(coverage_table(7)[128] > 138);
        assert!(coverage_table(0)[128] < coverage_table(7)[128]);
        assert!(coverage_table(0)[128].abs_diff(128) < 20);
    }

    #[test]
    fn glyphs_come_on_the_pixel_grid_and_move_with_the_phase() {
        let font = Font::new();
        let centroid = |g: &GlyphImage| {
            let (mut sum, mut moment) = (0.0, 0.0);
            for y in 0..g.image.height {
                for x in 0..g.image.width {
                    let a = g.image.data[((y * g.image.width + x) * 4 + 3) as usize] as f64;
                    sum += a;
                    moment += a * (x as f64 + g.left as f64);
                }
            }
            moment / sum
        };
        for bold in [false, true] {
            let g0 = font.rasterize_glyph('H', 16.416, bold, 0);
            assert_eq!(g0.left.fract(), 0.0);
            assert_eq!(g0.top.fract(), 0.0);
            for phase in 1..4 {
                let g = font.rasterize_glyph('H', 16.416, bold, phase);
                let shift = centroid(&g) - centroid(&g0);
                assert!(
                    (shift - phase as f64 / 4.0).abs() < 0.03,
                    "phase {phase}: {shift}"
                );
            }
        }
    }

    #[test]
    fn the_arrow_comes_from_the_fallback() {
        let font = Font::new();
        let g = font.rasterize_glyph('→', 20.0, false, 0);
        assert!(g.advance > 5.0 && g.image.width > 5);
        assert_eq!(font.kern('x', '→', 20.0), 0.0);
    }

    #[test]
    fn kerning_comes_from_gpos_as_in_a_browser() {
        // Chrome's widths of upstream's settings sidebar buttons' labels
        // (button width less its 1.4rem + 2px padding) at 19.152px.
        let font = Font::new();
        for (text, chrome) in [("ABOUT THIS GAME", 154.12), ("PRIVACY POLICY", 136.55)] {
            let w = font.measure(text, 19.152, false);
            assert!((w - chrome).abs() < 0.2, "{text}: {w} vs {chrome}");
        }
        assert!(font.kern('A', 'V', 20.0) < 0.0);
    }

    #[test]
    fn measures_and_rasterizes() {
        let font = Font::new();
        let w = font.measure("Deliver", 10.0, false);
        assert!(w > 25.0 && w < 45.0, "{w}");
        // Fake bold keeps advances.
        assert_eq!(font.measure("Deliver", 10.0, true), w);
        let g = font.rasterize_glyph('A', 20.0, false, 0);
        assert!(g.image.width > 5 && g.image.height > 10);
        assert!(g.top > 10.0);
        let b = font.rasterize_glyph('A', 20.0, true, 0);
        assert!(b.image.width >= g.image.width);
        let sum = |i: &Image| i.data.iter().step_by(4).map(|&a| a as u32).sum::<u32>();
        assert!(sum(&b.image) > sum(&g.image), "bold glyphs are heavier");
    }

    /// Whether this machine has a font for `c` (the system's fonts draw
    /// what the game font lacks).
    fn system_has(c: char) -> bool {
        let found = crate::fallback::face_for(c).is_some();
        if !found {
            eprintln!("no system font for {c:?}: skipped");
        }
        found
    }

    #[test]
    fn latin_text_keeps_the_simple_path() {
        let font = Font::new();
        assert!(!font.needs_layout("Deliver 40 shapes →"));
        assert!(font.needs_layout("你好"));
        assert!(font.needs_layout("שלום"));
        assert!(font.needs_layout("Привет") == (font.font.lookup_glyph_index('П') == 0));
    }

    #[test]
    fn han_text_is_drawn_with_a_system_font() {
        if !system_has('你') {
            return;
        }
        let font = Font::new();
        let layout = font.layout("开始 你好", 20.0);
        assert_eq!(layout.glyphs.len(), 5);
        assert!(layout.glyphs.iter().filter(|g| g.face >= 2).count() >= 4);
        // Left to right, each wider than the last.
        assert!(layout.glyphs.windows(2).all(|w| w[0].x < w[1].x));
        assert!(layout.width > 70.0, "{}", layout.width);
        assert_eq!(font.measure("开始 你好", 20.0, false), layout.width);
        let g = layout.glyphs[0];
        let image = font.rasterize_indexed(g.face, g.id, 20.0, false, 0).image;
        assert!(image.width > 10 && image.height > 10);
        let bold = font.rasterize_indexed(g.face, g.id, 20.0, true, 0).image;
        let sum = |i: &Image| i.data.iter().step_by(4).map(|&a| a as u32).sum::<u32>();
        assert!(sum(&bold) > sum(&image));
    }

    #[test]
    fn arabic_letters_join_and_run_right_to_left() {
        if !system_has('س') {
            return;
        }
        let font = Font::new();
        let rightmost = |text: &str| {
            let l = font.layout(text, 20.0);
            l.glyphs
                .iter()
                .max_by(|a, b| a.x.total_cmp(&b.x))
                .copied()
                .unwrap()
        };
        // The first letter is at the right, in its joining (initial) form,
        // not the form it has alone.
        let salam = rightmost("سلام");
        assert_eq!(salam.id, rightmost("سل").id);
        assert_ne!(salam.id, rightmost("س").id);
        // Latin before Arabic in a left-to-right line keeps its place.
        let mixed = font.layout("ok سلام", 20.0);
        assert_eq!(mixed.glyphs[0].face, 0);
        assert_eq!(mixed.glyphs.last().unwrap().id, salam.id);
    }

    #[test]
    fn hebrew_runs_right_to_left() {
        if !system_has('ש') {
            return;
        }
        let font = Font::new();
        let shalom = font.layout("שלום", 20.0);
        let mem = font.layout("ם", 20.0).glyphs[0].id;
        let shin = font.layout("ש", 20.0).glyphs[0].id;
        assert_eq!(shalom.glyphs.first().unwrap().id, mem);
        assert_eq!(shalom.glyphs.last().unwrap().id, shin);
    }
}
