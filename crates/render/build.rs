//! Compiles the WESL shaders to WGSL, and builds upstream's pictures into
//! the binary so the game runs from any folder with no data files.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Entry-point shaders; modules they import are found by WESL itself.
const SHADERS: &[&str] = &["sprite", "backdrop"];

/// Folders of upstream's resources the game reads, relative to the
/// submodule, and the file types kept from them.
const EMBEDDED: &[(&str, &[&str])] = &[
    ("res_raw/sprites", &["png"]),
    ("res/ui", &["png", "gif", "svg"]),
    // The sound effects (the music is too large to build in).
    ("res_raw/sounds/sfx", &["wav"]),
    // Every language's strings.
    ("translations", &["yaml"]),
];

/// Single files from upstream's `res` the main menu draws.
const EMBEDDED_FILES: &[&str] = &["res/logo.png", "res/logo-tobspr-games.svg"];

fn main() {
    for shader in SHADERS {
        let result = wesl::Compiler::default()
            .compile(format!("src/shaders/{shader}.wesl"))
            .inspect_err(|e| eprintln!("{e}"))
            .expect("WESL compilation failed");
        result.emit_rerun_if_changed();
        result.write_artifact(shader);
    }
    embed_resources();
}

fn embed_resources() {
    println!("cargo:rerun-if-env-changed=SHAPEZ_UPSTREAM");
    let upstream = match std::env::var_os("SHAPEZ_UPSTREAM") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
            .join("../../upstream/shapez-community-edition"),
    };
    let mut files = Vec::new();
    for (dir, exts) in EMBEDDED {
        let root = upstream.join(dir);
        if !root.is_dir() {
            panic!(
                "upstream's resources are missing at {}: run `git submodule update --init` \
                 (or set SHAPEZ_UPSTREAM to a shapez CE checkout)",
                root.display()
            );
        }
        println!("cargo:rerun-if-changed={}", root.display());
        walk(&root, &mut |path| {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if exts.contains(&ext) {
                let rel = path.strip_prefix(&upstream).unwrap();
                let rel = rel.to_str().expect("utf-8 path").replace('\\', "/");
                files.push((rel, path.canonicalize().unwrap()));
            }
        });
    }
    for rel in EMBEDDED_FILES {
        let path = upstream.join(rel);
        println!("cargo:rerun-if-changed={}", path.display());
        let path = path
            .canonicalize()
            .unwrap_or_else(|_| panic!("upstream's {rel} is missing"));
        files.push((rel.to_string(), path));
    }
    files.sort();
    let mut out = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (rel, path) in &files {
        writeln!(
            out,
            "    ({rel:?}, include_bytes!({:?})),",
            path.to_str().unwrap()
        )
        .unwrap();
    }
    out.push_str("];\n");
    let dest = Path::new(&std::env::var("OUT_DIR").unwrap()).join("embedded_resources.rs");
    std::fs::write(dest, out).unwrap();
}

fn walk(dir: &Path, f: &mut dyn FnMut(&Path)) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            println!("cargo:rerun-if-changed={}", path.display());
            walk(&path, f);
        } else {
            f(&path);
        }
    }
}
