//! Differential test: the Rust world generator must reproduce upstream's
//! lower/resource layer for every (seed, chunk) in the fixture, tile-for-tile,
//! and the patch list the map overview draws.
//! Fixture from `tools/oracle/gen_worldgen_fixture.mjs` (runs the verbatim
//! upstream `map_chunk.js` algorithm in V8).

use serde_json::Value;
use shapez_sim::worldgen::{MapResource, generate_chunk};
use shapez_sim::{Color, Shape};

/// Oracle token for a tile: color name, or a shape short key.
fn token(res: &MapResource) -> String {
    match res {
        MapResource::Color(c) => c.name().to_string(),
        MapResource::Shape(s) => s.to_short_key(),
    }
}

#[test]
fn worldgen_matches_upstream() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/worldgen_oracle.json"
    );
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read fixture {path}: {e}"));
    let doc: Value = serde_json::from_str(&raw).expect("parse fixture json");

    let mut chunks = 0usize;
    let mut tiles_compared = 0usize;
    let mut patches_compared = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for entry in doc["entries"].as_array().unwrap() {
        let seed = entry["seed"].as_i64().unwrap();
        let cx = entry["cx"].as_i64().unwrap() as i32;
        let cy = entry["cy"].as_i64().unwrap() as i32;
        let expected = entry["tiles"].as_object().unwrap();

        let (layer, patches) = generate_chunk(seed, cx, cy);

        // Patches: same order, items and sizes, and the mean positions
        // bit for bit (upstream sums tile coordinates, then divides).
        let expected_patches = entry["patches"].as_array().unwrap();
        if patches.len() != expected_patches.len() {
            failures.push(format!(
                "seed {seed} chunk ({cx},{cy}): {} patches, upstream {}",
                patches.len(),
                expected_patches.len()
            ));
        }
        for (got, exp) in patches.iter().zip(expected_patches) {
            let pos = exp["pos"]
                .as_array()
                .map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap()));
            let same_pos = match (got.pos, pos) {
                (Some(a), Some(b)) => {
                    a.0.to_bits() == b.0.to_bits() && a.1.to_bits() == b.1.to_bits()
                }
                (None, None) => true,
                _ => false,
            };
            if !same_pos
                || token(&got.item) != exp["item"].as_str().unwrap()
                || i64::from(got.size) != exp["size"].as_i64().unwrap()
            {
                failures.push(format!(
                    "seed {seed} chunk ({cx},{cy}): patch {got:?}, upstream {exp}"
                ));
            }
            patches_compared += 1;
        }

        // Every tile must match: filled tiles present in `expected`, empty tiles
        // absent from it.
        for (x, column) in layer.iter().enumerate() {
            for (y, cell) in column.iter().enumerate() {
                let key = format!("{x},{y}");
                let exp = expected.get(&key).and_then(|v| v.as_str());
                let got = cell.as_ref().map(token);
                let got_ref = got.as_deref();
                if got_ref != exp && failures.len() < 20 {
                    failures.push(format!(
                        "seed {seed} chunk ({cx},{cy}) tile ({x},{y}): got {got_ref:?}, upstream {exp:?}"
                    ));
                }
                tiles_compared += 1;
            }
        }
        chunks += 1;
    }

    // Sanity: the fixture tokens are all valid (colors + parseable shapes).
    assert!(Color::from_name("red").is_some() && Shape::parse("CuCuCuCu").is_ok());

    assert!(
        failures.is_empty(),
        "world-gen mismatches ({} shown):\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(chunks >= 400, "expected many chunks, got {chunks}");
    assert!(
        patches_compared >= 150,
        "expected many patches, got {patches_compared}"
    );
    eprintln!(
        "differential: {chunks} chunks / {tiles_compared} tiles / {patches_compared} patches match upstream exactly"
    );
}
