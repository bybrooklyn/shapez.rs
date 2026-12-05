//! Procedural world generation (lower / resource layer).
//!
//! Faithful port of `MapChunk.generateLowerLayer` and friends in upstream
//! `src/js/game/map_chunk.js` (shapez-community-edition @ fb1717a). Given a map
//! seed and a chunk coordinate, this reproduces the chunk's resource layer — the
//! color and shape patches — **identically** to upstream, so existing seeds
//! generate equivalent worlds (SPEC §14).
//!
//! Every random draw happens in the exact same order as upstream (the per-chunk
//! RNG is seeded with `"{x}|{y}|{seed}"`), and all rounding uses [`js_round`] to
//! match `Math.round`.

use crate::color::Color;
use crate::rng::{Rng, js_round};
use crate::shape::{Part, Shape, SubShape};

/// Chunk side length in tiles (`globalConfig.mapChunkSize`).
pub const MAP_CHUNK_SIZE: usize = 16;

/// A resource occupying a lower-layer tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapResource {
    /// A color deposit (color extractor source).
    Color(Color),
    /// A shape deposit.
    Shape(Shape),
}

/// The generated lower (resource) layer of one chunk: `[x][y]`.
pub type LowerLayer = [[Option<MapResource>; MAP_CHUNK_SIZE]; MAP_CHUNK_SIZE];

const EMPTY_LAYER: LowerLayer = [[None; MAP_CHUNK_SIZE]; MAP_CHUNK_SIZE];

fn clamp(v: f64, min: f64, max: f64) -> f64 {
    v.max(min).min(max)
}

/// Build the single-layer, uncolored shape item produced by
/// `getDefinitionFromSimpleShapes(subShapes)`.
fn simple_shape(subs: [SubShape; 4]) -> Shape {
    let layer = subs.map(|s| Some(Part::new(s, Color::Uncolored)));
    // A single-layer shape with these four quadrants; reuse the short-key path
    // so construction goes through the validated parser.
    Shape::parse(&single_layer_key(&layer)).expect("valid simple shape")
}

fn single_layer_key(layer: &[Option<Part>; 4]) -> String {
    let mut s = String::with_capacity(8);
    for q in layer {
        match q {
            Some(p) => {
                s.push(p.sub.shortcode());
                s.push(p.color.shortcode());
            }
            None => s.push_str("--"),
        }
    }
    s
}

/// A generated resource patch (`MapChunk.patches`), kept for the map
/// overview, which draws one item per shape patch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Patch {
    /// Mean position of the tiles the patch filled, in chunk tiles; `None`
    /// where upstream divides by zero (a patch that filled nothing).
    pub pos: Option<(f64, f64)>,
    pub item: MapResource,
    pub size: i32,
}

struct ChunkGen {
    x: i32,
    y: i32,
    lower: LowerLayer,
    patches: Vec<Patch>,
    /// Upstream's `y <= mapChunkSize` bound lets a patch write the phantom
    /// slot `lowerLayer[x][16]`; it is never read for tiles, but it counts
    /// toward the patch's average position once per column.
    phantom: [bool; MAP_CHUNK_SIZE],
}

impl ChunkGen {
    /// Port of `internalGeneratePatch`. `patch_size` is an integer; overrides,
    /// when present, pin the patch center.
    fn internal_generate_patch(
        &mut self,
        rng: &mut Rng,
        patch_size: i32,
        item: MapResource,
        override_x: Option<i32>,
        override_y: Option<i32>,
    ) {
        let size = MAP_CHUNK_SIZE as f64;
        let border = (patch_size as f64 / 2.0 + 3.0).ceil();

        let mut patch_x = rng.next_int_range(border, size - border - 1.0);
        let mut patch_y = rng.next_int_range(border, size - border - 1.0);
        if let Some(ox) = override_x {
            patch_x = ox as f64;
        }
        if let Some(oy) = override_y {
            patch_y = oy as f64;
        }

        let num_circles = patch_size;
        let (mut sum_x, mut sum_y, mut drawn) = (0.0, 0.0, 0u32);

        for i in 0..=num_circles {
            let circle_radius = (1 + i).min(patch_size) as f64;
            let circle_radius_square = circle_radius * circle_radius;
            let circle_offset_radius = (num_circles - i) as f64 / 2.0 + 2.0;

            // An ellipse, actually.
            let circle_scale_x = rng.next_range(0.9, 1.1);
            let circle_scale_y = rng.next_range(0.9, 1.1);

            let circle_x =
                patch_x + rng.next_int_range(-circle_offset_radius, circle_offset_radius);
            let circle_y =
                patch_y + rng.next_int_range(-circle_offset_radius, circle_offset_radius);

            let mut dx = -circle_radius * circle_scale_x - 2.0;
            while dx <= circle_radius * circle_scale_x + 2.0 {
                let mut dy = -circle_radius * circle_scale_y - 2.0;
                while dy <= circle_radius * circle_scale_y + 2.0 {
                    let x = js_round(circle_x + dx);
                    let y = js_round(circle_y + dy);
                    // Upstream condition: 0<=x<size && 0<=y<=size (the y==size
                    // case writes a phantom slot never read for tiles and
                    // consumes no RNG; it only counts toward the patch's
                    // average position).
                    if x >= 0.0 && x < size && y >= 0.0 && y <= size {
                        let original_dx = dx / circle_scale_x;
                        let original_dy = dy / circle_scale_y;
                        if original_dx * original_dx + original_dy * original_dy
                            <= circle_radius_square
                        {
                            let xi = x as usize;
                            let slot = if y < size {
                                &mut self.lower[xi][y as usize]
                            } else if self.phantom[xi] {
                                &mut Some(item)
                            } else {
                                self.phantom[xi] = true;
                                &mut None
                            };
                            if slot.is_none() {
                                *slot = Some(item);
                                drawn += 1;
                                sum_x += x;
                                sum_y += y;
                            }
                        }
                    }
                    dy += 1.0;
                }
                dx += 1.0;
            }
        }

        self.patches.push(Patch {
            pos: (drawn > 0).then(|| (sum_x / drawn as f64, sum_y / drawn as f64)),
            item,
            size: patch_size,
        });
    }

