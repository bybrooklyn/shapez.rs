//! The headless benchmark: a large factory of belt loops through machines,
//! built and run without a window (`shapez --bench`), and the same build as
//! data so upstream can run it too (`tools/bench/upstream_bench.mjs`).
//!
//! Each unit is a loop of belts 16 tiles long and 3 high that runs through
//! one machine (a rotator, or a cutter whose second half goes to a trash)
//! and a tunnel. Items are offered at the start of each loop's path for
//! the first ticks, then the factory runs on its own: items go round for
//! ever, every tick moving belts, entering and leaving tunnels and
//! machines.

use std::fmt::Write as _;

use crate::geometry::{Rotation, TileVec};
use crate::{Item, Layer, MetaBuilding, Shape, Variant, World};

/// One step of the build, as the differential oracle's scenario ops.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// The building placer's click (`place_building_like_player`).
    Place {
        building: MetaBuilding,
        x: i32,
        y: i32,
        rotation: Rotation,
    },
    /// An item offered to the path of the belt on the tile.
    Insert { x: i32, y: i32, item: &'static str },
    /// Logic ticks.
    Tick(u64),
}

/// Tiles per unit, across and down (the loop and a gap).
const UNIT_W: i32 = 18;
const UNIT_H: i32 = 5;
/// The loop's width.
const LOOP_W: i32 = 16;
/// Ticks during which items are offered.
pub const FILL_TICKS: u64 = 600;
/// The shape offered: it changes at each rotator and cutter.
const ITEM: &str = "CuRuSuWu";

/// The units' top-left tiles: a square of `side` by `side` units, centered
/// on the origin.
fn units(side: i32) -> impl Iterator<Item = (usize, i32, i32)> {
    let x0 = -(side * UNIT_W) / 2;
    let y0 = -(side * UNIT_H) / 2;
    (0..side)
        .flat_map(move |j| (0..side).map(move |i| (i, j)))
        .enumerate()
        .map(move |(n, (i, j))| (n, x0 + i * UNIT_W, y0 + j * UNIT_H))
}

/// The ops that build a factory of `side` by `side` units and fill it.
/// Every third unit runs through a cutter, the rest through a rotator.
pub fn build(side: i32) -> Vec<Op> {
    use MetaBuilding::*;
    let mut ops = Vec::new();
    let place = |ops: &mut Vec<Op>, building, x, y, rotation| {
        ops.push(Op::Place {
            building,
            x,
            y,
            rotation,
        })
    };
    for (n, x0, y0) in units(side) {
        let (right, down, left, up) = (Rotation::R90, Rotation::R180, Rotation::R270, Rotation::R0);
        // The machine at the top left, facing right.
        if n % 3 == 2 {
            // A cutter facing right covers this tile and the one below; its
            // second output goes into a trash.
            place(&mut ops, Cutter, x0 + 1, y0, right);
            place(&mut ops, Trash, x0 + 2, y0 + 1, right);
        } else {
            place(&mut ops, Rotator, x0 + 1, y0, right);
        }
        // The top row, right.
        for x in x0 + 2..x0 + LOOP_W - 1 {
            place(&mut ops, Belt, x, y0, right);
        }
        // Down the right side.
        place(&mut ops, Belt, x0 + LOOP_W - 1, y0, down);
        place(&mut ops, Belt, x0 + LOOP_W - 1, y0 + 1, down);
        place(&mut ops, Belt, x0 + LOOP_W - 1, y0 + 2, left);
        // The bottom row, left, with a tunnel from x0 + 10 to x0 + 7.
        for x in (x0 + 11..x0 + LOOP_W - 1).rev() {
            place(&mut ops, Belt, x, y0 + 2, left);
        }
        place(&mut ops, UndergroundBelt, x0 + 10, y0 + 2, left);
        // Upstream's placer looks ahead in the placed direction for a sender
        // facing back at it, so the exit is placed facing right and turns
        // into a receiver facing left.
        place(&mut ops, UndergroundBelt, x0 + 7, y0 + 2, right);
        for x in (x0 + 1..x0 + 7).rev() {
            place(&mut ops, Belt, x, y0 + 2, left);
        }
        // Up the left side, into the machine.
        place(&mut ops, Belt, x0, y0 + 2, up);
        place(&mut ops, Belt, x0, y0 + 1, up);
        place(&mut ops, Belt, x0, y0, right);
    }
    for _ in 0..FILL_TICKS {
        for (_, x0, y0) in units(side) {
            ops.push(Op::Insert {
                x: x0 + 2,
                y: y0,
                item: ITEM,
            });
        }
        ops.push(Op::Tick(1));
    }
    ops
}

/// Applies `op` to `world` as the oracle does; returns the logic ticks
/// run.
pub fn apply(world: &mut World, op: &Op) -> u64 {
    match *op {
        Op::Place {
            building,
            x,
            y,
            rotation,
        } => {
            world.place_building_like_player(
                building,
                TileVec::new(x, y),
                rotation,
                Variant::Default,
            );
            0
        }
        Op::Insert { x, y, item } => {
            let item = Item::Shape(Shape::parse(item).expect("a shape key"));
            let speed = world.belt_progress_per_tick();
            if let Some(id) = world.map.layer_content_xy(x, y, Layer::Regular)
                && world.entities.get(id).is_some_and(|e| e.belt.is_some())
                && let Some(path) = world.belt_path_of_mut(id)
            {
                path.try_accept_item(item, speed);
            }
            0
        }
        Op::Tick(n) => (0..n).map(|_| world.tick()).sum(),
    }
}

