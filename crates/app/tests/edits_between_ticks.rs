//! A screen faster than the ticks shows the world after an edit and before
//! the tick that follows it, when buildings still remember what they had in
//! front of them before.

use std::path::PathBuf;

use shapez_app::game::Game;
use shapez_render::assets::Assets;
use shapez_sim::building::{MetaBuilding, Variant};
use shapez_sim::{Color, Item, Layer, Rotation, TileVec, World};

const FRAME: f64 = 1000.0 / 60.0;

fn new_game(name: &str) -> (Game, PathBuf) {
    let dir = std::env::temp_dir().join(format!("shapez-edits-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let assets = Assets::load_default().expect("assets");
    let mut game =
        Game::open_latest(dir.clone(), assets, [1280.0, 720.0], 1.0, 1234).expect("open");
    game.world
        .hub_goals
        .gained_rewards
        .extend(shapez_sim::levels::Reward::ALL);
    (game, dir)
}

fn place(world: &mut World, meta: MetaBuilding, v: Variant, x: i32, y: i32, r: Rotation) -> bool {
    let placed = world.place_building_like_player(meta, TileVec::new(x, y), r, v);
    if placed.is_some() && meta == MetaBuilding::ConstantProducer {
        let id = world.map.layer_content_xy(x, y, Layer::Regular).unwrap();
        let signal = world.entities.get_mut(id).unwrap().constant_signal_mut();
        *signal.expect("a producer has one") = Some(Item::Color(Color::Red));
    }
    placed.is_some()
}

/// The line from a producer turns its first belt, which was a path alone.
#[test]
fn a_belt_laid_beside_the_one_a_building_ejects_into() {
    let (mut game, dir) = new_game("line");
    let (belt, default) = (MetaBuilding::Belt, Variant::Default);
    let producer = MetaBuilding::ConstantProducer;
    assert!(place(
        &mut game.world,
        producer,
        default,
        5,
        7,
        Rotation::R0
    ));
    assert!(place(&mut game.world, belt, default, 5, 6, Rotation::R0));
    for _ in 0..120 {
        game.frame(FRAME);
        game.draw();
    }
    assert!(place(&mut game.world, belt, default, 6, 6, Rotation::R90));
    game.draw();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn random_edits_are_drawn_before_the_next_tick() {
    use MetaBuilding::*;
    const KINDS: [(MetaBuilding, Variant); 12] = [
        (ConstantProducer, Variant::Default),
        (Miner, Variant::Chainable),
        (Balancer, Variant::Default),
        (Balancer, Variant::Merger),
        (Balancer, Variant::Splitter),
        (UndergroundBelt, Variant::Default),
        (UndergroundBelt, Variant::Tier2),
        (Rotator, Variant::Default),
        (Cutter, Variant::Default),
        (Storage, Variant::Default),
        (Filter, Variant::Default),
        (Trash, Variant::Default),
    ];
    const TURNS: [Rotation; 4] = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270];
    // Four games side by side; each takes all its steps in one world.
    std::thread::scope(|threads| {
        for seed in 1..=4u64 {
            threads.spawn(move || {
                let (mut game, dir) = new_game(&format!("random-{seed}"));
                let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let mut below = move |n: usize| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    (state >> 33) as usize % n
                };
                for step in 0..3000 {
                    // A small field beside the hub, so that edits meet.
                    let (x, y) = (3 + below(9) as i32, below(9) as i32 - 4);
                    let turn = TURNS[below(4)];
                    match below(10) {
                        0..=5 => {
                            place(&mut game.world, Belt, Variant::Default, x, y, turn);
                        }
                        6..=7 => {
                            let (meta, variant) = KINDS[below(KINDS.len())];
                            place(&mut game.world, meta, variant, x, y, turn);
                        }
                        // (Producers can't be deleted in the regular mode.)
                        _ => {
                            let at = game.world.map.layer_content_xy(x, y, Layer::Regular);
                            if let Some(id) = at {
                                game.world.destroy_building(id);
                            }
                        }
                    }
                    game.scene.settings.simplified_belts = step % 7 == 0;
                    game.draw();
                    for _ in 0..[0, 0, 1, 5, 20][below(5)] {
                        game.frame(FRAME);
                    }
                }
                let _ = std::fs::remove_dir_all(&dir);
            });
        }
    });
}
