//! Deterministic random number generator.
//!
//! Exact port of upstream `src/js/core/rng.ts` (shapez-community-edition @
//! fb1717a): the Alea PRNG by Johannes Baagøe. World generation and any
//! gameplay randomness depend on this producing **bit-identical** `f64` streams
//! to the upstream JavaScript, so this is a faithful operation-by-operation
//! port — we must *not* substitute a native Rust RNG (SPEC §11, §14).
//!
//! The subtlety is that JavaScript's `>>> 0` and `| 0` are the ECMAScript
//! `ToUint32`/`ToInt32` coercions, and `charCodeAt` iterates UTF-16 code units.
//! Those are reproduced precisely below; a differential test
//! (`tests/differential_rng.rs`) checks the raw IEEE-754 bits of long streams
//! against V8.

const INV_2_32: f64 = 2.3283064365386963e-10; // 2^-32
const TWO_32: f64 = 4294967296.0; // 2^32

/// ECMAScript `ToUint32` (what `x >>> 0` computes).
fn to_uint32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    // Truncate toward zero, then reduce modulo 2^32 into [0, 2^32).
    x.trunc().rem_euclid(TWO_32) as u32
}

/// ECMAScript `ToInt32` (what `x | 0` computes).
fn to_int32(x: f64) -> i32 {
    to_uint32(x) as i32
}

/// The Alea core generator.
#[derive(Debug, Clone)]
pub struct Rng {
    n: f64,
    c: i32,
    s0: f64,
    s1: f64,
    s2: f64,
}

impl Rng {
    /// Create a generator from a string seed, matching upstream
    /// `new RandomNumberGenerator(seed).toString()` → `new Alea(seed)`.
    pub fn new(seed: &str) -> Rng {
        let mut rng = Rng {
            n: 0xefc8249du32 as f64,
            c: 1,
            s0: 0.0,
            s1: 0.0,
            s2: 0.0,
        };

        rng.s0 = rng.mash(" ");
        rng.s1 = rng.mash(" ");
        rng.s2 = rng.mash(" ");

        rng.s0 -= rng.mash(seed);
        if rng.s0 < 0.0 {
            rng.s0 += 1.0;
        }
        rng.s1 -= rng.mash(seed);
        if rng.s1 < 0.0 {
            rng.s1 += 1.0;
        }
        rng.s2 -= rng.mash(seed);
        if rng.s2 < 0.0 {
            rng.s2 += 1.0;
        }

        rng
    }

    /// Create a generator from an integer seed, matching upstream's
    /// `seed.toString()` (base-10) for integer seeds.
    pub fn from_seed(seed: i64) -> Rng {
        Rng::new(&seed.to_string())
    }

    fn mash(&mut self, data: &str) -> f64 {
        // `charCodeAt` yields UTF-16 code units.
        for code in data.encode_utf16() {
            self.n += code as f64;
            let mut h = 0.02519603282416938 * self.n;
            self.n = to_uint32(h) as f64;
            h -= self.n;
            h *= self.n;
            self.n = to_uint32(h) as f64;
            h -= self.n;
            self.n += h * TWO_32;
        }
        (to_uint32(self.n) as f64) * INV_2_32
    }

    /// The core step: a float in `[0, 1)`. Matches `Alea.next()`.
    pub fn next_f64(&mut self) -> f64 {
        let t = 2091639.0 * self.s0 + (self.c as f64) * INV_2_32;
        self.s0 = self.s1;
        self.s1 = self.s2;
        self.c = to_int32(t); // t | 0
        self.s2 = t - (self.c as f64);
        self.s2
    }

    /// `floor(next() * (max - min) + min)`, matching `nextIntRange`.
    ///
    /// Upstream types the bounds as `number`, and world generation genuinely
    /// passes non-integer bounds (e.g. a fractional circle-offset radius), so
    /// this takes `f64` and returns the integer-valued `f64` that upstream
    /// produces. Callers that need an index cast the result.
    pub fn next_int_range(&mut self, min: f64, max: f64) -> f64 {
        debug_assert!(max > min, "rng: max <= min");
        (self.next_f64() * (max - min) + min).floor()
    }

    /// Float in `[min, max)`. Matches `nextRange`.
    pub fn next_range(&mut self, min: f64, max: f64) -> f64 {
        debug_assert!(max > min, "rng: max <= min");
        self.next_f64() * (max - min) + min
    }

    /// Random element of a non-empty slice. Matches `choice`.
    pub fn choice<'a, T>(&mut self, array: &'a [T]) -> &'a T {
        let index = self.next_int_range(0.0, array.len() as f64);
        &array[index as usize]
    }
}

/// `Math.round`: round half **toward +∞** (`floor(x + 0.5)`), which differs
/// from Rust's `f64::round` (half away from zero) for negative `.5` values.
/// World generation rounds negative coordinates, so this distinction matters.
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_for_same_seed() {
        let mut a = Rng::new("12345");
        let mut b = Rng::new("12345");
        for _ in 0..1000 {
            assert_eq!(a.next_f64().to_bits(), b.next_f64().to_bits());
        }
    }

    #[test]
    fn output_in_unit_interval() {
        let mut r = Rng::from_seed(42);
        for _ in 0..10_000 {
            let x = r.next_f64();
            assert!((0.0..1.0).contains(&x), "out of range: {x}");
        }
    }

    #[test]
    fn different_seeds_differ() {
        let mut a = Rng::new("1");
        let mut b = Rng::new("2");
        assert_ne!(a.next_f64(), b.next_f64());
    }
}
