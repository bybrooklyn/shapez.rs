//! The memory a factory takes: builds `shapez --bench`'s factory of
//! `MEM_SIDE` (default 100) and prints the process's resident memory, and
//! the time a tick takes, before any save. Linux only (it reads
//! `/proc/self/status`).
use shapez_sim::World;
use shapez_sim::bench;

fn rss_mb() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|kb| kb.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

fn main() {
    let side: i32 = std::env::var("MEM_SIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(100);
    let before = rss_mb();
    let mut world = World::new(1234, 60.0, Default::default());
    for op in &bench::build(side) {
        bench::apply(&mut world, op);
    }
    let t = std::time::Instant::now();
    let ticks = 300;
    for _ in 0..ticks {
        world.tick();
    }
    let tick_ms = t.elapsed().as_secs_f64() * 1000.0 / f64::from(ticks);
    let buildings = world.entities.len();
    let after = rss_mb();
    println!(
        "side {side}: {buildings} buildings, {:.0} MB ({:.0} bytes a building), {tick_ms:.3} ms a tick",
        after - before,
        (after - before) * 1024.0 * 1024.0 / buildings as f64
    );
}
