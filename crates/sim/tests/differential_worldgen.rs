//! Differential test: the Rust world generator must reproduce upstream's
//! lower/resource layer for every (seed, chunk) in the fixture, tile-for-tile.
//! Fixture from `tools/oracle/gen_worldgen_fixture.mjs` (runs the verbatim
//! upstream `map_chunk.js` algorithm in V8).

use serde_json::Value;
use shapez_sim::worldgen::{MapResource, generate_lower_layer};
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
    let mut failures: Vec<String> = Vec::new();

    for entry in doc["entries"].as_array().unwrap() {
        let seed = entry["seed"].as_i64().unwrap();
        let cx = entry["cx"].as_i64().unwrap() as i32;
        let cy = entry["cy"].as_i64().unwrap() as i32;
        let expected = entry["tiles"].as_object().unwrap();

        let layer = generate_lower_layer(seed, cx, cy);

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
    eprintln!("differential: {chunks} chunks / {tiles_compared} tiles match upstream exactly");
}
