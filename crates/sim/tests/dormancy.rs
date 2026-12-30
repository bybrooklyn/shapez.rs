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

/// A small random number generator (xorshift).
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Everything in a world that ticking can change, as text: the save, and
/// the entities with the state a save leaves out (overlays, pins).
fn state(world: &World) -> String {
    // (Less the belts' sleep bookkeeping, which the awake world, woken
    // every tick, keeps differently.)
    let entities = format!("{:?}", world.entities);
    let mut kept = String::with_capacity(entities.len());
    let mut rest = entities.as_str();
    while let Some(at) = rest.find("refused_in_sleep: RefusedInSleep(") {
        kept.push_str(&rest[..at]);
        rest = &rest[at..];
        rest = &rest[rest.find(')').expect("closed") + 1..];
    }
    kept.push_str(rest);
    format!("{}\n{kept}", dump_text(world))
}

/// Machines and storages that sleep (see `Sleepers`) change nothing: a
/// factory ticked with them sleeping and the same factory with all of them
/// woken before each tick stay identical, while everything that can wake
/// one happens to it. Belts back up and free (trashes removed and put
/// back), buildings are placed and deleted at random (machines, storages,
/// tunnels, wires, filters, levers, signals), blueprints are pasted,
/// upgrades change speeds, and the sleeping factory is saved and loaded.
#[test]
fn sleeping_machines_change_nothing() {
    use shapez_sim::Item;
    use shapez_sim::blueprint::{BLUEPRINT_SHAPE_KEY, Blueprint};
    use shapez_sim::building::{BuildingCode, try_building_data};
    use shapez_sim::color::Color;
    use shapez_sim::geometry::{Rotation, TileVec};

    let codes: Vec<_> = (1..=64)
        .filter(|&c| c != 26)
        .filter_map(|c| try_building_data(BuildingCode(c)))
        .collect();
    let rotations = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270];
    for (side, seed) in [(4, 1), (6, 2), (8, 3)] {
        let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ seed);
        let mut sleepy = World::with_defaults(3);
        for op in &bench::build(side) {
            bench::apply(&mut sleepy, op);
        }
        let (min, max) = sleepy.entities.iter().fold(
            ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN)),
            |((x0, y0), (x1, y1)), e| {
                let o = e.static_map.origin;
                ((x0.min(o.x), y0.min(o.y)), (x1.max(o.x), y1.max(o.y)))
            },
        );
        let mut awake = sleepy.clone();
        let (mut machines_seen, mut storages_seen) = (0, 0);
        let mut saved_asleep = 0;
        for round in 0..80 {
            for _ in 0..40 {
                sleepy.tick();
                awake.machine_wake_all();
                awake.belt_wake_all();
                awake.tick();
            }
            let (machines, storages) = sleepy.machine_sleep_counts();
            machines_seen = machines_seen.max(machines);
            storages_seen = storages_seen.max(storages);
            let (a, b) = (state(&sleepy), state(&awake));
            if a != b {
                let at = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
                let from = at.saturating_sub(300);
                panic!(
                    "side {side}: the worlds differ after round {round}:\n{}\n---\n{}",
                    &a[from..(at + 200).min(a.len())],
                    &b[from..(at + 200).min(b.len())]
                );
            }
            let ids: Vec<_> = sleepy.entities.iter().map(|e| e.uid).collect();
            let tile = |r: &mut Random| {
                TileVec::new(
                    min.0 - 2 + r.below((max.0 - min.0 + 5) as usize) as i32,
                    min.1 - 2 + r.below((max.1 - min.1 + 5) as usize) as i32,
                )
            };
            match round % 8 {
                // Remove or put back trashes: cutters' second outputs back
                // up and free.
                0 | 4 => {
                    for world in [&mut sleepy, &mut awake] {
                        let trashes: Vec<_> = world
                            .entities
                            .iter()
                            .filter(|e| e.static_map.code.0 == 20)
                            .map(|e| e.uid)
                            .collect();
                        for (i, uid) in trashes.into_iter().enumerate() {
                            if i % 3 == round % 3 {
                                assert!(world.try_delete_building(uid));
                            }
                        }
                    }
                }
                // Delete a few buildings.
                1 => {
                    for _ in 0..1 + random.below(4) {
                        let id = ids[random.below(ids.len())];
                        assert_eq!(
                            sleepy.try_delete_building(id),
                            awake.try_delete_building(id)
                        );
                    }
                }
                // Place a few, any kind, wires and storages included.
                2 | 6 => {
                    for _ in 0..2 + random.below(8) {
                        let data = codes[random.below(codes.len())];
                        let at = tile(&mut random);
                        let rotation = rotations[random.below(4)];
                        let a = sleepy.place_building_like_player(
                            data.meta,
                            at,
                            rotation,
                            data.variant,
                        );
                        let b =
                            awake.place_building_like_player(data.meta, at, rotation, data.variant);
                        assert_eq!(a, b);
                    }
                }
                // Paste a blueprint of some of the factory.
                3 => {
                    let picked: Vec<_> = (0..4 + random.below(16))
                        .map(|_| ids[random.below(ids.len())])
                        .collect();
                    let at = tile(&mut random);
                    if let Some(mut blueprint) = Blueprint::from_uids(&sleepy, &picked) {
                        // As the game does: only what the hub can pay for.
                        if !blueprint.can_afford(&sleepy) {
                            for world in [&mut sleepy, &mut awake] {
                                world
                                    .hub_goals
                                    .stored_shapes
                                    .add(BLUEPRINT_SHAPE_KEY, blueprint.cost());
                            }
                        }
                        let mut copy = blueprint.clone();
                        assert_eq!(
                            blueprint.try_place(&mut sleepy, at),
                            copy.try_place(&mut awake, at)
                        );
                    }
                }
                // Upgrades: belts and machines run faster.
                5 => {
                    for world in [&mut sleepy, &mut awake] {
                        world.improvements.processors *= 1.5;
                        world.improvements.belt *= 1.25;
                        world.improvements.painting *= 2.0;
                    }
                }
                // Signals and levers change; then save the sleeping
                // factory and go on from the loaded one.
                _ => {
                    for &id in &ids {
                        if random.below(6) != 0 {
                            continue;
                        }
                        let item = if random.below(2) == 0 {
                            Item::Color(Color::Red)
                        } else {
                            Item::Boolean(random.below(2) == 0)
                        };
                        let toggle = random.below(2) == 0;
                        for world in [&mut sleepy, &mut awake] {
                            if let Some(e) = world.entities.get_mut(id) {
                                if let Some(signal) = e.constant_signal_mut() {
                                    *signal = Some(item);
                                }
                                if toggle && let Some(on) = e.lever_mut() {
                                    *on = !*on;
                                }
                            }
                        }
                    }
                    let (machines, storages) = sleepy.machine_sleep_counts();
                    saved_asleep += machines + storages;
                    let extras = SaveExtras::default();
                    let (loaded, _) =
                        World::from_snapshot(&sleepy.snapshot(&extras), 60.0).expect("loads");
                    let (loaded_awake, _) =
                        World::from_snapshot(&awake.snapshot(&extras), 60.0).expect("loads");
                    sleepy = loaded;
                    awake = loaded_awake;
                }
            }
        }
        assert!(machines_seen > 0, "side {side}: no machine ever slept");
        assert!(storages_seen > 0, "side {side}: no storage ever slept");
        assert!(saved_asleep > 0, "side {side}: nothing slept when saved");
    }
}
