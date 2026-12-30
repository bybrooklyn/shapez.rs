//! Canonical shape representation and transforms.
//!
//! Faithful port of the *logic* in upstream `src/js/game/shape_definition.js`
//! (shapez-community-edition @ fb1717a). The upstream rendering methods live in
//! the renderer crate; this module is the headless, allocation-free model that
//! the simulation and save pipeline depend on.
//!
//! A shape has 1..=4 layers (bottom to top). Each layer has four quadrants in
//! the fixed order TR, BR, BL, TL (indices 0,1,2,3 upstream). Each quadrant is
//! either empty or a [`Part`] (a sub-shape + a [`Color`]).
//!
//! The canonical textual identity is the *short key* (e.g. `CuCuCuCu`,
//! `RrRgRbRy:CwCwCwCw`), identical to upstream `getHash()` / `fromShortKey()`.
//! This is the compatibility boundary used in saves, blueprints and the HUB.
//!
//! The in-memory form packs each quadrant into six bits (empty, or one of
//! four sub-shapes times eight colors), three bytes a layer, plus a layer
//! count: 13 bytes, `Copy`, with no heap allocation, so a shape rides a
//! conveyor belt as a small plain value. [`Shape::layers`] unpacks it.

use crate::color::Color;
use core::fmt;

/// The four sub-shapes that can occupy a quadrant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum SubShape {
    Rect,
    Circle,
    Star,
    Windmill,
}

impl SubShape {
    pub const ALL: [SubShape; 4] = [
        SubShape::Rect,
        SubShape::Circle,
        SubShape::Star,
        SubShape::Windmill,
    ];

    /// Upstream shortcode: R / C / S / W.
    pub const fn shortcode(self) -> char {
        match self {
            SubShape::Rect => 'R',
            SubShape::Circle => 'C',
            SubShape::Star => 'S',
            SubShape::Windmill => 'W',
        }
    }

    pub const fn from_shortcode(c: char) -> Option<SubShape> {
        Some(match c {
            'R' => SubShape::Rect,
            'C' => SubShape::Circle,
            'S' => SubShape::Star,
            'W' => SubShape::Windmill,
            _ => return None,
        })
    }
}

/// A single filled quadrant: a sub-shape with a color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Part {
    pub sub: SubShape,
    pub color: Color,
}

impl Part {
    pub const fn new(sub: SubShape, color: Color) -> Part {
        Part { sub, color }
    }
}

/// A quadrant is either empty or filled.
pub type Quadrant = Option<Part>;

/// One layer: quadrants in order [TR, BR, BL, TL].
pub type Layer = [Quadrant; 4];

/// Maximum number of layers a legal shape can have.
pub const MAX_LAYERS: usize = 4;

const EMPTY_LAYER: Layer = [None, None, None, None];

/// Error returned when parsing a malformed short key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseShapeError {
    /// A layer segment was not exactly 8 characters.
    BadLayerLength { layer: usize, len: usize },
    /// A shape shortcode character was not R/C/S/W/`-`.
    BadSubShape { layer: usize, quad: usize, ch: char },
    /// A color shortcode character was not a valid color (or `-`).
    BadColor { layer: usize, quad: usize, ch: char },
    /// A filled sub-shape was paired with an empty (`-`) color, or vice versa.
    MismatchedEmpty { layer: usize, quad: usize },
    /// Zero layers, or more than [`MAX_LAYERS`].
    BadLayerCount { count: usize },
    /// A layer had no filled quadrants (not allowed in a valid shape).
    EmptyLayer { layer: usize },
}

impl fmt::Display for ParseShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseShapeError::BadLayerLength { layer, len } => {
                write!(f, "layer {layer}: expected 8 chars, got {len}")
            }
            ParseShapeError::BadSubShape { layer, quad, ch } => {
                write!(f, "layer {layer} quad {quad}: invalid sub-shape '{ch}'")
            }
            ParseShapeError::BadColor { layer, quad, ch } => {
                write!(f, "layer {layer} quad {quad}: invalid color '{ch}'")
            }
            ParseShapeError::MismatchedEmpty { layer, quad } => {
                write!(f, "layer {layer} quad {quad}: mismatched empty shape/color")
            }
            ParseShapeError::BadLayerCount { count } => {
                write!(f, "shape must have 1..=4 layers, got {count}")
            }
            ParseShapeError::EmptyLayer { layer } => {
                write!(f, "layer {layer} has no filled quadrants")
            }
        }
    }
}

impl core::error::Error for ParseShapeError {}

