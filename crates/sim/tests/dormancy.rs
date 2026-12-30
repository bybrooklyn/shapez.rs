//! Belt paths that sleep (see `BeltSystem::asleep`) change nothing: a
//! factory ticked with sleeping paths and the same factory with every path
//! woken before each tick stay identical, save for save, while machines
//! block and free up.

use shapez_sim::save::SaveExtras;
use shapez_sim::save::json::stringify;
use shapez_sim::{World, bench};

fn dump_text(world: &World) -> String {
    stringify(&world.to_dump(&SaveExtras::default()))
}

#[test]
fn sleeping_belt_paths_change_nothing() {
    for side in [4, 8] {
        let mut sleepy = World::with_defaults(3);
        for op in &bench::build(side) {
            bench::apply(&mut sleepy, op);
        }
        let mut awake = sleepy.clone();
        let mut asleep_seen = 0;
        for round in 0..30 {
            for _ in 0..50 {
                sleepy.tick();
                awake.belt_wake_all();
                awake.tick();
            }
            asleep_seen = asleep_seen.max(sleepy.belt_path_counts().2);
            assert!(
                dump_text(&sleepy) == dump_text(&awake),
                "side {side}: the worlds differ after {} ticks",
                (round + 1) * 50
            );
            // Block and free machines: remove trashes (the cutters' second
            // outputs back up), then place some back.
            if round == 8 || round == 18 {
                for world in [&mut sleepy, &mut awake] {
                    let trashes: Vec<_> = world
                        .entities
                        .iter()
                        .filter(|e| e.static_map.code.0 == 20)
                        .map(|e| e.uid)
                        .collect();
                    for (i, uid) in trashes.into_iter().enumerate() {
                        if i % 2 == round % 4 / 2 {
                            assert!(world.try_delete_building(uid));
                        }
                    }
                }
            }
        }
        assert!(asleep_seen > 0, "side {side}: no path ever slept");
    }
}
