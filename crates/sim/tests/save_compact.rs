//! The save file's blocks (`save::compact`) against the dump: a snapshot
//! gives the dump back value for value, loading one gives the very world
//! that loading the dump gives, and it is refused exactly when the dump is.

use shapez_sim::building::{BuildingCode, try_building_data};
use shapez_sim::color::Color;
use shapez_sim::geometry::{Direction, Rotation, TileVec};
use shapez_sim::map::MapChunk;
use shapez_sim::save::compact::{Snapshot, Unread};
use shapez_sim::save::{SaveExtras, Value};
use shapez_sim::{Item, MetaBuilding, Shape, Variant, World, bench};

/// Everything in a world, as text (the chunk index, a hash map, aside, and
/// the chunks' stamps, which no two chunks share).
pub fn everything(world: &World) -> String {
    let chunk = |chunk: &MapChunk| {
        let text = format!("{chunk:?}");
        let end = format!(", stamp: {} }}", chunk.stamp());
        text.strip_suffix(&end)
            .expect("stamp comes last")
            .to_owned()
    };
    let mut parts = vec![
        format!("{:?}", world.entities),
        format!("{:?}", world.belts),
        world.map.chunks().iter().map(chunk).collect(),
        format!("{:?} {:?}", world.time, world.tickrate),
        format!("{:?} {:?}", world.improvements, world.hub_goals),
        format!("{:?}", world.wires),
        format!("{:?}", world.analytics),
    ];
    parts.push(format!(
        "{:?} {:?} {} {} {:?} {:?}",
        world.ejector_stale_area,
        world.underground_stale_area,
        world.miner_needs_recompute,
        world.game_initialized,
        world.current_layer,
        world.mode
    ));
    parts.join("\n")
}

/// The checks for one game; whether a loader takes it.
fn check(world: &World, extras: &SaveExtras) -> bool {
    let dump = world.to_dump(extras);
    let snapshot = world.snapshot(extras);
    let (back, unread) = snapshot.to_dump();
    assert!(back == dump, "the snapshot's dump differs");
    assert_eq!(unread, Unread::default());
    let slow = World::from_dump(&dump, 60.0);
    let fast = World::from_snapshot(&snapshot, 60.0);
    match (slow, fast) {
        (Ok((mut a, ax)), Some((mut b, bx))) => {
            assert_eq!(ax, bx);
            assert!(everything(&a) == everything(&b), "the worlds differ");
            let kept = Snapshot::of_loaded_dump(&dump, &a);
            assert!(kept.to_dump().0 == dump, "a loaded dump isn't kept");
            for _ in 0..200 {
                a.tick();
                b.tick();
            }
            assert!(everything(&a) == everything(&b), "the worlds part ways");
            true
        }
        (Err(_), None) => false,
        (slow, fast) => panic!(
            "from_dump: {:?}, from_snapshot: {}",
            slow.map(|_| "loads").map_err(|e| e.to_string()),
            if fast.is_some() { "loads" } else { "refuses" }
        ),
    }
}