/// The ops as JSON, in the oracle's scenario format.
pub fn to_json(ops: &[Op]) -> String {
    let mut s = String::from("[");
    for (i, op) in ops.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        match op {
            Op::Place {
                building,
                x,
                y,
                rotation,
            } => write!(
                s,
                r#"{{"op":"place","building":"{}","variant":"default","x":{x},"y":{y},"rotation":{}}}"#,
                building.id(),
                rotation.degrees()
            ),
            Op::Insert { x, y, item } => {
                write!(s, r#"{{"op":"insert","x":{x},"y":{y},"item":"shape:{item}"}}"#)
            }
            Op::Tick(n) => write!(s, r#"{{"op":"tick","n":{n}}}"#),
        }
        .unwrap();
    }
    s.push(']');
    s
}

/// A hash of everything the simulation decides: the savegame dump's
/// entities and map (FNV-1a over its JSON), to check that a faster
/// simulation still ends in the same state.
pub fn state_hash(world: &World) -> u64 {
    let dump = world.to_dump(&Default::default());
    let text = crate::save::json::stringify(&dump);
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What a benchmark run measured.
#[derive(Debug, Clone)]
pub struct Report {
    pub side: i32,
    pub entities: usize,
    pub belt_paths: usize,
    /// Items on belts at the end.
    pub items: usize,
    /// Building and filling the factory (the ops), in milliseconds.
    pub build_ms: f64,
    /// Logic ticks timed after the build.
    pub ticks: u64,
    /// Time per timed tick, in milliseconds.
    pub ms_per_tick: f64,
    /// The state hash at the end (`state_hash`).
    pub hash: u64,
}

impl Report {
    pub fn ticks_per_second(&self) -> f64 {
        1000.0 / self.ms_per_tick
    }
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "side {side} ({units} loops): {entities} buildings, {paths} belt paths, {items} items\n\
             build and fill: {build:.0} ms\n\
             {ticks} ticks: {ms:.3} ms a tick, {tps:.0} ticks a second ({speed:.1}x real time at 60 ticks a second)\n\
             state hash: {hash:016x}",
            side = self.side,
            units = self.side * self.side,
            entities = self.entities,
            paths = self.belt_paths,
            items = self.items,
            build = self.build_ms,
            ticks = self.ticks,
            ms = self.ms_per_tick,
            tps = self.ticks_per_second(),
            speed = self.ticks_per_second() / 60.0,
            hash = self.hash,
        )
    }
}

/// Builds and fills a factory of `side` by `side` units, then times
/// `ticks` more logic ticks.
pub fn run(side: i32, ticks: u64) -> Report {
    let mut world = World::new(1234, 60.0, crate::Improvements::default());
    let start = std::time::Instant::now();
    for op in &build(side) {
        apply(&mut world, op);
    }
    let build_ms = start.elapsed().as_secs_f64() * 1000.0;
    let start = std::time::Instant::now();
    for _ in 0..ticks {
        world.tick();
    }
    let ms_per_tick = start.elapsed().as_secs_f64() * 1000.0 / ticks.max(1) as f64;
    Report {
        side,
        entities: world.entities.iter().count(),
        belt_paths: world.belts.paths().count(),
        items: world.belts.paths().map(|p| p.items.len()).sum(),
        build_ms,
        ticks,
        ms_per_tick,
        hash: state_hash(&world),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Improvements;

    #[test]
    fn every_loop_is_built_and_its_items_keep_moving() {
        let mut world = World::new(1234, 60.0, Improvements::default());
        let ops = build(3);
        for op in &ops {
            apply(&mut world, op);
        }
        // 9 loops, each a machine, a tunnel pair and 13 + 3 + 4 + 6 + 3
        // belts.
        let belts = world.entities.iter().filter(|e| e.belt.is_some()).count();
        let tunnels = world
            .entities
            .iter()
            .filter(|e| e.underground_belt.is_some())
            .count();
        assert_eq!(tunnels, 18);
        let receivers = world
            .entities
            .iter()
            .filter_map(|e| e.underground_belt.as_ref())
            .filter(|u| u.mode == crate::entity::UndergroundMode::Receiver)
            .count();
        assert_eq!(receivers, 9, "each tunnel is a sender and a receiver");
        assert_eq!(belts, 9 * 29);
        // Each loop is one path, from the machine's output to its input.
        assert_eq!(
            world.belts.paths().count(),
            9 * 2,
            "a path each side of the tunnel"
        );
        let items = |w: &World| -> usize { w.belts.paths().map(|p| p.items.len()).sum() };
        let before = items(&world);
        assert!(before > 9 * 10, "the loops filled: {before} items");
        let hash = state_hash(&world);
        for _ in 0..60 {
            world.tick();
        }
        assert_ne!(state_hash(&world), hash, "the items move");
        // Items cross every tunnel: after a lap, no path is empty.
        for _ in 0..1200 {
            world.tick();
        }
        for p in world.belts.paths() {
            assert!(
                !p.items.is_empty(),
                "a path of {} belts is empty",
                p.entity_path.len()
            );
        }
    }

    #[test]
    fn a_run_is_deterministic() {
        let a = run(2, 120);
        let b = run(2, 120);
        assert_eq!(a.hash, b.hash);
        assert_eq!(
            a.entities,
            4 * 32 + 1,
            "4 loops of 32 buildings and a cutter's trash"
        );
        assert!(a.to_string().contains("ticks a second"));
    }
}
