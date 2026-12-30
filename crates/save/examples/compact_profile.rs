//! Where the time of a save and a load goes, and how big the file's blocks
//! are, for a savegame file: `compact_profile FILE [TICKS]`.
use shapez_sim::World;
use shapez_sim::save::compact::{Block, Snapshot};
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).expect("read");
    let ticks: u32 = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(0);
    let dump = if args[1].ends_with(".json") {
        let text = String::from_utf8(bytes).expect("utf-8");
        let value = shapez_sim::save::json::parse(&text).expect("json");
        value.as_object().and_then(|o| o.get("dump")).cloned()
    } else {
        shapez_save::store::read_file(&bytes).expect("read").0.dump
    }
    .expect("a game");
    let (mut world, extras, _) = World::from_dump_repairing(&dump, 60.0).expect("load");
    drop(dump);
    for _ in 0..ticks {
        world.tick();
    }
    let mut snapshot: Option<Snapshot> = None;
    for _ in 0..7 {
        let t = Instant::now();
        let s = world.snapshot(&extras);
        print!("snapshot {:.2} ms; ", ms(t));
        snapshot = Some(s);
    }
    println!();
    let s = snapshot.expect("a snapshot");
    let raw = |b: &[Block]| b.iter().map(|b| b.bytes.len()).sum::<usize>();
    println!(
        "{} buildings: {} blocks of {} bytes, {} of paths of {} bytes",
        s.building_count(),
        s.entities.len(),
        raw(&s.entities),
        s.belt_paths.len(),
        raw(&s.belt_paths)
    );
    for level in [1, 3, 5, 6, 7, 8, 9, 10] {
        let t = Instant::now();
        let pack = |blocks: &[Block]| -> Vec<Vec<u8>> {
            blocks
                .iter()
                .map(|b| miniz_oxide::deflate::compress_to_vec(&b.bytes, level))
                .collect()
        };
        let (a, b) = (pack(&s.entities), pack(&s.belt_paths));
        let pack_ms = ms(t);
        let size = |v: &[Vec<u8>]| v.iter().map(Vec::len).sum::<usize>();
        let t = Instant::now();
        for v in a.iter().chain(&b) {
            miniz_oxide::inflate::decompress_to_vec(v).expect("inflate");
        }
        println!(
            "level {level}: {pack_ms:.1} ms, {} + {} = {} bytes, back in {:.1} ms",
            size(&a),
            size(&b),
            size(&a) + size(&b),
            ms(t)
        );
    }
    for _ in 0..5 {
        let t = Instant::now();
        let w = World::from_snapshot(&s, 60.0).expect("load");
        print!("load {:.1} ms; ", ms(t));
        drop(w);
    }
    println!();
}
