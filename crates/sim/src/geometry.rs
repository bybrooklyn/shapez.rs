//! Tile-space geometry: directions, rotations, integer tile vectors and tile
//! rectangles.
//!
//! Ports the parts of upstream `core/vector.js` and `core/rectangle.js` that
//! the simulation uses: `enumDirection`, `enumInvertedDirections`,
//! `enumDirectionToAngle`, `enumAngleToDirection`, `enumDirectionToVector`,
//! `Vector.rotateFastMultipleOf90`, `Vector.transformDirectionFromMultipleOf90`
//! and the integer `Rectangle` operations used for tile bounds.
//!
//! Rotations are angles in degrees that are multiples of 90. Upstream accepts
//! both 0 and 360 for "no rotation" in the rotate helpers (e.g. when computing
//! `360 - rotation`); [`Rotation`] normalizes 360 to 0, which is equivalent.

/// One of the four cardinal directions (`enumDirection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Top,
    Right,
    Bottom,
    Left,
}

impl Direction {
    /// All directions in upstream's `arrayAllDirections` order.
    pub const ALL: [Direction; 4] = [
        Direction::Top,
        Direction::Right,
        Direction::Bottom,
        Direction::Left,
    ];

    /// Upstream's string id ("top", "right", "bottom", "left").
    pub fn name(self) -> &'static str {
        match self {
            Direction::Top => "top",
            Direction::Right => "right",
            Direction::Bottom => "bottom",
            Direction::Left => "left",
        }
    }

    pub fn from_name(name: &str) -> Option<Direction> {
        Some(match name {
            "top" => Direction::Top,
            "right" => Direction::Right,
            "bottom" => Direction::Bottom,
            "left" => Direction::Left,
            _ => return None,
        })
    }

    /// `enumInvertedDirections`.
    pub fn inverted(self) -> Direction {
        match self {
            Direction::Top => Direction::Bottom,
            Direction::Right => Direction::Left,
            Direction::Bottom => Direction::Top,
            Direction::Left => Direction::Right,
        }
    }

    /// `enumDirectionToAngle`.
    pub fn to_angle(self) -> Rotation {
        match self {
            Direction::Top => Rotation::R0,
            Direction::Right => Rotation::R90,
            Direction::Bottom => Rotation::R180,
            Direction::Left => Rotation::R270,
        }
    }

    /// `enumDirectionToVector`.
    pub fn to_vector(self) -> TileVec {
        match self {
            Direction::Top => TileVec::new(0, -1),
            Direction::Right => TileVec::new(1, 0),
            Direction::Bottom => TileVec::new(0, 1),
            Direction::Left => TileVec::new(-1, 0),
        }
    }

    /// `Vector.transformDirectionFromMultipleOf90(direction, angle)`: rotates
    /// the direction clockwise by `angle`.
    pub fn rotated(self, angle: Rotation) -> Direction {
        let index = (self as u8 + angle.quarter_turns()) % 4;
        Direction::ALL[index as usize]
    }
}

/// A rotation by a multiple of 90 degrees, clockwise (screen space, y down).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Rotation {
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    /// From degrees. Accepts 0, 90, 180, 270 and 360 (= 0), like upstream.
    pub fn from_degrees(degrees: i32) -> Option<Rotation> {
        Some(match degrees {
            0 | 360 => Rotation::R0,
            90 => Rotation::R90,
            180 => Rotation::R180,
            270 => Rotation::R270,
            _ => return None,
        })
    }

    pub fn degrees(self) -> i32 {
        self.quarter_turns() as i32 * 90
    }

    pub fn quarter_turns(self) -> u8 {
        self as u8
    }

    /// `(a + b) % 360`.
    pub fn plus(self, other: Rotation) -> Rotation {
        Rotation::from_quarter_turns(self.quarter_turns() + other.quarter_turns())
    }

    /// `360 - rotation` (the inverse rotation).
    pub fn inverse(self) -> Rotation {
        Rotation::from_quarter_turns(4 - self.quarter_turns())
    }

    fn from_quarter_turns(turns: u8) -> Rotation {
        match turns % 4 {
            0 => Rotation::R0,
            1 => Rotation::R90,
            2 => Rotation::R180,
            _ => Rotation::R270,
        }
    }

    /// `enumAngleToDirection`.
    pub fn to_direction(self) -> Direction {
        Direction::ALL[self.quarter_turns() as usize]
    }
}

/// An integer tile-space vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TileVec {
    pub x: i32,
    pub y: i32,
}

impl TileVec {
    pub const fn new(x: i32, y: i32) -> TileVec {
        TileVec { x, y }
    }

