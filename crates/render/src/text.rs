//! Text: glyphs rasterized with fontdue from the game font and cached in
//! the atlas per pixel size, laid out with the font's advances and
//! kerning. Canvas "bold" on a regular-only font is synthetic in browsers;
//! [`rasterize_glyph`] emboldens the same way (a stroke a fraction of the
//! font size wide, per Skia's fake-bold table).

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
        Font {
            font: fontdue::Font::from_bytes(GAME_FONT, fontdue::FontSettings::default())
                .expect("game font"),
            fallback: fontdue::Font::from_bytes(FALLBACK_FONT, fontdue::FontSettings::default())
                .expect("fallback font"),
            kerning: GposKerning::new(GAME_FONT),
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

    /// Kerning between two characters at `px`.
    pub fn kern(&self, a: char, b: char, px: f32) -> f32 {
        if !std::ptr::eq(self.face(a), &self.font) || !std::ptr::eq(self.face(b), &self.font) {
            return 0.0;
        }
        self.font.horizontal_kern(a, b, px).unwrap_or(0.0) + self.kerning.kern(a, b, px)
    }

    /// The advance of `c` at `px`.
    pub fn advance(&self, c: char, px: f32, _bold: bool) -> f32 {
        // Fake bold keeps the advance (canvas text upstream measures the
        // same bold or not).
        self.face(c).metrics(c, px).advance_width
    }

    /// The width of `text` at `px`.
    pub fn measure(&self, text: &str, px: f32, bold: bool) -> f32 {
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

    /// `c` at `px` pixels.
    pub fn rasterize_glyph(&self, c: char, px: f32, bold: bool) -> GlyphImage {
        if !bold {
            let (m, coverage) = self.face(c).rasterize(c, px);
            return GlyphImage {
                image: coverage_image(m.width as u32, m.height as u32, &coverage),
                left: m.xmin as f32,
                top: (m.height as i32 + m.ymin) as f32,
                advance: m.advance_width,
            };
        }
        // Skia strokes the outline `extra` wide (an outset of half that) and
        // keeps the advance. Rasterize at four times the size so the outset
        // rounds to a quarter pixel, dilate, then halve twice.
        let outset = fake_bold_extra(px) / 2.0;
        let (m, coverage) = self.face(c).rasterize(c, px * 4.0);
        let r = (outset * 4.0).round().max(1.0) as u32;
        let src = coverage_image(m.width as u32, m.height as u32, &coverage);
        let image = dilate(&src, r).half().half();
        GlyphImage {
            image,
            left: (m.xmin as f32 - r as f32) / 4.0,
            top: ((m.height as i32 + m.ymin) as f32 + r as f32) / 4.0,
            advance: m.advance_width / 4.0,
        }
    }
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
    fn the_arrow_comes_from_the_fallback() {
        let font = Font::new();
        let g = font.rasterize_glyph('→', 20.0, false);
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
        let g = font.rasterize_glyph('A', 20.0, false);
        assert!(g.image.width > 5 && g.image.height > 10);
        assert!(g.top > 10.0);
        let b = font.rasterize_glyph('A', 20.0, true);
        assert!(b.image.width >= g.image.width);
        let sum = |i: &Image| i.data.iter().step_by(4).map(|&a| a as u32).sum::<u32>();
        assert!(sum(&b.image) > sum(&g.image), "bold glyphs are heavier");
    }
}