    /// Port of `internalGenerateColorPatch`.
    fn internal_generate_color_patch(
        &mut self,
        rng: &mut Rng,
        color_patch_size: i32,
        distance_to_origin: f64,
    ) {
        let mut available = vec![Color::Red, Color::Green];
        if distance_to_origin > 2.0 {
            available.push(Color::Blue);
        }
        let color = *rng.choice(&available);
        self.internal_generate_patch(rng, color_patch_size, MapResource::Color(color), None, None);
    }

    /// Port of `internalGenerateRandomSubShape`. `weights` is ordered
    /// rect, circle, star, windmill (upstream insertion order).
    fn internal_generate_random_sub_shape(
        rng: &mut Rng,
        weights: [(SubShape, i32); 4],
    ) -> SubShape {
        let sum: i32 = weights.iter().map(|(_, w)| *w).sum();
        let chosen = rng.next_int_range(0.0, (sum - 1) as f64);
        let mut accumulated = 0i32;
        for (shape, weight) in weights {
            if (accumulated + weight) as f64 > chosen {
                return shape;
            }
            accumulated += weight;
        }
        // Upstream logs an error and falls back to circle.
        SubShape::Circle
    }

    /// Port of `internalGenerateShapePatch`.
    fn internal_generate_shape_patch(
        &mut self,
        rng: &mut Rng,
        shape_patch_size: i32,
        distance_to_origin: f64,
    ) {
        let mut weights = [
            (SubShape::Rect, 100),
            (
                SubShape::Circle,
                js_round(50.0 + clamp(distance_to_origin * 2.0, 0.0, 50.0)) as i32,
            ),
            (
                SubShape::Star,
                js_round(20.0 + clamp(distance_to_origin, 0.0, 30.0)) as i32,
            ),
            (
                SubShape::Windmill,
                js_round(6.0 + clamp(distance_to_origin / 2.0, 0.0, 20.0)) as i32,
            ),
        ];

        if distance_to_origin < 7.0 {
            // Initial chunks can not spawn the good stuff.
            weights[2].1 = 0; // star
            weights[3].1 = 0; // windmill
        }

        let mut subs: [SubShape; 4] = if distance_to_origin < 10.0 {
            let s = Self::internal_generate_random_sub_shape(rng, weights);
            [s, s, s, s]
        } else if distance_to_origin < 15.0 {
            let a = Self::internal_generate_random_sub_shape(rng, weights);
            let b = Self::internal_generate_random_sub_shape(rng, weights);
            [a, a, b, b]
        } else {
            [
                Self::internal_generate_random_sub_shape(rng, weights),
                Self::internal_generate_random_sub_shape(rng, weights),
                Self::internal_generate_random_sub_shape(rng, weights),
                Self::internal_generate_random_sub_shape(rng, weights),
            ]
        };

        // Make sure windmills never spawn as a whole.
        let windmill_count = subs.iter().filter(|&&s| s == SubShape::Windmill).count();
        if windmill_count > 1 {
            subs[0] = SubShape::Rect;
            subs[1] = SubShape::Rect;
        }

        let shape = simple_shape(subs);
        self.internal_generate_patch(rng, shape_patch_size, MapResource::Shape(shape), None, None);
    }