/// A canonical shapez shape: up to four layers, each with four quadrants.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shape {
    /// Per layer, its quadrants packed by [`pack_layer`]; zero past `len`.
    packed: [[u8; 3]; MAX_LAYERS],
    len: u8,
}

/// A quadrant in six bits: 0 when empty, else 1 + sub-shape * 8 + color.
const fn pack_quadrant(q: Quadrant) -> u32 {
    match q {
        None => 0,
        Some(p) => 1 + (p.sub as u32) * 8 + p.color as u32,
    }
}

const fn unpack_quadrant(bits: u32) -> Quadrant {
    if bits == 0 {
        return None;
    }
    let v = bits - 1;
    Some(Part {
        sub: SubShape::ALL[(v / 8) as usize],
        color: Color::ALL[(v % 8) as usize],
    })
}

const fn pack_layer(layer: &Layer) -> [u8; 3] {
    let v = pack_quadrant(layer[0])
        | pack_quadrant(layer[1]) << 6
        | pack_quadrant(layer[2]) << 12
        | pack_quadrant(layer[3]) << 18;
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

const fn unpack_layer(b: [u8; 3]) -> Layer {
    let v = b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16;
    [
        unpack_quadrant(v & 63),
        unpack_quadrant(v >> 6 & 63),
        unpack_quadrant(v >> 12 & 63),
        unpack_quadrant(v >> 18 & 63),
    ]
}

/// A shape's layers, unpacked: derefs to the layers bottom to top.
#[derive(Debug, Clone, Copy)]
pub struct Layers {
    layers: [Layer; MAX_LAYERS],
    len: u8,
}

impl core::ops::Deref for Layers {
    type Target = [Layer];

    fn deref(&self) -> &[Layer] {
        &self.layers[..self.len as usize]
    }
}

impl Shape {
    /// The empty shape (zero layers). Matches `isEntirelyEmpty()` upstream.
    pub const EMPTY: Shape = Shape {
        packed: [[0; 3]; MAX_LAYERS],
        len: 0,
    };

    /// Build a shape from an exact list of layers, trusting the caller.
    ///
    /// Internal constructor mirroring `new ShapeDefinition({ layers })`. Panics
    /// in debug if more than [`MAX_LAYERS`] layers are supplied.
    pub(crate) fn from_layers(src: &[Layer]) -> Shape {
        debug_assert!(src.len() <= MAX_LAYERS, "too many layers: {}", src.len());
        let mut packed = [[0; 3]; MAX_LAYERS];
        let len = src.len().min(MAX_LAYERS);
        for (dst, layer) in packed.iter_mut().zip(&src[..len]) {
            *dst = pack_layer(layer);
        }
        Shape {
            packed,
            len: len as u8,
        }
    }

    /// `thisLayerOnly` in `HUDShapeViewer.renderForShape`: layer `index`
    /// alone, with empty layers under it (drawn at that layer's size).
    pub fn layer_only(&self, index: usize) -> Shape {
        let mut packed = [[0; 3]; MAX_LAYERS];
        packed[index] = self.packed[index];
        Shape {
            packed,
            len: index as u8 + 1,
        }
    }

    /// Number of layers.
    pub fn num_layers(&self) -> usize {
        self.len as usize
    }

    /// The layers, bottom to top (unpacked).
    pub fn layers(&self) -> Layers {
        let mut layers = [EMPTY_LAYER; MAX_LAYERS];
        for (dst, src) in layers.iter_mut().zip(&self.packed[..self.len as usize]) {
            *dst = unpack_layer(*src);
        }
        Layers {
            layers,
            len: self.len,
        }
    }

    /// Returns true if the shape has no layers.
    pub fn is_entirely_empty(&self) -> bool {
        self.len == 0
    }

    /// Parse a short key into a shape.
    ///
    /// Mirrors upstream `fromShortKey` combined with the stricter
    /// `isValidShortKeyInternal` validation (layer length, valid chars, matched
    /// empties, 1..=4 non-empty layers) so that only keys upstream considers
    /// valid are accepted.
    pub fn parse(key: &str) -> Result<Shape, ParseShapeError> {
        let mut layers: Vec<Layer> = Vec::with_capacity(MAX_LAYERS);

        for (layer_idx, segment) in key.split(':').enumerate() {
            // Count chars (short keys are ASCII, but be precise).
            let chars: Vec<char> = segment.chars().collect();
            if chars.len() != 8 {
                return Err(ParseShapeError::BadLayerLength {
                    layer: layer_idx,
                    len: chars.len(),
                });
            }

            let mut quads: Layer = EMPTY_LAYER;
            let mut any_filled = false;
            for quad in 0..4 {
                let shape_ch = chars[quad * 2];
                let color_ch = chars[quad * 2 + 1];

                if let Some(sub) = SubShape::from_shortcode(shape_ch) {
                    let Some(color) = Color::from_shortcode(color_ch) else {
                        return Err(ParseShapeError::BadColor {
                            layer: layer_idx,
                            quad,
                            ch: color_ch,
                        });
                    };
                    quads[quad] = Some(Part { sub, color });
                    any_filled = true;
                } else if shape_ch == '-' {
                    if color_ch != '-' {
                        return Err(ParseShapeError::MismatchedEmpty {
                            layer: layer_idx,
                            quad,
                        });
                    }
                } else {
                    return Err(ParseShapeError::BadSubShape {
                        layer: layer_idx,
                        quad,
                        ch: shape_ch,
                    });
                }
            }

            if !any_filled {
                return Err(ParseShapeError::EmptyLayer { layer: layer_idx });
            }
            layers.push(quads);
        }

        if layers.is_empty() || layers.len() > MAX_LAYERS {
            return Err(ParseShapeError::BadLayerCount {
                count: layers.len(),
            });
        }

        Ok(Shape::from_layers(&layers))
    }

    /// Returns true if `key` is a valid short key, mirroring
    /// `ShapeDefinition.isValidShortKey`.
    pub fn is_valid_short_key(key: &str) -> bool {
        Shape::parse(key).is_ok()
    }

    /// The canonical short key / hash, identical to upstream `getHash()`.
    pub fn to_short_key(&self) -> String {
        self.short_key().to_string()
    }

    /// The short key, written on the stack (no allocation).
    pub fn short_key(&self) -> ShortKey {
        let mut key = ShortKey {
            bytes: [0; SHORT_KEY_MAX],
            len: 0,
        };
        let mut push = |b: u8| {
            key.bytes[key.len as usize] = b;
            key.len += 1;
        };
        for (layer_idx, layer) in self.layers().iter().enumerate() {
            if layer_idx > 0 {
                push(b':');
            }
            for quad in layer {
                match quad {
                    Some(p) => {
                        push(p.sub.shortcode() as u8);
                        push(p.color.shortcode() as u8);
                    }
                    None => {
                        push(b'-');
                        push(b'-');
                    }
                }
            }
        }
        key
    }

    /// Return a shape containing only the given quadrant indices (0..=3),
    /// dropping any layer that becomes entirely empty.
    ///
    /// Mirrors `cloneFilteredByQuadrants`. This is how cutters produce their
    /// two halves (left = [2,3], right = [0,1]).
    pub fn clone_filtered_by_quadrants(&self, include: &[usize]) -> Shape {
        let mut out = [EMPTY_LAYER; MAX_LAYERS];
        let mut n = 0;
        for layer in self.layers().iter() {
            let mut quads = *layer;
            let mut any = false;
            for (q, slot) in quads.iter_mut().enumerate() {
                if !include.contains(&q) {
                    *slot = None;
                } else if slot.is_some() {
                    any = true;
                }
            }
            if any {
                out[n] = quads;
                n += 1;
            }
            // Entirely-empty layers are dropped (upstream splice).
        }
        Shape::from_layers(&out[..n])
    }

    /// Rotate clockwise 90°. Mirrors `cloneRotateCW`
    /// (`unshift(quadrants[3]); pop()` == rotate quadrants right by one).
    pub fn clone_rotate_cw(&self) -> Shape {
        self.map_layers(|q| [q[3], q[0], q[1], q[2]])
    }

    /// Rotate counter-clockwise 90°. Mirrors `cloneRotateCCW`
    /// (`push(quadrants[0]); shift()` == rotate quadrants left by one).
    pub fn clone_rotate_ccw(&self) -> Shape {
        self.map_layers(|q| [q[1], q[2], q[3], q[0]])
    }

    /// Rotate 180°. Mirrors `cloneRotate180` (rotate quadrants by two).
    pub fn clone_rotate_180(&self) -> Shape {
        self.map_layers(|q| [q[2], q[3], q[0], q[1]])
    }

    fn map_layers(&self, f: impl Fn(&Layer) -> Layer) -> Shape {
        let mut packed = [[0; 3]; MAX_LAYERS];
        let n = self.len as usize;
        for (dst, src) in packed.iter_mut().zip(&self.packed[..n]) {
            *dst = pack_layer(&f(&unpack_layer(*src)));
        }
        Shape {
            packed,
            len: self.len,
        }
    }

    /// Paint every filled quadrant with a single color.
    /// Mirrors `cloneAndPaintWith`.
    pub fn clone_and_paint_with(&self, color: Color) -> Shape {
        self.map_layers(|q| {
            let mut n = *q;
            for part in n.iter_mut().flatten() {
                part.color = color;
            }
            n
        })
    }

    /// Paint each quadrant with a (possibly) different color.
    /// Mirrors `cloneAndPaintWith4Colors`. A `None` entry keeps the existing
    /// color (upstream `colors[q] || item.color`).
    pub fn clone_and_paint_with_4(&self, colors: [Option<Color>; 4]) -> Shape {
        self.map_layers(|q| {
            let mut n = *q;
            for (i, part) in n
                .iter_mut()
                .enumerate()
                .filter_map(|(i, s)| s.as_mut().map(|p| (i, p)))
            {
                if let Some(c) = colors[i] {
                    part.color = c;
                }
            }
            n
        })
    }

    /// Stack `top` on top of `self`, finding the lowest layer at which the
    /// shapes do not overlap (smallest inter-shape gap becomes exactly 1),
    /// limited to [`MAX_LAYERS`] layers. Mirrors `cloneAndStackWith`.
    ///
    /// Panics if either shape is entirely empty (upstream asserts this).
    pub fn clone_and_stack_with(&self, top: &Shape) -> Shape {
        assert!(
            !self.is_entirely_empty() && !top.is_entirely_empty(),
            "cannot stack an entirely empty shape"
        );

        // Highest occupied layer per quadrant for the bottom shape (-1 = none).
        let mut bottom_highest = [-1i32; 4];
        for (layer, cells) in self.layers().iter().enumerate() {
            for (quad, cell) in cells.iter().enumerate() {
                if cell.is_some() && bottom_highest[quad] < layer as i32 {
                    bottom_highest[quad] = layer as i32;
                }
            }
        }

        // Lowest occupied layer per quadrant for the top shape (4 = none).
        let mut top_lowest = [MAX_LAYERS as i32; 4];
        for (layer, cells) in top.layers().iter().enumerate() {
            for (quad, cell) in cells.iter().enumerate() {
                if cell.is_some() && top_lowest[quad] > layer as i32 {
                    top_lowest[quad] = layer as i32;
                }
            }
        }

        let smallest_gap = top_lowest
            .iter()
            .zip(bottom_highest.iter())
            .map(|(top, bottom)| top - bottom)
            .min()
            .expect("four quadrants");
        // Can't merge below layer 0.
        let merge_at = (1 - smallest_gap).max(0) as usize;

        // Build merged layers (may temporarily exceed MAX_LAYERS before the splice).
        // (merge_at is at most the bottom's layer count, so this is at most
        // twice MAX_LAYERS.)
        let total = (merge_at + top.len as usize).max(self.len as usize);
        let mut merged = [EMPTY_LAYER; 2 * MAX_LAYERS];
        merged[..self.len as usize].copy_from_slice(&self.layers());

        for (layer, src) in top.layers().iter().enumerate() {
            let dst = &mut merged[merge_at + layer];
            for (quad, src_cell) in src.iter().enumerate() {
                debug_assert!(
                    !(dst[quad].is_some() && src_cell.is_some()),
                    "shape merge: sub-shape collision"
                );
                if dst[quad].is_none() {
                    dst[quad] = *src_cell;
                }
            }
        }

        // Limit to MAX_LAYERS (upstream `splice(4)`).
        Shape::from_layers(&merged[..total.min(MAX_LAYERS)])
    }
}

/// The longest short key: four layers of eight characters and three colons.
const SHORT_KEY_MAX: usize = MAX_LAYERS * 9 - 1;

/// A shape's short key held on the stack ([`Shape::short_key`]); derefs to
/// the text.
#[derive(Clone, Copy)]
pub struct ShortKey {
    bytes: [u8; SHORT_KEY_MAX],
    len: u8,
}

impl std::ops::Deref for ShortKey {
    type Target = str;

    fn deref(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len as usize]).expect("short keys are ASCII")
    }
}