/// The benchmark's factory, `ticks` after it was filled.
fn factory(side: i32, ticks: u32) -> World {
    let mut world = World::with_defaults(7);
    for op in &bench::build(side) {
        bench::apply(&mut world, op);
    }
    for _ in 0..ticks {
        world.tick();
    }
    world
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

#[test]
fn factories_load_the_same_either_way() {
    // No buildings, a new game, a few, and enough for several blocks and
    // threads.
    assert!(check(&World::with_defaults(3), &SaveExtras::default()));
    let mut new = World::new_game(1234, 60.0, Default::default());
    assert!(check(&new, &SaveExtras::default()));
    new.tick();
    assert!(check(&new, &SaveExtras::default()));
    for ticks in [0, 1, 700] {
        assert!(check(&factory(3, ticks), &SaveExtras::default()));
    }
    assert!(check(&factory(17, 650), &SaveExtras::default()));
}

/// Every kind of building at random, with belts wandering between them,
/// items of many shapes and colors, signals, levers, and holes where
/// buildings were removed: nothing like the benchmark's neat rows. The items
/// are of `sorts` sorts.
fn messy(buildings: usize, sorts: usize, seed: u64) -> World {
    let mut random = Random(seed);
    let mut world = World::new_game(seed as i64, 60.0, Default::default());
    let side = ((buildings * 4) as f64).sqrt() as usize;
    let codes: Vec<_> = (1..=64)
        .filter(|&c| c != 26)
        .filter_map(|c| try_building_data(BuildingCode(c)))
        .collect();
    let colors = ["u", "r", "g", "b", "y", "p", "c", "w"];
    let part = |r: &mut Random| {
        let shape = ["R", "C", "S", "W"][r.below(4)];
        format!("{shape}{}", colors[r.below(8)])
    };
    let any_item = |r: &mut Random| {
        if r.below(4) == 0 {
            return Item::Color(Color::from_shortcode(b"rgbypcwu"[r.below(8)] as char).unwrap());
        }
        let layers: Vec<String> = (0..=r.below(4))
            .map(|_| (0..4).map(|_| part(r)).collect())
            .collect();
        Item::Shape(Shape::parse(&layers.join(":")).unwrap())
    };
    let items: Vec<Item> = (0..sorts).map(|_| any_item(&mut random)).collect();
    let item = |r: &mut Random| items[r.below(sorts)];
    let rotations = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270];
    while world.entities.len() < buildings {
        let mut at = TileVec::new(
            random.below(side) as i32 - side as i32 / 2,
            random.below(side) as i32 - side as i32 / 2,
        );
        if random.below(3) == 0 {
            // A belt that turns now and then.
            let mut rotation = rotations[random.below(4)];
            for _ in 0..random.below(60) {
                world.place_building_like_player(
                    MetaBuilding::Belt,
                    at,
                    rotation,
                    Variant::Default,
                );
                at = at + Direction::Top.rotated(rotation).to_vector();
                if random.below(6) == 0 {
                    rotation = rotations[random.below(4)];
                }
            }
        } else {
            let data = codes[random.below(codes.len())];
            let rotation = rotations[random.below(4)];
            world.place_building_like_player(data.meta, at, rotation, data.variant);
        }
    }
    let ids: Vec<_> = world.entities.iter().map(|e| e.uid).collect();
    for &id in &ids {
        if random.below(12) == 0 {
            world.try_delete_building(id);
        }
    }
    let speed = world.belt_progress_per_tick();
    for round in 0..240 {
        for &id in &ids {
            if random.below(if round == 0 { 1 } else { 40 }) != 0 {
                continue;
            }
            let it = item(&mut random);
            if let Some(path) = world.belt_path_of_mut(id) {
                path.try_accept_item(it, speed);
            }
            let Some(e) = world.entities.get_mut(id) else {
                continue;
            };
            if let Some(signal) = e.constant_signal_mut() {
                *signal = Some(it);
            }
            if let Some(on) = e.lever_mut() {
                *on = !*on;
            }
            if let Some(storage) = world.entities.storage_mut(id)
                && storage.can_accept_item(&it)
            {
                storage.take_item(it);
            }
        }
        // (Storages handed items by hand may sleep.)
        world.machine_wake_all();
        world.tick();
    }
    world
}

#[test]
fn messy_factories_load_the_same_either_way() {
    let mut seen = std::collections::BTreeSet::new();
    for (n, sorts, seed) in [(300, 5, 1), (900, 30, 2), (900, 5000, 3), (9000, 100, 4)] {
        let world = messy(n, sorts, seed);
        seen.extend(world.entities.iter().map(|e| e.static_map.code.0));
        assert!(check(&world, &SaveExtras::default()), "seed {seed}");
    }
    assert!(seen.len() > 45, "only {} kinds of buildings", seen.len());
}

/// A constant producer has a signal and an ejector; both are saved.
#[test]
fn a_constant_producer_keeps_its_item() {
    let mut world = World::with_defaults(3);
    let id = world
        .place_building_like_player(
            MetaBuilding::ConstantProducer,
            TileVec::new(10, 10),
            Rotation::R0,
            Variant::Default,
        )
        .unwrap();
    let entity = world.entities.get_mut(id).unwrap();
    *entity.constant_signal_mut().unwrap() = Some(Item::Color(Color::Red));
    for _ in 0..40 {
        world.tick();
    }
    let ejector = |world: &World| {
        let building = world.entities.buildings().find(|b| b.uid == id).unwrap();
        let slot = &building.item_ejector.unwrap().slots[0];
        (slot.item, slot.progress)
    };
    assert_eq!(ejector(&world).0, Some(Item::Color(Color::Red)));
    let extras = SaveExtras::default();
    let (from_dump, _) = World::from_dump(&world.to_dump(&extras), 60.0).unwrap();
    let (from_snapshot, _) = World::from_snapshot(&world.snapshot(&extras), 60.0).unwrap();
    assert_eq!(ejector(&from_dump), ejector(&world));
    assert_eq!(ejector(&from_snapshot), ejector(&world));
}

