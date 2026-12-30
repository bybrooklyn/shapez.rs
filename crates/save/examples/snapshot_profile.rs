//! Times what a save costs the frame on the benchmark factory
//! (`SNAP_SIDE`, 100): cloning the world, and writing its text.
use shapez_sim::World;
use shapez_sim::save::SaveExtras;

fn main() {
    let side = std::env::var("SNAP_SIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(100);
    let mut world = World::with_defaults(1);
    for op in shapez_sim::bench::build(side) {
        shapez_sim::bench::apply(&mut world, &op);
    }
    for _ in 0..shapez_sim::bench::FILL_TICKS {
        world.tick();
    }
    let extras = SaveExtras::default();
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let copy = world.clone();
        let clone_ms = ms(t);
        let t = std::time::Instant::now();
        let e = world.entities.clone();
        let e_ms = ms(t);
        let t = std::time::Instant::now();
        let b = world.belts.clone();
        let b_ms = ms(t);
        let t = std::time::Instant::now();
        let m = world.map.clone();
        let m_ms = ms(t);
        println!("  entities {e_ms:.1} ms, belts {b_ms:.1} ms, map {m_ms:.1} ms");
        drop((e, b, m));
        let mut out = Vec::new();
        let t = std::time::Instant::now();
        world.write_entity_lines(&mut out);
        let el = ms(t);
        let t = std::time::Instant::now();
        world.write_belt_path_lines(&mut out);
        println!("  entity lines {el:.1} ms, path lines {:.1} ms", ms(t));
        let t = std::time::Instant::now();
        let text = shapez_save::text::world_to_text(&copy, &extras, 0.0);
        let text_ms = ms(t);
        let t = std::time::Instant::now();
        drop(copy);
        let drop_ms = ms(t);
        println!(
            "{} entities: clone {clone_ms:.1} ms, text {text_ms:.1} ms ({} MB), drop {drop_ms:.1} ms",
            world.entities.len(),
            text.len() / 1_000_000
        );
    }
}
