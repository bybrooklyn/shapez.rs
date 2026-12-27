//! Compiles the WESL shaders to WGSL, and builds CE's pictures, sounds and
//! translations (copied into `assets/`) into the binary, so the game runs
//! from any folder with no data files.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Entry-point shaders; modules they import are found by WESL itself.
const SHADERS: &[&str] = &["sprite", "backdrop"];

/// Folders of CE's resources the game reads, relative to `assets/` (the
/// same paths as in CE's repository), and the file types kept from them.
const EMBEDDED: &[(&str, &[&str])] = &[
    ("res_raw/sprites", &["png"]),
    ("res/ui", &["png", "gif", "svg"]),
    // The sound effects (the music is too large to build in).
    ("res_raw/sounds/sfx", &["wav"]),
    // Every language's strings.
    ("translations", &["yaml"]),
];

/// Single files from CE's `res` the main menu draws.
const EMBEDDED_FILES: &[&str] = &["res/logo.png", "res/logo-tobspr-games.svg"];

/// Folders the browser build leaves out of the module (13 MB of the 31):
/// pictures that show only now and then. `tools/web/build.sh` copies them
/// next to the page, and the game fetches them once it has started (as
/// CE's page loads its `.noinline` images when they're shown).
const FETCHED_ON_THE_WEB: &[&str] = &[
    "res/ui/interactive_tutorial.noinline/",
    "res/ui/building_tutorials/",
];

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
    // `$SHAPEZ_UPSTREAM` builds from a CE checkout instead.
    let upstream = match std::env::var_os("SHAPEZ_UPSTREAM") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets"),
    };
    let mut files = Vec::new();
    for (dir, exts) in EMBEDDED {
        let root = upstream.join(dir);
        if !root.is_dir() {
            panic!("CE's resources are missing at {}", root.display());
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
            .unwrap_or_else(|_| panic!("CE's {rel} is missing"));
        files.push((rel.to_string(), path));
    }
    files.sort();
    let web = std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
    let (fetched, files): (Vec<_>, Vec<_>) = files
        .into_iter()
        .partition(|(rel, _)| web && FETCHED_ON_THE_WEB.iter().any(|d| rel.starts_with(d)));
    let mut out = String::from("pub static FETCHED: &[&str] = &[\n");
    for (rel, _) in &fetched {
        writeln!(out, "    {rel:?},").unwrap();
    }
    out.push_str("];\n");
    out.push_str("pub static FILES: &[(&str, &[u8])] = &[\n");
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