/// A game with something wrong in it: both loaders take it or both refuse.
#[test]
fn both_loaders_refuse_the_same_games() {
    let sound = factory(2, 700);
    let ids: Vec<_> = sound.entities.iter().map(|e| e.uid).collect();
    let mut random = Random(0x1234_5678_9abc_def1);
    let (mut taken, mut refused) = (0, 0);
    for round in 0..600 {
        let mut world = sound.clone();
        let id = ids[random.below(ids.len())];
        let paths = world.belts.path_ids().to_vec();
        let path = world.belts.get_mut(paths[random.below(paths.len())]);
        let odd = [f64::NAN, f64::INFINITY, -0.5, 1e300, 0.12345][random.below(5)];
        match round % 12 {
            0 => path.spacing_to_first_item = odd,
            1 if !path.items.is_empty() => {
                let at = random.below(path.items.len());
                path.items[at].0 = odd;
            }
            2 => {
                path.entity_path.pop();
            }
            3 => path.entity_path.reverse(),
            4 => {
                let again = path.entity_path[0];
                path.entity_path.push(again);
            }
            5 => path.entity_path[0] = id,
            6 => {
                let n = path.entity_path.len();
                path.entity_path.swap(random.below(n), random.below(n));
            }
            7 => path.entity_path.clear(),
            8 => {
                let e = world.entities.get_mut(id).unwrap();
                e.static_map.origin.x += random.below(3) as i32 - 1;
                e.static_map.origin.y += random.below(3) as i32 - 1;
            }
            9 => {
                let e = world.entities.get_mut(id).unwrap();
                e.static_map.origin.x = [1 << 24, (1 << 24) + 1, i32::MIN][random.below(3)];
            }
            10 => {
                let slots = world.entities.ejector_mut(id);
                if let Some(slot) = slots.and_then(|e| e.slots.first_mut()) {
                    slot.progress = odd;
                }
            }
            _ => {
                if let Some(p) = world.entities.processor_mut(id) {
                    p.next_output_slot = [1 << 53, u64::MAX, 7][random.below(3)];
                }
                if let Some(u) = world.entities.underground_mut(id) {
                    for (_, time) in &mut u.pending_items {
                        *time = odd;
                    }
                }
            }
        }
        // (A number that isn't one compares unequal to itself, so these are
        // compared by what the loaders do.)
        let dump = world.to_dump(&SaveExtras::default());
        let snapshot = world.snapshot(&SaveExtras::default());
        let slow = World::from_dump(&dump, 60.0);
        let fast = World::from_snapshot(&snapshot, 60.0);
        assert_eq!(slow.is_ok(), fast.is_some(), "round {round}");
        match (slow, fast) {
            (Ok((a, _)), Some((b, _))) => {
                assert!(everything(&a) == everything(&b), "round {round}");
                taken += 1;
            }
            _ => refused += 1,
        }
    }
    assert!(
        taken > 50 && refused > 200,
        "{taken} taken, {refused} refused"
    );
}

/// Damaged blocks are refused or read as something, never a crash, and what
/// a block says isn't believed over the rules.
#[test]
fn damaged_blocks_never_crash() {
    let world = factory(2, 700);
    let sound = world.snapshot(&SaveExtras::default());
    let mut random = Random(99);
    for _ in 0..3000 {
        let mut s = sound.clone();
        let blocks = if random.below(2) == 0 {
            &mut s.entities
        } else {
            &mut s.belt_paths
        };
        let at = random.below(blocks.len());
        let block = &mut blocks[at];
        for _ in 0..=random.below(3) {
            let n = block.bytes.len();
            match random.below(4) {
                0 => block.bytes[random.below(n)] ^= 1 << random.below(8),
                1 => block.bytes[random.below(n)] = random.below(256) as u8,
                2 => block.bytes.truncate(random.below(n).max(1)),
                _ => block.count = random.below(1 << 20) as u32,
            }
        }
        let (dump, unread) = s.to_dump();
        let fast = World::from_snapshot(&s, 60.0);
        if unread != Unread::default() {
            assert!(fast.is_none());
        } else {
            let slow = World::from_dump(&dump, 60.0);
            assert_eq!(slow.is_ok(), fast.is_some());
        }
    }
}

/// The blocks that can still be read are.
#[test]
fn a_damaged_block_costs_only_itself() {
    let world = factory(20, 0);
    let sound = world.snapshot(&SaveExtras::default());
    assert!(sound.entities.len() > 1, "one block only");
    let mut s = sound.clone();
    s.entities[0].bytes.truncate(10);
    let lost = s.entities[0].count as usize;
    let (dump, unread) = s.to_dump();
    assert_eq!(unread.entities, lost);
    let Value::Object(o) = &dump else { panic!() };
    assert_eq!(
        o.get("entities").unwrap().as_array().unwrap().len(),
        world.entities.len() - lost
    );
}
