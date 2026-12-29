//! Times `World::to_dump` on the benchmark factory (`DUMP_SIDE`, 30).
use shapez_sim::World;
use shapez_sim::save::SaveExtras;

fn main() {
    let side = std::env::var("DUMP_SIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(30);
    let mut world = World::with_defaults(1);
    for op in shapez_sim::bench::build(side) {
        shapez_sim::bench::apply(&mut world, &op);
    }
    for _ in 0..shapez_sim::bench::FILL_TICKS {
        world.tick();
    }
    let extras = SaveExtras::default();
    let n: usize = std::env::var("DUMP_RUNS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let mut times = Vec::new();
    for _ in 0..n {
        let t = std::time::Instant::now();
        let d = world.to_dump(&extras);
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        let t = std::time::Instant::now();
        let txt = shapez_sim::save::json::stringify(&d);
        if times.len() == 1 {
            println!(
                "stringify {:.2} ms, {} bytes",
                t.elapsed().as_secs_f64() * 1000.0,
                txt.len()
            );
        }
        let t = std::time::Instant::now();
        drop(d);
        let drop_ms = t.elapsed().as_secs_f64() * 1000.0;
        if times.len() == 1 {
            println!("drop {drop_ms:.2} ms");
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "to_dump: min {:.2} median {:.2} max {:.2} ms",
        times[0],
        times[n / 2],
        times[n - 1]
    );
}
