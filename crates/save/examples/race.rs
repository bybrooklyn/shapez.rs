//! The race against another port, on the same factories:
//!
//! - `race export SIDE OUT.bin`: the benchmark factory, filled, as
//!   upstream's `.bin` (any shapez that reads upstream's saves opens it);
//! - `race run FILE.bin [TICKS]`: imports it as the game does, ticks it,
//!   and saves it as the game does, timing each (what holds the frame
//!   and what runs in the background), with the memory used.
use std::time::Instant;

use shapez_save::store::SaveStore;
use shapez_sim::World;
use shapez_sim::save::SaveExtras;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn rss_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("export") => {
            let mut world = World::with_defaults(1);
            if let Some(n) = args[2].strip_prefix("busy") {
                // `busyN`: about N buildings of storages feeding belts 40
                // long into trashes, every belt moving, nothing idle; away
                // from the hub, which another port adds on import.
                use shapez_sim::geometry::{Rotation, TileVec};
                use shapez_sim::{MetaBuilding, Variant};
                // `busyNg`: the storages and trashes placed first, then the
                // belts, so they sit together in memory.
                let (n, grouped) = match n.strip_suffix('g') {
                    Some(n) => (n, true),
                    None => (n, false),
                };
                let n: i32 = n.parse().expect("busyN");
                const LEN: i32 = 40;
                let lines = (n / (LEN + 2)).max(1);
                let per_row = (f64::from(lines).sqrt() as i32).max(1);
                let item =
                    shapez_sim::Item::Shape(shapez_sim::Shape::parse("CuRuSuWu").expect("shape"));
                for grouped_pass in if grouped { 0..2 } else { 2..3 } {
                    for l in 0..lines {
                        let x = 100 + (l % per_row) * 2;
                        let y = (l / per_row) * (LEN + 4);
                        let place = |world: &mut World, m, y| {
                            world
                                .place_building_like_player(
                                    m,
                                    TileVec::new(x, y),
                                    Rotation::R0,
                                    Variant::Default,
                                )
                                .expect("free tile")
                        };
                        if grouped_pass != 1 {
                            let storage = place(&mut world, MetaBuilding::Storage, y + LEN + 1);
                            place(&mut world, MetaBuilding::Trash, y);
                            let s = world.entities.storage_mut(storage).unwrap();
                            s.stored_item = Some(item);
                            s.stored_count = u64::from(u32::MAX);
                        }
                        if grouped_pass != 0 {
                            for dy in 1..=LEN {
                                place(&mut world, MetaBuilding::Belt, y + dy);
                            }
                        }
                    }
                }
                for _ in 0..600 {
                    world.tick();
                }
            } else {
                let side: i32 = args[2].parse().expect("side");
                for op in shapez_sim::bench::build(side) {
                    shapez_sim::bench::apply(&mut world, &op);
                }
                for _ in 0..shapez_sim::bench::FILL_TICKS {
                    world.tick();
                }
            }
            let data = shapez_save::file::SavegameData {
                dump: Some(world.to_dump(&SaveExtras::default())),
                last_update: 1_767_000_000_000.0,
                mods: Vec::new(),
            };
            if args[3].ends_with(".json") {
                // The savegame object as upstream's JSON, uncompressed, for a
                // port that reads only shapez.io's older container.
                let mut top = shapez_sim::save::Object::new();
                top.insert("version", 1010.0.into());
                top.insert("dump", data.dump.clone().expect("dump"));
                let text = shapez_sim::save::json::stringify(&top.into());
                std::fs::write(&args[3], text).expect("write");
            } else {
                std::fs::write(&args[3], data.to_bytes()).expect("write");
            }
            println!("{} buildings", world.entities.len());
        }
        Some("loadprof") => {
            // Where a load's time goes: the file's text, then the game.
            let bytes = std::fs::read(&args[2]).expect("read");
            for _ in 0..3 {
                let t = Instant::now();
                let (data, _) = shapez_save::store::read_file(&bytes).expect("read");
                let read_ms = ms(t);
                let dump = data.dump.expect("dump");
                let t = Instant::now();
                let (world, _, _) = World::from_dump_repairing(&dump, 60.0).expect("load");
                let world_ms = ms(t);
                let t = Instant::now();
                drop(dump);
                let drop_ms = ms(t);
                println!(
                    "read {read_ms:.1} ms, from_dump {world_ms:.1} ms, drop the dump {drop_ms:.1} ms, {} buildings",
                    world.entities.len()
                );
            }
        }
        Some("run") => run(
            &args[2],
            args.get(3).and_then(|s| s.parse().ok()).unwrap_or(600),
        ),
        _ => eprintln!("usage: race export SIDE OUT.bin | race run FILE.bin [TICKS]"),
    }
}

