//! Shape/item colors.
//!
//! Faithful port of upstream `src/js/game/colors.js`
//! (shapez-community-edition @ fb1717a).
//!
//! Colors are an additive RGB bitfield: red=0b001, green=0b010, blue=0b100.
//! Mixing two colors is a bitwise OR of their bitfields, which is exactly how
//! upstream builds `enumColorMixingResults`. `uncolored` is the 0 bitfield and
//! is treated as the "no pigment" identity for mixing.

/// The eight shapez colors. Discriminants match the upstream RGB bitfield so
/// that [`Color::mix`] is a plain bitwise OR, identical to upstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Color {
    Uncolored = 0b000,
    Red = 0b001,
    Green = 0b010,
    Yellow = 0b011, // red + green
    Blue = 0b100,
    Purple = 0b101, // red + blue
    Cyan = 0b110,   // green + blue
    White = 0b111,  // red + green + blue
}

impl Color {
    /// All eight colors, in bitfield order.
    pub const ALL: [Color; 8] = [
        Color::Uncolored,
        Color::Red,
        Color::Green,
        Color::Yellow,
        Color::Blue,
        Color::Purple,
        Color::Cyan,
        Color::White,
    ];

    /// The single-character shortcode used in shape short keys and save files.
    pub const fn shortcode(self) -> char {
        match self {
            Color::Red => 'r',
            Color::Green => 'g',
            Color::Blue => 'b',
            Color::Yellow => 'y',
            Color::Purple => 'p',
            Color::Cyan => 'c',
            Color::White => 'w',
            Color::Uncolored => 'u',
        }
    }

    /// Parse a color from its shortcode character.
    pub const fn from_shortcode(c: char) -> Option<Color> {
        Some(match c {
            'r' => Color::Red,
            'g' => Color::Green,
            'b' => Color::Blue,
            'y' => Color::Yellow,
            'p' => Color::Purple,
            'c' => Color::Cyan,
            'w' => Color::White,
            'u' => Color::Uncolored,
            _ => return None,
        })
    }

    /// The upstream `enumColors` key (e.g. "red", "uncolored").
    pub const fn name(self) -> &'static str {
        match self {
            Color::Red => "red",
            Color::Green => "green",
            Color::Blue => "blue",
            Color::Yellow => "yellow",
            Color::Purple => "purple",
            Color::Cyan => "cyan",
            Color::White => "white",
            Color::Uncolored => "uncolored",
        }
    }

    /// Parse a color from its upstream `enumColors` key.
    pub fn from_name(name: &str) -> Option<Color> {
        Some(match name {
            "red" => Color::Red,
            "green" => Color::Green,
            "blue" => Color::Blue,
            "yellow" => Color::Yellow,
            "purple" => Color::Purple,
            "cyan" => Color::Cyan,
            "white" => Color::White,
            "uncolored" => Color::Uncolored,
            _ => return None,
        })
    }

    /// The display hex code, matching `enumColorsToHexCode` upstream.
    pub const fn hex(self) -> &'static str {
        match self {
            Color::Red => "#ff666a",
            Color::Green => "#78ff66",
            Color::Blue => "#66a7ff",
            Color::Yellow => "#fcf52a",
            Color::Purple => "#dd66ff",
            Color::Cyan => "#00fcff",
            Color::White => "#ffffff",
            Color::Uncolored => "#aaaaaa",
        }
    }

    /// Mix two colors (additive RGB), matching upstream `enumColorMixingResults`.
    pub const fn mix(self, other: Color) -> Color {
        // Safe: OR of two 3-bit values is a valid 3-bit value, and every
        // 0..=7 discriminant is a defined variant.
        match (self as u8) | (other as u8) {
            0b000 => Color::Uncolored,
            0b001 => Color::Red,
            0b010 => Color::Green,
            0b011 => Color::Yellow,
            0b100 => Color::Blue,
            0b101 => Color::Purple,
            0b110 => Color::Cyan,
            0b111 => Color::White,
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcode_roundtrip() {
        for c in Color::ALL {
            assert_eq!(Color::from_shortcode(c.shortcode()), Some(c));
        }
    }

    #[test]
    fn mixing_is_or() {
        // A few anchor cases straight from upstream comments.
        assert_eq!(Color::Red.mix(Color::Green), Color::Yellow);
        assert_eq!(Color::Red.mix(Color::Blue), Color::Purple);
        assert_eq!(Color::Green.mix(Color::Blue), Color::Cyan);
        assert_eq!(Color::Red.mix(Color::Green).mix(Color::Blue), Color::White);
        // uncolored is the identity.
        for c in Color::ALL {
            assert_eq!(c.mix(Color::Uncolored), c);
            assert_eq!(c.mix(c), c);
        }
    }
}
