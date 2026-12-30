//! The game window: `shapez [--saves DIR] [--new | --continue]`.
//!
//! `shapez --bench [SIDE] [TICKS]` runs the headless benchmark instead (no
//! window): a factory of SIDE x SIDE belt loops, timed over TICKS logic
//! ticks. `shapez --bench-ops SIDE` prints the same build as the oracle's
//! scenario ops, for `tools/bench/upstream_bench.mjs`.
//!
//! Opens on the main menu with the savegames in the saves folder (`--new`
//! starts a new game there instead, `--continue` the most recent one), runs
//! the game loop at the display's refresh rate and saves when the window
//! closes.

use shapez_app::window::{App, WindowOptions};
use winit::event_loop::{ControlFlow, EventLoop};

fn options() -> Result<WindowOptions, String> {
    let mut saves = shapez_save::store::default_saves_dir();
    let mut new_game = false;
    let mut continue_game = false;
    let mut frames = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--saves" => saves = Some(args.next().ok_or("--saves needs a folder")?.into()),
            "--new" => new_game = true,
            "--continue" => continue_game = true,
            "--frames" => {
                frames = Some(
                    args.next()
                        .and_then(|n| n.parse().ok())
                        .ok_or("--frames needs a number")?,
                )
            }
            "-h" | "--help" => {
                println!("usage: shapez [--saves DIR] [--new | --continue]");
                println!("       shapez --bench [SIDE] [TICKS]   (headless benchmark)");
                println!("       shapez --bench-ops [SIDE]       (the benchmark's build as JSON)");
                println!("       shapez --repair FILE            (repair a damaged savegame file)");
                println!(
                    "       shapez --text FILE              (write a savegame out as readable text)"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(WindowOptions {
        saves: saves.ok_or("no folder for savegames; pass --saves DIR")?,
        new_game,
        continue_game,
        frames,
        each_frame: None,
        size: None,
    })
}
/// Writes `data` as text next to the savegame file it came from, as
/// `NAME-{what}.shapez`, which the game imports like any other.
fn write_text(
    path: &std::path::Path,
    what: &str,
    data: &shapez_save::SavegameData,
) -> Result<(), String> {
    let stem = path
        .file_stem()
        .map_or("savegame".into(), |s| s.to_string_lossy());
    let out = path.with_file_name(format!("{stem}-{what}.{}", shapez_save::text::EXTENSION));
    std::fs::write(&out, shapez_save::text::to_text(data))
        .map_err(|e| format!("{}: {e}", out.display()))?;
    println!("wrote {}", out.display());
    Ok(())
}

/// `shapez --text FILE`: a savegame file (shapez.rs's or upstream's) as
/// JSON with a line per building, to read, compare or edit.
fn text(file: Option<&str>) -> Result<(), String> {
    let path = std::path::Path::new(file.ok_or("--text needs a savegame file")?);
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (data, left_out) =
        shapez_save::store::read_file(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    for line in &left_out {
        println!("- {line}");
    }
    write_text(path, "text", &data)
}

/// `shapez --repair FILE`: loads a savegame file (shapez.rs's or
/// upstream's), repairing what can be, and writes the result next to it as
/// text, `NAME-repaired.shapez`, saying what was changed.
fn repair(file: Option<&str>) -> Result<(), String> {
    let path = std::path::Path::new(file.ok_or("--repair needs a savegame file")?);
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let loaded = shapez_save::store::load_file(path, &bytes, 60.0).map_err(|e| e.to_string())?;
    if loaded.report.is_empty() {
        println!("{} is sound; nothing to repair", path.display());
        return Ok(());
    }
    for line in &loaded.report {
        println!("- {line}");
    }
    let data = shapez_save::SavegameData {
        dump: Some(loaded.world.to_dump(&loaded.extras)),
        last_update: shapez_save::store::now_ms(),
        mods: Vec::new(),
    };
    write_text(path, "repaired", &data)
}

/// `--bench`, `--bench-ops`, `--repair` and `--text`, which run without a window;
/// returns whether one of them ran.
fn headless() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, default: u64| -> u64 {
        args.get(i).and_then(|a| a.parse().ok()).unwrap_or(default)
    };
    match args.first().map(String::as_str) {
        Some("--bench") => {
            let report = shapez_sim::bench::run(num(1, 30) as i32, num(2, 3000));
            println!("{report}");
            true
        }
        Some(command @ ("--repair" | "--text")) => {
            let run = if command == "--text" { text } else { repair };
            if let Err(e) = run(args.get(1).map(String::as_str)) {
                eprintln!("shapez: {e}");
                std::process::exit(1);
            }
            true
        }
        Some("--bench-ops") => {
            println!(
                "{}",
                shapez_sim::bench::to_json(&shapez_sim::bench::build(num(1, 30) as i32))
            );
            true
        }
        _ => false,
    }
}

fn main() {
    if headless() {
        return;
    }
    let options = match options() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("shapez: {e}");
            std::process::exit(2);
        }
    };
    let event_loop = match EventLoop::new() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("shapez: no display: {e}");
            std::process::exit(1);
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(options);
    let result = event_loop.run_app(&mut app);
    let error = app.error.take();
    // Dropping the game waits for its savegame writes.
    drop(app);
    if let Err(e) = result {
        eprintln!("shapez: {e}");
        std::process::exit(1);
    }
    if let Some(e) = error {
        eprintln!("shapez: {e}");
        std::process::exit(1);
    }
}
