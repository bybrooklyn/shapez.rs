//! Text: glyphs rasterized with fontdue from the game font and cached in
//! the atlas per pixel size, laid out with the font's advances and
//! kerning. Canvas "bold" on a regular-only font is synthetic in browsers;
//! [`rasterize_glyph`] emboldens the same way (a stroke a fraction of the
//! font size wide, per Skia's fake-bold table).

use crate::image::Image;

/// The game font: upstream's `GameFont.woff2` is Barlow Regular (SIL Open
/// Font License 1.1), converted to TTF.
pub const GAME_FONT: &[u8] = include_bytes!("../assets/fonts/Barlow-Regular.ttf");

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

/// Skia's fake-bold outset as a fraction of the size: 1/24 at 9px and
/// below, 1/32 at 36px and above, linear in between.
pub fn fake_bold_extra(px: f32) -> f32 {
    let t = ((px - 9.0) / 27.0).clamp(0.0, 1.0);
    px * (1.0 / 24.0 + (1.0 / 32.0 - 1.0 / 24.0) * t)
}

/// The game font.
pub struct Font {
    font: fontdue::Font,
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
        }
    }

    /// Kerning between two characters at `px`.
    pub fn kern(&self, a: char, b: char, px: f32) -> f32 {
        self.font.horizontal_kern(a, b, px).unwrap_or(0.0)
    }

    /// The advance of `c` at `px`, including the bold outset.
    pub fn advance(&self, c: char, px: f32, bold: bool) -> f32 {
        let m = self.font.metrics(c, px);
        m.advance_width + if bold { fake_bold_extra(px) } else { 0.0 }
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
            let (m, coverage) = self.font.rasterize(c, px);
            return GlyphImage {
                image: coverage_image(m.width as u32, m.height as u32, &coverage),
                left: m.xmin as f32,
                top: (m.height as i32 + m.ymin) as f32,
                advance: m.advance_width,
            };
        }
        // Rasterize at twice the size, dilate by the outset, halve.
        let extra = fake_bold_extra(px);
        let (m, coverage) = self.font.rasterize(c, px * 2.0);
        let r = (extra).round().max(1.0) as u32;
        let src = coverage_image(m.width as u32, m.height as u32, &coverage);
        let dilated = dilate(&src, r);
        let half = dilated.half();
        GlyphImage {
            image: half,
            left: (m.xmin as f32 - r as f32) / 2.0,
            top: ((m.height as i32 + m.ymin) as f32 + r as f32) / 2.0,
            advance: m.advance_width / 2.0 + extra,
        }
    }
}

fn coverage_image(w: u32, h: u32, coverage: &[u8]) -> Image {
    let mut image = Image::new(w, h);
    for (px, &a) in image.data.chunks_exact_mut(4).zip(coverage) {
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
    fn measures_and_rasterizes() {
        let font = Font::new();
        let w = font.measure("Deliver", 10.0, false);
        assert!(w > 25.0 && w < 45.0, "{w}");
        assert!(font.measure("Deliver", 10.0, true) > w);
        let g = font.rasterize_glyph('A', 20.0, false);
        assert!(g.image.width > 5 && g.image.height > 10);
        assert!(g.top > 10.0);
        let b = font.rasterize_glyph('A', 20.0, true);
        assert!(b.image.width >= g.image.width);
        let sum = |i: &Image| i.data.iter().step_by(4).map(|&a| a as u32).sum::<u32>();
        assert!(sum(&b.image) > sum(&g.image), "bold glyphs are heavier");
    }
}
