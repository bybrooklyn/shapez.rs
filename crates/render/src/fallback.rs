//! `font-family: "GameFont", sans-serif`: what the game font has no glyph
//! for, a browser draws with the system's fonts. This finds those fonts
//! (`fontdb`), picks one per character in the order a browser's fallback
//! would for the page's `lang` (Han characters in the Chinese, Japanese or
//! Korean font that language expects), and draws their glyphs from the
//! outlines.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::image::Image;

/// The families tried first for every language: the systems' default
/// sans-serif fonts, which cover Latin, Greek and Cyrillic.
const SANS: &[&str] = &[
    "Segoe UI",
    "Arial",
    "Helvetica Neue",
    "Helvetica",
    "Noto Sans",
    "DejaVu Sans",
    "Liberation Sans",
];

const ARABIC: &[&str] = &[
    "Segoe UI",
    "Tahoma",
    "Geeza Pro",
    "Noto Sans Arabic",
    "Noto Naskh Arabic",
    "DejaVu Sans",
];

const HEBREW: &[&str] = &[
    "Segoe UI",
    "Arial",
    "Arial Hebrew",
    "Noto Sans Hebrew",
    "DejaVu Sans",
];

const SC: &[&str] = &[
    "Microsoft YaHei",
    "PingFang SC",
    "Noto Sans CJK SC",
    "Noto Sans SC",
    "Source Han Sans SC",
    "WenQuanYi Zen Hei",
];
const TC: &[&str] = &[
    "Microsoft JhengHei",
    "PingFang TC",
    "Noto Sans CJK TC",
    "Noto Sans TC",
    "Source Han Sans TC",
    "WenQuanYi Zen Hei",
];
const JP: &[&str] = &[
    "Yu Gothic",
    "Meiryo",
    "Hiragino Sans",
    "Hiragino Kaku Gothic ProN",
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "Source Han Sans JP",
];
const KR: &[&str] = &[
    "Malgun Gothic",
    "Apple SD Gothic Neo",
    "Noto Sans CJK KR",
    "Noto Sans KR",
    "Source Han Sans KR",
    "NanumGothic",
];

/// The families in the order tried for language file `lang`.
fn families(lang: &str) -> Vec<&'static str> {
    let cjk: [&[&str]; 4] = match lang {
        "zh-CN" => [SC, TC, JP, KR],
        "zh-TW" => [TC, SC, JP, KR],
        "ja" => [JP, SC, TC, KR],
        "kor" => [KR, JP, SC, TC],
        _ => [SC, JP, TC, KR],
    };
    let mut out: Vec<&str> = Vec::new();
    let mut add = |list: &[&'static str]| {
        for f in list {
            if !out.contains(f) {
                out.push(f);
            }
        }
    };
    if matches!(lang, "zh-CN" | "zh-TW" | "ja" | "kor") {
        add(cjk[0]);
    }
    add(SANS);
    add(ARABIC);
    add(HEBREW);
    for list in cjk {
        add(list);
    }
    out
}

struct Fonts {
    db: fontdb::Database,
    /// The faces handed out, by index.
    faces: Vec<fontdb::ID>,
    /// The candidate faces for a language, in order.
    order: HashMap<String, Vec<fontdb::ID>>,
    /// The face index picked for a character in a language.
    by_char: HashMap<(String, char), Option<usize>>,
}

fn fonts() -> &'static Mutex<Fonts> {
    static FONTS: OnceLock<Mutex<Fonts>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        Mutex::new(Fonts {
            db,
            faces: Vec::new(),
            order: HashMap::new(),
            by_char: HashMap::new(),
        })
    })
}

fn has_glyph(db: &fontdb::Database, id: fontdb::ID, c: char) -> bool {
    db.with_face_data(id, |data, index| {
        ttf_parser::Face::parse(data, index)
            .ok()
            .and_then(|f| f.glyph_index(c))
            .is_some()
    })
    .unwrap_or(false)
}

