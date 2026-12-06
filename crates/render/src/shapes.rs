//! Shape items drawn the way upstream's `internalGenerateShapeBuffer`
//! draws them on a canvas: a faint background circle, then each layer's
//! quadrants (rect, circle, star, windmill) smaller per layer, filled with
//! the color and outlined.

use shapez_sim::{Color, Shape, SubShape};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::image::Image;

/// `enumColorsToHexCode`.
pub fn color_hex(color: Color) -> u32 {
    match color {
        Color::Red => 0xff666a,
        Color::Green => 0x78ff66,
        Color::Blue => 0x66a7ff,
        Color::Yellow => 0xfcf52a,
        Color::Purple => 0xdd66ff,
        Color::Cyan => 0x00fcff,
        Color::White => 0xffffff,
        Color::Uncolored => 0xaaaaaa,
    }
}

/// `THEME.items`: the outline and the circle behind a shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ItemTheme {
    pub outline: u32,
    /// RGBA, alpha 0..255.
    pub circle_background: [u8; 4],
}

impl ItemTheme {
    /// themes/light.json: `#55575a`, `rgba(40, 50, 65, 0.1)`.
    pub const LIGHT: ItemTheme = ItemTheme {
        outline: 0x55575a,
        circle_background: [40, 50, 65, 26],
    };
    /// themes/dark.json: `#111418`, `rgba(20, 30, 40, 0.3)`.
    pub const DARK: ItemTheme = ItemTheme {
        outline: 0x111418,
        circle_background: [20, 30, 40, 77],
    };
}

/// `outlineWidth`, the same in both themes.
const OUTLINE_WIDTH: f32 = 0.75;

/// `arrayQuadrantIndexToOffset`: tr, br, bl, tl.
const QUADRANT_OFFSET: [(f32, f32); 4] = [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)];

fn paint(rgb: u32, alpha: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, alpha);
    p.anti_alias = true;
    p
}

/// The shape drawn into a `size` x `size` image, in the light theme.
pub fn rasterize_shape(shape: &Shape, size: u32) -> Image {
    rasterize_shape_themed(shape, size, &ItemTheme::LIGHT)
}

/// The shape drawn into a `size` x `size` image with `theme`'s outline and
/// circle.
pub fn rasterize_shape_themed(shape: &Shape, size: u32, theme: &ItemTheme) -> Image {
    let mut pixmap = Pixmap::new(size, size).expect("shape pixmap");
    let s = size as f32;
    // translate(w/2, h/2); scale(w/23, h/23)
    let base = Transform::from_translate(s / 2.0, s / 2.0).pre_scale(s / 23.0, s / 23.0);

    let quadrant_size = 10.0f32;
    let half = quadrant_size / 2.0;

    let mut bg = paint(0, 0);
    let [r, g, b, a] = theme.circle_background;
    bg.set_color_rgba8(r, g, b, a);
    if let Some(circle) = PathBuilder::from_circle(0.0, 0.0, quadrant_size * 1.15) {
        pixmap.fill_path(&circle, &bg, FillRule::Winding, base, None);
    }

    let stroke = Stroke {
        width: OUTLINE_WIDTH,
        ..Stroke::default()
    };
    let outline = paint(theme.outline, 255);

    for (layer_index, layer) in shape.layers().iter().enumerate() {
        let layer_scale = (0.9 - layer_index as f32 * 0.22).max(0.1);
        for (quadrant_index, quadrant) in layer.iter().enumerate() {
            let Some(part) = quadrant else { continue };
            let (ox, oy) = QUADRANT_OFFSET[quadrant_index];
            let transform = base
                .pre_translate(ox * half, oy * half)
                .pre_rotate(quadrant_index as f32 * 90.0);
            let dims = quadrant_size * layer_scale;
            let mut pb = PathBuilder::new();
            match part.sub {
                SubShape::Rect => {
                    pb.move_to(-half, half - dims);
                    pb.line_to(-half + dims, half - dims);
                    pb.line_to(-half + dims, half);
                    pb.line_to(-half, half);
                    pb.close();
                }
                SubShape::Star | SubShape::Windmill => {
                    let (x0, y0) = (-half, half - dims);
                    let inwards = dims * 0.4;
                    pb.move_to(x0, y0 + inwards);
                    pb.line_to(x0 + dims, y0);
                    if part.sub == SubShape::Star {
                        pb.line_to(x0 + dims - inwards, y0 + dims);
                    } else {
                        pb.line_to(x0 + dims, y0 + dims);
                    }
                    pb.line_to(x0, y0 + dims);
                    pb.close();
                }
                SubShape::Circle => {
                    // moveTo(-h, h); arc(-h, h, r, -PI/2, 0); closePath.
                    let r = quadrant_size * layer_scale;
                    let (cx, cy) = (-half, half);
                    pb.move_to(cx, cy);
                    pb.line_to(cx, cy - r);
                    // A quarter circle from straight up to straight right,
                    // clockwise on screen, as one cubic.
                    let k = 0.552_284_8 * r;
                    pb.cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
                    pb.close();
                }
            }
            let Some(path) = pb.finish() else { continue };
            pixmap.fill_path(
                &path,
                &paint(color_hex(part.color), 255),
                FillRule::Winding,
                transform,
                None,
            );
            pixmap.stroke_path(&path, &outline, &stroke, transform, None);
        }
    }

    Image {
        width: size,
        height: size,
        data: pixmap.take(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_quadrants_where_upstream_does() {
        // A red rect in the top right quadrant only.
        let shape = Shape::parse("Rr------").unwrap();
        let img = rasterize_shape(&shape, 92);
        // 92 / 23 = 4 px per unit: the rect spans x 0..9, y -9..0 units
        // from the center, i.e. pixels 46..82 and 10..46.
        let inside = img.pixel(64, 28);
        assert_eq!(inside, [0xff, 0x66, 0x6a, 0xff]);
        // The bottom left quadrant only has the background circle.
        let empty = img.pixel(30, 62);
        assert_eq!(empty[3], 26);
        // Outside the circle: transparent.
        assert_eq!(img.pixel(1, 1)[3], 0);
    }

    #[test]
    fn upper_layers_are_smaller() {
        let one = rasterize_shape(&Shape::parse("CuCuCuCu").unwrap(), 92);
        let two = rasterize_shape(&Shape::parse("CuCuCuCu:RbRbRbRb").unwrap(), 92);
        // Inside the top right quadrant, covered by the top layer's blue rects.
        assert_eq!(two.pixel(56, 36)[2], 0xff);
        assert_ne!(one.pixel(56, 36), two.pixel(56, 36));
        // Near the rim only the lower layer shows.
        assert_eq!(one.pixel(46, 12), two.pixel(46, 12));
    }

    #[test]
    fn the_dark_theme_darkens_the_circle_and_outline() {
        let shape = Shape::parse("Rr------").unwrap();
        let light = rasterize_shape(&shape, 92);
        let dark = rasterize_shape_themed(&shape, 92, &ItemTheme::DARK);
        // rgba(20, 30, 40, 0.3) behind the empty quadrants.
        assert_eq!(dark.pixel(30, 62)[3], 77);
        // The rect's fill is the same; its outline (#111418) is darker.
        assert_eq!(dark.pixel(64, 28), light.pixel(64, 28));
        let edge = |img: &Image| (0..92).map(|x| img.pixel(x, 46)[0] as u32).sum::<u32>();
        assert!(edge(&dark) < edge(&light));
    }
}
