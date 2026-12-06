//! Every upstream translation file, read by `translations::parse_yaml`,
//! checked against js-yaml's reading of it (tests/fixtures/
//! translations_oracle.json, from tools/oracle/gen_translations_fixture.mjs).

use shapez_render::translations::{Strings, load_file};

fn fnv(rows: &[(String, String)]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for (p, v) in rows {
        for b in p.bytes().chain([0]).chain(v.bytes()).chain(*b"\n") {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

#[test]
fn every_language_reads_as_js_yaml_reads_it() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/translations_oracle.json"
    ))
    .unwrap();
    let oracle: serde_json::Value = serde_json::from_str(&text).unwrap();
    let oracle = oracle.as_object().unwrap();
    assert!(oracle.len() > 30);
    let mut failures = Vec::new();
    for (lang, want) in oracle {
        let mut rows: Strings = load_file(lang).unwrap_or_else(|e| panic!("{e}"));
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let count = want["count"].as_u64().unwrap() as usize;
        if rows.len() != count || fnv(&rows) != want["digest"].as_str().unwrap() {
            let bad: Vec<&String> = want["sections"]
                .as_object()
                .unwrap()
                .iter()
                .filter(|(section, digest)| {
                    let part: Vec<_> = rows
                        .iter()
                        .filter(|(p, _)| p == *section || p.starts_with(&format!("{section}.")))
                        .cloned()
                        .collect();
                    fnv(&part) != digest.as_str().unwrap()
                })
                .map(|(s, _)| s)
                .collect();
            failures.push(format!(
                "{lang}: {} of {count} strings, sections {bad:?}",
                rows.len()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