fn run(file: &str, ticks: usize) {
    let mut bytes = std::fs::read(file).expect("read");
    if file.ends_with(".json") {
        // Upstream's savegame object, uncompressed (from another port):
        // put into this game's own file to import it.
        let text = String::from_utf8(bytes).expect("utf-8");
        let value = shapez_sim::save::json::parse(&text).expect("json");
        let shapez_sim::save::Value::Object(o) = value else {
            panic!("not an object")
        };
        let data = shapez_save::file::SavegameData {
            dump: o.get("dump").cloned(),
            last_update: 1_767_000_000_000.0,
            mods: Vec::new(),
        };
        bytes = shapez_save::text::to_text(&data).into_bytes();
    }
    let dir = std::env::temp_dir().join(format!("race-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = SaveStore::open(&dir).expect("store");
    let rss0 = rss_mb();
    let t = Instant::now();
    let id = store.import(&bytes).expect("import");
    let import_ms = ms(t);
    let t = Instant::now();
    let loaded = store.load(&id, 60.0).expect("load");
    let load_ms = ms(t);
    let mut world = loaded.world;
    let extras = loaded.extras;
    println!(
        "import {import_ms:.1} ms + load {load_ms:.1} ms, {} buildings, rss {:.0} MB (+{:.0})",
        world.entities.len(),
        rss_mb(),
        rss_mb() - rss0
    );
    // A minute of game first: the belts fill from the miners.
    for _ in 0..3600 {
        world.tick();
    }
    let (paths, with_items, asleep) = world.belt_path_counts();
    println!("belt paths: {paths}, {with_items} carrying items, {asleep} of those asleep");
    let mut times = Vec::with_capacity(ticks);
    let all = Instant::now();
    for _ in 0..ticks {
        let t = Instant::now();
        world.tick();
        times.push(ms(t));
    }
    let total = ms(all);
    if std::env::var_os("RACE_SPIKES").is_some() {
        let mut idx: Vec<usize> = (0..ticks).collect();
        idx.sort_by(|&a, &b| times[b].total_cmp(&times[a]));
        let top: Vec<String> = idx[..20.min(ticks)]
            .iter()
            .map(|&i| format!("{i}:{:.2}", times[i]))
            .collect();
        println!("slowest: {}", top.join(" "));
    }
    times.sort_by(f64::total_cmp);
    println!(
        "ticks: {ticks} in {total:.1} ms, mean {:.3} ms, median {:.3}, p99 {:.3}, max {:.3}",
        total / ticks as f64,
        times[ticks / 2],
        times[ticks * 99 / 100],
        times[ticks - 1]
    );
    if let Some(n) = std::env::var("RACE_SAVES")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
    {
        let mut v = Vec::new();
        for _ in 0..n {
            let t = Instant::now();
            store.save(&id, &world, &extras).expect("save");
            v.push(ms(t));
            store.flush().expect("flush");
        }
        v.sort_by(f64::total_cmp);
        println!("saves: median {:.3} ms, best {:.3}", v[n / 2], v[0]);
    }
    for _ in 0..3 {
        let t = Instant::now();
        store.save(&id, &world, &extras).expect("save");
        let frame_ms = ms(t);
        let t = Instant::now();
        store.flush().expect("flush");
        let background_ms = ms(t);
        let size = std::fs::metadata(store.path_of(&id)).map_or(0, |m| m.len());
        println!(
            "save: {frame_ms:.2} ms (main thread), {background_ms:.1} ms (background), {:.1} kB",
            size as f64 / 1e3
        );
    }
    for _ in 0..5 {
        let t = Instant::now();
        let loaded = store.load(&id, 60.0).expect("load");
        let load_ms = ms(t);
        assert!(loaded.report.is_empty(), "{:?}", loaded.report);
        println!("load of that save: {load_ms:.1} ms");
    }
    println!("rss at end {:.0} MB", rss_mb());
    let _ = std::fs::remove_dir_all(&dir);
}
