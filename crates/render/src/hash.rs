//! A quick hasher for the maps looked up for every sprite, glyph and item
//! of a frame. The keys are this game's own (shapes, characters, chunk
//! numbers), so the standard one's protection against chosen keys has
//! nothing to protect.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Multiplies and rotates, a word at a time.
#[derive(Default, Clone, Copy)]
pub struct FastHasher(u64);

const K: u64 = 0x9e37_79b9_7f4a_7c15;

impl Hasher for FastHasher {
    fn finish(&self) -> u64 {
        // The map takes the low bits for the place and the top ones for the
        // tag; the multiplication mixes upwards only.
        self.0 ^ (self.0 >> 32)
    }
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(word));
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(23) ^ n).wrapping_mul(K);
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(u64::from(n));
    }
    fn write_u16(&mut self, n: u16) {
        self.write_u64(u64::from(n));
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }
    fn write_i32(&mut self, n: i32) {
        self.write_u64(u64::from(n as u32));
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn write_isize(&mut self, n: isize) {
        self.write_u64(n as u64);
    }
}

pub type BuildFastHasher = BuildHasherDefault<FastHasher>;
pub type FastMap<K, V> = HashMap<K, V, BuildFastHasher>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::BuildHasher;

    #[test]
    fn close_keys_land_far_apart() {
        // Chunk coordinates around the hub, in a table of 4096 places.
        let build = BuildFastHasher::default();
        let mut places = std::collections::HashSet::new();
        for x in -16i32..16 {
            for y in -16i32..16 {
                places.insert(build.hash_one((x, y)) & 4095);
            }
        }
        // 1024 keys thrown at random would fill about 906.
        assert!(places.len() > 850, "{}", places.len());
    }
}