impl fmt::Debug for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Shape({})", self.to_short_key())
    }
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_short_key())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(key: &str) -> Shape {
        Shape::parse(key).unwrap_or_else(|e| panic!("parse {key:?}: {e}"))
    }

    #[test]
    fn every_quadrant_packs_and_unpacks_to_itself() {
        assert_eq!(std::mem::size_of::<Shape>(), 13);
        let mut all = vec![None];
        for sub in SubShape::ALL {
            for color in Color::ALL {
                all.push(Some(Part { sub, color }));
            }
        }
        for &a in &all {
            for &b in &all {
                let layer = [a, b, b, a];
                assert_eq!(unpack_layer(pack_layer(&layer)), layer);
            }
        }
    }

    #[test]
    fn parse_roundtrip() {
        for key in [
            "CuCuCuCu",
            "RrRgRbRy",
            "SwSwSwSw",
            "WuWuWuWu",
            "CuCu----",
            "----CuCu",
            "RrRgRbRy:CwCwCwCw",
            "RuRuRuRu:RuRuRuRu:RuRuRuRu:RuRuRuRu",
            "Cu------:------Cu",
        ] {
            assert_eq!(s(key).to_short_key(), key, "roundtrip {key}");
        }
    }

    #[test]
    fn rejects_invalid_keys() {
        for bad in [
            "",          // empty -> zero layers after split? ":".split => [""]
            "CuCuCu",    // too short
            "CuCuCuCuX", // too long
            "XuCuCuCu",  // bad subshape
            "CxCuCuCu",  // bad color
            "C-CuCuCu",  // mismatched empty
            "--------",  // empty layer
            "CuCuCuCu:CuCuCuCu:CuCuCuCu:CuCuCuCu:CuCuCuCu", // 5 layers
        ] {
            assert!(!Shape::is_valid_short_key(bad), "should reject {bad:?}");
        }
    }

    #[test]
    fn rotate_full_circle_is_identity() {
        let shape = s("RrCgSbWy:RuRuRu--");
        assert_eq!(shape.clone_rotate_cw().clone_rotate_ccw(), shape);
        assert_eq!(
            shape.clone_rotate_cw().clone_rotate_cw(),
            shape.clone_rotate_180()
        );
        assert_eq!(
            shape
                .clone_rotate_cw()
                .clone_rotate_cw()
                .clone_rotate_cw()
                .clone_rotate_cw(),
            shape
        );
    }

    #[test]
    fn rotate_cw_moves_tr_to_br() {
        // Single part in TR (quad 0). CW should move it to BR (quad 1).
        assert_eq!(s("Cu------").clone_rotate_cw().to_short_key(), "--Cu----");
    }

    #[test]
    fn cut_splits_left_right() {
        let full = s("RrRgRbRy");
        // Right half = quads [0,1] (TR, BR); left half = quads [2,3] (BL, TL).
        let right = full.clone_filtered_by_quadrants(&[0, 1]);
        let left = full.clone_filtered_by_quadrants(&[2, 3]);
        assert_eq!(right.to_short_key(), "RrRg----");
        assert_eq!(left.to_short_key(), "----RbRy");
    }

    #[test]
    fn cut_drops_emptied_layers() {
        // Second layer only has content in quads [2,3]; cutting right [0,1]
        // removes it entirely.
        let shape = s("RrRgRbRy:----RbRy");
        let right = shape.clone_filtered_by_quadrants(&[0, 1]);
        assert_eq!(right.to_short_key(), "RrRg----");
    }

    #[test]
    fn paint_recolors_all() {
        assert_eq!(
            s("CuCuCuCu")
                .clone_and_paint_with(Color::Red)
                .to_short_key(),
            "CrCrCrCr"
        );
    }

    #[test]
    fn stack_simple() {
        // Two full single-layer shapes stack into two layers.
        let a = s("RrRrRrRr");
        let b = s("CuCuCuCu");
        assert_eq!(
            a.clone_and_stack_with(&b).to_short_key(),
            "RrRrRrRr:CuCuCuCu"
        );
    }

    #[test]
    fn stack_fills_gap() {
        // Bottom occupies TR only; top occupies BL only -> they interlock on
        // the same layer (no new layer needed).
        let bottom = s("Cu------");
        let top = s("----Cu--");
        assert_eq!(bottom.clone_and_stack_with(&top).to_short_key(), "Cu--Cu--");
    }

    #[test]
    fn stack_caps_at_four_layers() {
        let tall = s("Ru--Ru--:Ru--Ru--:Ru--Ru--:Ru--Ru--");
        let more = s("--Ru--Ru");
        let result = tall.clone_and_stack_with(&more);
        assert!(result.num_layers() <= MAX_LAYERS);
    }
}