/// The system face that draws `c` in the current language, as an index
/// for [`with_face`]; `None` when no font on the system has it.
pub fn face_for(c: char) -> Option<usize> {
    let lang = crate::translations::current_file();
    let mut guard = fonts().lock().unwrap();
    let f = &mut *guard;
    if let Some(found) = f.by_char.get(&(lang.clone(), c)) {
        return *found;
    }
    if !f.order.contains_key(&lang) {
        let mut order = Vec::new();
        for family in families(&lang) {
            let query = fontdb::Query {
                families: &[fontdb::Family::Name(family)],
                weight: fontdb::Weight::NORMAL,
                stretch: fontdb::Stretch::Normal,
                style: fontdb::Style::Normal,
            };
            if let Some(id) = f.db.query(&query)
                && !order.contains(&id)
            {
                order.push(id);
            }
        }
        f.order.insert(lang.clone(), order);
    }
    let picked = f.order[&lang]
        .iter()
        .copied()
        .find(|&id| has_glyph(&f.db, id, c))
        // The last resort: any regular face that has it.
        .or_else(|| {
            f.db.faces()
                .filter(|face| face.style == fontdb::Style::Normal)
                .map(|face| face.id)
                .find(|&id| has_glyph(&f.db, id, c))
        });
    let index = picked.map(|id| match f.faces.iter().position(|&i| i == id) {
        Some(i) => i,
        None => {
            f.faces.push(id);
            f.faces.len() - 1
        }
    });
    f.by_char.insert((lang, c), index);
    index
}

/// Runs `f` on system face `index`'s data and collection index.
pub fn with_face<R>(index: usize, f: impl FnOnce(&[u8], u32) -> R) -> Option<R> {
    let guard = fonts().lock().unwrap();
    let id = *guard.faces.get(index)?;
    guard.db.with_face_data(id, f)
}

/// Glyph `id` of `face` filled at `px` pixels per em: white coverage, the
/// image's left edge from the pen and its top above the baseline.
pub fn rasterize(face: &ttf_parser::Face, id: u16, px: f32) -> (Image, f32, f32) {
    let gid = ttf_parser::GlyphId(id);
    let scale = px / f32::from(face.units_per_em());
    let Some(bbox) = face.glyph_bounding_box(gid) else {
        return (Image::new(0, 0), 0.0, 0.0);
    };
    let x0 = (f32::from(bbox.x_min) * scale).floor();
    let x1 = (f32::from(bbox.x_max) * scale).ceil();
    let top = (f32::from(bbox.y_max) * scale).ceil();
    let bottom = (f32::from(bbox.y_min) * scale).floor();
    let (w, h) = ((x1 - x0) as u32 + 2, (top - bottom) as u32 + 2);
    struct Builder {
        path: tiny_skia::PathBuilder,
        scale: f32,
        x0: f32,
        top: f32,
    }
    impl Builder {
        fn p(&self, x: f32, y: f32) -> (f32, f32) {
            (
                x * self.scale - self.x0 + 1.0,
                self.top - y * self.scale + 1.0,
            )
        }
    }
    impl ttf_parser::OutlineBuilder for Builder {
        fn move_to(&mut self, x: f32, y: f32) {
            let (x, y) = self.p(x, y);
            self.path.move_to(x, y);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            let (x, y) = self.p(x, y);
            self.path.line_to(x, y);
        }
        fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
            let (x1, y1) = self.p(x1, y1);
            let (x, y) = self.p(x, y);
            self.path.quad_to(x1, y1, x, y);
        }
        fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
            let (x1, y1) = self.p(x1, y1);
            let (x2, y2) = self.p(x2, y2);
            let (x, y) = self.p(x, y);
            self.path.cubic_to(x1, y1, x2, y2, x, y);
        }
        fn close(&mut self) {
            self.path.close();
        }
    }
    let mut b = Builder {
        path: tiny_skia::PathBuilder::new(),
        scale,
        x0,
        top,
    };
    if face.outline_glyph(gid, &mut b).is_none() {
        return (Image::new(0, 0), 0.0, 0.0);
    }
    let (Some(path), Some(mut pixmap)) = (b.path.finish(), tiny_skia::Pixmap::new(w, h)) else {
        return (Image::new(0, 0), 0.0, 0.0);
    };
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );
    let mut image = Image::new(w, h);
    for (dst, src) in image
        .data
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(pixmap.data().as_chunks::<4>().0)
    {
        *dst = [src[3]; 4];
    }
    (image, x0 - 1.0, top + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn han_characters_follow_the_language() {
        let order = families("ja");
        assert_eq!(order[0], "Yu Gothic");
        let order = families("de");
        assert_eq!(order[0], "Segoe UI");
        assert!(order.contains(&"Noto Sans CJK KR"));
    }
}
