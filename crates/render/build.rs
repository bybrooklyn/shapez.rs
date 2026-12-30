//! Compiles the WESL shaders to WGSL, and builds CE's pictures, sounds and
//! translations (copied into `assets/`) into the binary, so the game runs
//! from any folder with no data files. (The atlas's sprites come ready
//! made, in `res/sprites.pack`: see `src/sprite_pack.rs`.)

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Entry-point shaders; modules they import are found by WESL itself.
const SHADERS: &[&str] = &["sprite", "backdrop"];

/// Pictures in those folders the game doesn't read as files: the atlas's
/// are in `res/sprites.pack`, the loading one is drawn in code.
const NOT_EMBEDDED: &[&str] = &[
    "res/ui/building_icons/",
    "res/ui/locked_building.png",
    "res/ui/loading.svg",
];

/// Folders of CE's resources the game reads, relative to `assets/` (the
/// same paths as in CE's repository), and the file types kept from them.
const EMBEDDED: &[(&str, &[&str])] = &[
    ("res/ui", &["png", "gif", "svg"]),
    // The sound effects (the music is too large to build in).
    ("res_raw/sounds/sfx", &["wav"]),
    // Every language's strings.
    ("translations", &["yaml"]),
];

/// Single files from CE's `res` the main menu draws.
const EMBEDDED_FILES: &[&str] = &["res/logo.png", "res/logo-tobspr-games.svg"];

/// What the browser build leaves out of the module, by the start of the
/// path: a visitor waits for the module, so it holds what the menu needs
/// and no more. `tools/web/build.sh` copies the rest next to the page (the
/// list it follows is `web_files.txt`, written here), and the game
/// fetches it once it has started, or the moment it's needed.
const FETCHED_ON_THE_WEB: &[&str] = &[
    // Pictures that show only now and then (CE's page loads its
    // `.noinline` images when they're shown, too).
    "res/ui/interactive_tutorial.noinline/",
    "res/ui/building_tutorials/",
    "res/ui/puzzle_",
    // A page can't play a sound before the first click.
    "res_raw/sounds/sfx/",
    // The player's language is fetched before the menu shows; English is
    // in the module, for whatever it lacks.
    "translations/",
];

/// Kept in the module though [`FETCHED_ON_THE_WEB`] names its folder.
const IN_THE_MODULE: &str = "translations/base-en.yaml";

/// The main menu's background video (`src/bg_video.rs`): on the web the
/// module has its first frame, and the rest is fetched under this name.
const VIDEO: &str = "res/bg_render.pack";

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
    first_video_frame();
}

/// The video's pack cut to its first frame (the format is in
/// `tools/assets/bg_render.sh`).
fn first_video_frame() {
    println!("cargo:rerun-if-changed={VIDEO}");
    let pack = std::fs::read(VIDEO).expect("the menu's video");
    let len = u32::from_le_bytes(pack[24..28].try_into().unwrap()) as usize;
    let mut first = pack[..28 + len].to_vec();
    first[4..8].copy_from_slice(&1u32.to_le_bytes());
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("bg_first.pack");
    std::fs::write(out, first).unwrap();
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
                if !NOT_EMBEDDED.iter().any(|n| rel.starts_with(n)) {
                    files.push((rel, path.canonicalize().unwrap()));
                }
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
    let (mut fetched, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|(rel, _)| {
        web && rel != IN_THE_MODULE && FETCHED_ON_THE_WEB.iter().any(|d| rel.starts_with(d))
    });
    if web {
        fetched.push((VIDEO.into(), Path::new(VIDEO).canonicalize().unwrap()));
        fetched.sort();
    }
    // For `tools/web/build.sh`: the path next to the page, a tab, the file.
    let list: String = fetched
        .iter()
        .map(|(rel, path)| format!("{rel}\t{}\n", path.display()))
        .collect();
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("web_files.txt"), list).unwrap();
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
    std::fs::write(out_dir.join("embedded_resources.rs"), out).unwrap();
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
