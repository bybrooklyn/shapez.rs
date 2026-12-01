//! Differential test: runs every shape operation against a fixture generated
//! from the REAL upstream `shape_definition.js` (see
//! `tools/oracle/gen_shape_fixture.mjs`) and asserts the Rust port produces the
//! identical canonical short key for all ~43k cases.
//!
//! Regenerate the fixture with:
//!   node --import ./tools/oracle/register.mjs tools/oracle/gen_shape_fixture.mjs

use serde_json::Value;
use shapez_sim::{Color, Shape};

/// Canonical hash of a shape, matching the oracle's `hashOf` ("EMPTY" sentinel
/// for entirely-empty results).
fn hash_of(s: &Shape) -> String {
    if s.is_entirely_empty() {
        "EMPTY".to_string()
    } else {
        s.to_short_key()
    }
}

fn parse(key: &str) -> Shape {
    Shape::parse(key).unwrap_or_else(|e| panic!("Rust rejected valid key {key:?}: {e}"))
}

#[test]
fn shapes_match_upstream() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/shape_oracle.json"
    );
    let raw = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("read fixture {path}: {e}\n(run the oracle generator first)"));
    let doc: Value = serde_json::from_str(&raw).expect("parse fixture json");
    let entries = doc["entries"].as_array().expect("entries array");

    let mut checked = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for e in entries {
        let op = e["op"].as_str().unwrap();
        let expect = e["expect"].as_str().unwrap();

        let got: String = match op {
            "hash" => parse(e["key"].as_str().unwrap()).to_short_key(),
            "valid" => {
                let v = Shape::is_valid_short_key(e["key"].as_str().unwrap());
                if v { "true".into() } else { "false".into() }
            }
            "rotate_cw" => hash_of(&parse(e["key"].as_str().unwrap()).clone_rotate_cw()),
            "rotate_ccw" => hash_of(&parse(e["key"].as_str().unwrap()).clone_rotate_ccw()),
            "rotate_180" => hash_of(&parse(e["key"].as_str().unwrap()).clone_rotate_180()),
            "cut" => {
                let quads: Vec<usize> = e["quads"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_u64().unwrap() as usize)
                    .collect();
                hash_of(&parse(e["key"].as_str().unwrap()).clone_filtered_by_quadrants(&quads))
            }
            "paint" => {
                let color = Color::from_name(e["color"].as_str().unwrap()).unwrap();
                hash_of(&parse(e["key"].as_str().unwrap()).clone_and_paint_with(color))
            }
            "paint4" => {
                let arr = e["colors"].as_array().unwrap();
                let mut colors = [None; 4];
                for (i, c) in arr.iter().enumerate() {
                    colors[i] = Some(Color::from_name(c.as_str().unwrap()).unwrap());
                }
                hash_of(&parse(e["key"].as_str().unwrap()).clone_and_paint_with_4(colors))
            }
            "stack" => {
                let b = parse(e["bottom"].as_str().unwrap());
                let t = parse(e["top"].as_str().unwrap());
                hash_of(&b.clone_and_stack_with(&t))
            }
            other => panic!("unknown op {other}"),
        };

        if got != expect && failures.len() < 20 {
            failures.push(format!(
                "op={op} entry={e} => got {got:?}, expected {expect:?}"
            ));
        }
        checked += 1;
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} oracle cases mismatched upstream:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(checked > 40_000, "expected a large fixture, got {checked}");
    eprintln!("differential: {checked} shape cases match upstream exactly");
}
