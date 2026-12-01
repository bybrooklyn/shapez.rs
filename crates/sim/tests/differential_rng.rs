//! Differential test: the Rust Alea RNG must produce bit-identical `f64`
//! streams to upstream (V8). The fixture records the raw IEEE-754 bits of 2000
//! draws for each of several string seeds (see
//! `tools/oracle/gen_rng_fixture.mjs`).

use serde_json::Value;
use shapez_sim::Rng;

#[test]
fn rng_matches_upstream_bit_for_bit() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/rng_oracle.json"
    );
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read fixture {path}: {e}"));
    let doc: Value = serde_json::from_str(&raw).expect("parse fixture json");

    let mut total = 0usize;
    for seed_entry in doc["seeds"].as_array().expect("seeds array") {
        let seed = seed_entry["seed"].as_str().unwrap();
        let expected = seed_entry["bits"].as_array().unwrap();

        let mut rng = Rng::new(seed);
        for (i, exp) in expected.iter().enumerate() {
            let got = rng.next_f64().to_bits();
            let want = u64::from_str_radix(exp.as_str().unwrap(), 16).unwrap();
            assert_eq!(
                got, want,
                "seed {seed:?} draw {i}: got {got:016x}, upstream {want:016x}"
            );
            total += 1;
        }
    }
    eprintln!("differential: {total} RNG draws match upstream bit-for-bit");
}