    /// `Vector.rotateFastMultipleOf90(angle)`.
    pub fn rotated(self, angle: Rotation) -> TileVec {
        match angle {
            Rotation::R0 => self,
            Rotation::R90 => TileVec::new(-self.y, self.x),
            Rotation::R180 => TileVec::new(-self.x, -self.y),
            Rotation::R270 => TileVec::new(self.y, -self.x),
        }
    }
}

impl std::ops::Add for TileVec {
    type Output = TileVec;
    fn add(self, other: TileVec) -> TileVec {
        TileVec::new(self.x + other.x, self.y + other.y)
    }
}

impl std::ops::Sub for TileVec {
    type Output = TileVec;
    fn sub(self, other: TileVec) -> TileVec {
        TileVec::new(self.x - other.x, self.y - other.y)
    }
}

/// A floating point vector (used for positions along belts).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const fn new(x: f64, y: f64) -> Vec2 {
        Vec2 { x, y }
    }

    /// `Vector.rotateFastMultipleOf90(angle)`.
    pub fn rotated(self, angle: Rotation) -> Vec2 {
        match angle {
            Rotation::R0 => self,
            Rotation::R90 => Vec2::new(-self.y, self.x),
            Rotation::R180 => Vec2::new(-self.x, -self.y),
            Rotation::R270 => Vec2::new(self.y, -self.x),
        }
    }
}

/// An integer rectangle in tile space (`core/rectangle.js` restricted to the
/// integer operations the simulation uses).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl TileRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> TileRect {
        TileRect { x, y, w, h }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    /// `Rectangle.expandedInAllDirections(amount)`.
    pub fn expanded_in_all_directions(&self, amount: i32) -> TileRect {
        TileRect::new(
            self.x - amount,
            self.y - amount,
            self.w + 2 * amount,
            self.h + 2 * amount,
        )
    }

    /// `Rectangle.containsPoint(x, y)`: half-open on the right/bottom edge.
    pub fn contains_point(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// `Rectangle.getUnion(other)`.
    pub fn union(&self, other: &TileRect) -> TileRect {
        let left = self.x.min(other.x);
        let top = self.y.min(other.y);
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        TileRect::new(left, top, right - left, bottom - top)
    }

    /// Iterates all tiles, x-major (the loop order upstream uses everywhere:
    /// `for x { for y { ... } }`).
    pub fn tiles(&self) -> impl Iterator<Item = TileVec> + '_ {
        let (x0, y0, x1, y1) = (self.x, self.y, self.right(), self.bottom());
        (x0..x1).flat_map(move |x| (y0..y1).map(move |y| TileVec::new(x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_rotation_matches_upstream_table() {
        // Spot-check transformDirectionFromMultipleOf90's switch table.
        assert_eq!(Direction::Top.rotated(Rotation::R90), Direction::Right);
        assert_eq!(Direction::Right.rotated(Rotation::R90), Direction::Bottom);
        assert_eq!(Direction::Bottom.rotated(Rotation::R90), Direction::Left);
        assert_eq!(Direction::Left.rotated(Rotation::R90), Direction::Top);
        assert_eq!(Direction::Left.rotated(Rotation::R270), Direction::Bottom);
        assert_eq!(Direction::Bottom.rotated(Rotation::R180), Direction::Top);
        for d in Direction::ALL {
            assert_eq!(d.rotated(Rotation::R0), d);
            assert_eq!(d.inverted().inverted(), d);
            assert_eq!(d.to_angle().to_direction(), d);
        }
    }

    #[test]
    fn vector_rotation_matches_upstream() {
        let v = TileVec::new(2, 5);
        assert_eq!(v.rotated(Rotation::R90), TileVec::new(-5, 2));
        assert_eq!(v.rotated(Rotation::R180), TileVec::new(-2, -5));
        assert_eq!(v.rotated(Rotation::R270), TileVec::new(5, -2));
        for r in [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270] {
            assert_eq!(v.rotated(r).rotated(r.inverse()), v);
        }
    }

    #[test]
    fn rect_union_and_contains() {
        let a = TileRect::new(0, 0, 2, 2);
        let b = TileRect::new(-3, 1, 1, 4);
        assert_eq!(a.union(&b), TileRect::new(-3, 0, 5, 5));
        assert!(a.contains_point(1, 1));
        assert!(!a.contains_point(2, 1));
        assert_eq!(a.expanded_in_all_directions(1), TileRect::new(-1, -1, 4, 4));
        let tiles: Vec<_> = a.tiles().collect();
        assert_eq!(
            tiles,
            vec![
                TileVec::new(0, 0),
                TileVec::new(0, 1),
                TileVec::new(1, 0),
                TileVec::new(1, 1)
            ]
        );
    }
}