    /// Port of `generatePatches`.
    fn generate_patches(&mut self, rng: &mut Rng, distance_to_origin: f64) {
        let color_patch_chance = 0.9 - clamp(distance_to_origin / 25.0, 0.0, 1.0) * 0.5;
        if rng.next_f64() < color_patch_chance / 4.0 {
            let color_patch_size = f64::max(
                2.0,
                js_round(1.0 + clamp(distance_to_origin / 8.0, 0.0, 4.0)),
            ) as i32;
            self.internal_generate_color_patch(rng, color_patch_size, distance_to_origin);
        }

        let shape_patch_chance = 0.9 - clamp(distance_to_origin / 25.0, 0.0, 1.0) * 0.5;
        if rng.next_f64() < shape_patch_chance / 4.0 {
            let shape_patch_size = f64::max(
                2.0,
                js_round(1.0 + clamp(distance_to_origin / 8.0, 0.0, 4.0)),
            ) as i32;
            self.internal_generate_shape_patch(rng, shape_patch_size, distance_to_origin);
        }
    }

    /// Port of `generatePredefined`. Returns true if the chunk is predefined.
    fn generate_predefined(&mut self, rng: &mut Rng) -> bool {
        let size = MAP_CHUNK_SIZE as i32;
        match (self.x, self.y) {
            (0, 0) => {
                self.internal_generate_patch(
                    rng,
                    2,
                    MapResource::Color(Color::Red),
                    Some(7),
                    Some(7),
                );
                true
            }
            (-1, 0) => {
                let item = MapResource::Shape(Shape::parse("CuCuCuCu").unwrap());
                self.internal_generate_patch(rng, 2, item, Some(size - 9), Some(7));
                true
            }
            (0, -1) => {
                let item = MapResource::Shape(Shape::parse("RuRuRuRu").unwrap());
                self.internal_generate_patch(rng, 2, item, Some(5), Some(size - 7));
                true
            }
            (-1, -1) => {
                self.internal_generate_patch(rng, 2, MapResource::Color(Color::Green), None, None);
                true
            }
            (5, -2) => {
                let item = MapResource::Shape(Shape::parse("SuSuSuSu").unwrap());
                self.internal_generate_patch(rng, 2, item, Some(5), Some(size - 7));
                true
            }
            _ => false,
        }
    }
}

/// Generate the lower (resource) layer of chunk `(chunk_x, chunk_y)` for the
/// given map `seed`, identical to upstream.
pub fn generate_lower_layer(seed: i64, chunk_x: i32, chunk_y: i32) -> LowerLayer {
    generate_chunk(seed, chunk_x, chunk_y).0
}

/// [`generate_lower_layer`] plus the patches it placed, in order.
pub fn generate_chunk(seed: i64, chunk_x: i32, chunk_y: i32) -> (LowerLayer, Vec<Patch>) {
    let mut chunk = ChunkGen {
        x: chunk_x,
        y: chunk_y,
        lower: EMPTY_LAYER,
        patches: Vec::new(),
        phantom: [false; MAP_CHUNK_SIZE],
    };
    // Per-chunk RNG seed string, exactly as upstream builds it.
    let mut rng = Rng::new(&format!("{chunk_x}|{chunk_y}|{seed}"));

    if chunk.generate_predefined(&mut rng) {
        return (chunk.lower, chunk.patches);
    }

    // chunkCenter = (x + 0.5, y + 0.5); distance = round(|chunkCenter|).
    let cx = chunk_x as f64 + 0.5;
    let cy = chunk_y as f64 + 0.5;
    let distance_to_origin = js_round((cx * cx + cy * cy).sqrt());

    chunk.generate_patches(&mut rng, distance_to_origin);
    (chunk.lower, chunk.patches)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_chunk_has_red_patch() {
        let layer = generate_lower_layer(12345, 0, 0);
        // Predefined: a red color patch pinned near (7,7). Exact tiles are
        // verified by the differential test; here just sanity-check presence.
        let red_tiles = layer
            .iter()
            .flatten()
            .filter(|c| **c == Some(MapResource::Color(Color::Red)))
            .count();
        assert!(red_tiles > 0, "chunk (0,0) should contain a red patch");
    }

    #[test]
    fn predefined_shapes_present() {
        let layer = generate_lower_layer(1, -1, 0);
        let has_circle = layer
            .iter()
            .flatten()
            .any(|c| matches!(c, Some(MapResource::Shape(s)) if s.to_short_key() == "CuCuCuCu"));
        assert!(has_circle, "chunk (-1,0) should contain a CuCuCuCu patch");
    }

    #[test]
    fn deterministic() {
        assert_eq!(
            generate_lower_layer(999, 3, -4),
            generate_lower_layer(999, 3, -4)
        );
    }
}
