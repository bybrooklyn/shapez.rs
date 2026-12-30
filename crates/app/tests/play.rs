//! Plays the game the way a person would: keys and mouse in, then checks
//! what happened in the world, the HUD and the savegame. Runs headless (no
//! window, no GPU): the draw list is built but not rendered.

use std::path::{Path, PathBuf};

use shapez_app::dialogs::Purpose;
use shapez_app::game::{Game, StateRequest};
use shapez_app::hud::Hud;
use shapez_app::input::{Key, MouseButton};
use shapez_render::assets::Assets;
use shapez_render::canvas::Canvas;
use shapez_render::draw::{DrawList, Rect};
use shapez_render::translations::t;
use shapez_sim::building::{MetaBuilding, Variant};
use shapez_sim::levels::upgrades;
use shapez_sim::{Direction, Layer, MapResource, Rotation, TileVec, UpgradeId, World};

const SEED: i64 = 1234;
const VIEW: [f32; 2] = [1280.0, 720.0];
const FRAME: f64 = 1000.0 / 60.0;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "shapez-play-{name}-{}-{}",
        std::process::id(),
        shapez_save::store::now_ms() as u64
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn new_game(dir: &Path) -> Game {
    let assets = Assets::load_default().expect("assets");
    Game::open_latest(dir.to_path_buf(), assets, VIEW, 1.0, SEED).expect("open")
}

fn frames(game: &mut Game, n: usize) {
    for _ in 0..n {
        game.frame(FRAME);
        game.draw();
    }
}

/// The screen position of a tile's center.
fn tile_pos(game: &Game, x: i32, y: i32) -> [f32; 2] {
    let (sx, sy) = game
        .camera
        .world_to_screen(x as f32 * 32.0 + 16.0, y as f32 * 32.0 + 16.0);
    let [w, h] = game.camera.viewport;
    assert!(
        sx > 0.0 && sy > 0.0 && sx < w && sy < h - 100.0,
        "tile {x},{y} is off screen or under the toolbar: {sx},{sy}"
    );
    [sx, sy]
}

fn center(r: Rect) -> [f32; 2] {
    [r.x + r.w / 2.0, r.y + r.h / 2.0]
}

fn click(game: &mut Game, pos: [f32; 2], button: MouseButton) {
    game.mouse_move(pos);
    game.mouse_down(pos, button);
    game.mouse_up(pos, button);
    frames(game, 1);
}

fn press(game: &mut Game, key: Key) {
    game.key_down(key);
    game.key_up(key);
    frames(game, 1);
}

fn building_at(world: &World, x: i32, y: i32) -> Option<(MetaBuilding, Rotation)> {
    let id = world.map.layer_content_xy(x, y, Layer::Regular)?;
    let e = world.entities.get(id)?;
    let data = shapez_sim::building::building_data(e.static_map.code);
    Some((data.meta, e.static_map.rotation))
}

fn with_canvas<R>(game: &mut Game, f: impl FnOnce(&Canvas, &World) -> R) -> R {
    let mut list = DrawList::default();
    let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
    f(&canvas, &game.world)
}

#[test]
fn placing_and_deleting_belts_with_keys_and_mouse() {
    let dir = temp_dir("place");
    let mut game = new_game(&dir);
    frames(&mut game, 2);

    // '1' picks the belt; dragging right lays belts facing right.
    press(&mut game, Key::ch('1'));
    assert_eq!(game.placer.current(), Some(MetaBuilding::Belt));
    let from = tile_pos(&game, 5, 6);
    let to = tile_pos(&game, 9, 6);
    game.mouse_move(from);
    game.mouse_down(from, MouseButton::Left);
    for i in 1..=8 {
        let t = i as f32 / 8.0;
        game.mouse_move([from[0] + (to[0] - from[0]) * t, from[1]]);
        frames(&mut game, 1);
    }
    game.mouse_up(to, MouseButton::Left);
    frames(&mut game, 1);
    for x in 5..=9 {
        assert_eq!(
            building_at(&game.world, x, 6),
            Some((MetaBuilding::Belt, Rotation::R90)),
            "belt at {x},6"
        );
    }

    // Clicking the miner's toolbar cell selects it and places nothing.
    let entities = game.world.entities.len();
    let cell = game
        .hud
        .toolbar_rect(VIEW, &game.world, MetaBuilding::Miner, false)
        .expect("miner cell");
    click(&mut game, center(cell), MouseButton::Left);
    assert_eq!(game.placer.current(), Some(MetaBuilding::Miner));
    assert_eq!(game.world.entities.len(), entities);

    // A locked cell lets the click through to the map: with the miner
    // selected that places one under the cursor, and (without shift) ends
    // placement, as upstream does for buildings that don't stay selected.
    let locked = game
        .hud
        .toolbar_rect(VIEW, &game.world, MetaBuilding::Painter, false)
        .expect("painter cell");
    let locked_tile = game
        .camera
        .screen_to_tile(center(locked)[0], center(locked)[1]);
    click(&mut game, center(locked), MouseButton::Left);
    assert_eq!(game.placer.current(), None);
    assert!(
        building_at(&game.world, locked_tile.0, locked_tile.1).is_some(),
        "the click went through to the map"
    );

    // Escape deselects; a right click then deletes the belt under it.
    press(&mut game, Key::ch('4'));
    assert_eq!(game.placer.current(), Some(MetaBuilding::Miner));
    press(&mut game, Key::Escape);
    assert_eq!(game.placer.current(), None);
    let p = tile_pos(&game, 7, 6);
    click(&mut game, p, MouseButton::Right);
    assert_eq!(building_at(&game.world, 7, 6), None);
    assert!(building_at(&game.world, 6, 6).is_some());

    // Filling the gap curves the new belt onto the line (auto-orientation
    // takes the left neighbour's ejector).
    press(&mut game, Key::ch('1'));
    press(&mut game, Key::ArrowDown);
    let p = tile_pos(&game, 7, 6);
    click(&mut game, p, MouseButton::Left);
    assert_eq!(
        building_at(&game.world, 7, 6),
        Some((MetaBuilding::Belt, Rotation::R90))
    );

    // R and the arrows rotate the next building, away from other belts.
    let p = tile_pos(&game, 7, -4);
    click(&mut game, p, MouseButton::Left);
    assert_eq!(
        building_at(&game.world, 7, -4),
        Some((MetaBuilding::Belt, Rotation::R180))
    );
    press(&mut game, Key::ch('R'));
    let p = tile_pos(&game, 9, -4);
    click(&mut game, p, MouseButton::Left);
    assert_eq!(
        building_at(&game.world, 9, -4),
        Some((MetaBuilding::Belt, Rotation::R270))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wasd_and_dragging_move_the_camera() {
    let dir = temp_dir("camera");
    let mut game = new_game(&dir);
    let start = game.camera.center;
    game.key_down(Key::ch('D'));
    frames(&mut game, 30);
    game.key_up(Key::ch('D'));
    assert!(game.camera.center[0] > start[0] + 10.0);

    // Dragging empty map with nothing selected pans it.
    let before = game.camera.center;
    game.mouse_move([600.0, 300.0]);
    game.mouse_down([600.0, 300.0], MouseButton::Left);
    game.mouse_move([500.0, 300.0]);
    game.mouse_up([500.0, 300.0], MouseButton::Left);
    let moved = game.camera.center[0] - before[0];
    assert!((moved - 100.0 / game.camera.zoom).abs() < 1e-3, "{moved}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A miner on the first goal's shape and a belt into the hub.
fn build_demo_factory(world: &mut World) {
    let goal = world.hub_goals.current_goal.definition;
    let mut best = None;
    for x in -24..24 {
        for y in -24..24 {
            if (-4..4).contains(&x) && (-4..4).contains(&y) {
                continue;
            }
            if let Some(MapResource::Shape(shape)) = world.map.lower_layer_content_xy(x, y)
                && shape == goal
            {
                let d = x.abs() + y.abs();
                if best.is_none_or(|(_, _, bd)| d < bd) {
                    best = Some((x, y, d));
                }
            }
        }
    }
    let (mx, my, _) = best.expect("a deposit near the hub");
    let facing = |x: i32, y: i32| {
        if x < -2 {
            Direction::Right
        } else if x > 1 {
            Direction::Left
        } else if y < -2 {
            Direction::Bottom
        } else {
            Direction::Top
        }
    };
    let first = facing(mx, my);
    world
        .place_building_like_player(
            MetaBuilding::Miner,
            TileVec::new(mx, my),
            first.to_angle(),
            Variant::Default,
        )
        .expect("miner");
    let step = first.to_vector();
    let (mut x, mut y) = (mx + step.x, my + step.y);
    while !((-2..=1).contains(&x) && (-2..=1).contains(&y)) {
        let dir = facing(x, y);
        world
            .place_building_like_player(
                MetaBuilding::Belt,
                TileVec::new(x, y),
                dir.to_angle(),
                Variant::Default,
            )
            .expect("belt");
        let v = dir.to_vector();
        x += v.x;
        y += v.y;
    }
}

#[test]
fn delivering_buying_an_upgrade_and_finishing_a_level() {
    let dir = temp_dir("goals");
    let mut game = new_game(&dir);
    build_demo_factory(&mut game.world);
    let goal = game.world.hub_goals.current_goal.definition;
    frames(&mut game, 60 * 20);
    let count = game
        .world
        .hub_goals
        .current_goal_delivered(&game.world.analytics);
    assert!(count > 0.0, "the hub received {goal:?}");

    // Enough shapes for the first belt upgrade; F opens the shop (its button
    // is hidden before level 3) and the buy button buys it.
    for r in &upgrades()[UpgradeId::Belt.index()][0].required {
        game.world
            .hub_goals
            .stored_shapes
            .add(r.shape, r.amount as i64);
    }
    press(&mut game, Key::ch('F'));
    assert!(game.hud.shop_open);
    let buy = with_canvas(&mut game, |c, w| Hud::shop_buy_rect(c, w, UpgradeId::Belt));
    click(&mut game, center(buy), MouseButton::Left);
    assert_eq!(game.world.hub_goals.upgrade_level(UpgradeId::Belt), 1);
    // While the shop is open the map takes no clicks or keys.
    let entities = game.world.entities.len();
    press(&mut game, Key::ch('1'));
    assert_eq!(game.placer.current(), None);
    press(&mut game, Key::Escape);
    assert!(!game.hud.shop_open);
    assert_eq!(game.world.entities.len(), entities);

    // Finishing the level shows the unlock screen; its button only works
    // after 1.5 seconds, and keys are ignored meanwhile.
    game.world.hub_goals.on_goal_completed(SEED);
    frames(&mut game, 1);
    assert!(game.hud.unlock.is_some());
    let rect = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.hud.unlock_button_rect(&canvas).expect("button")
    };
    click(&mut game, center(rect), MouseButton::Left);
    press(&mut game, Key::Escape);
    assert!(game.hud.unlock.is_some(), "button still locked");
    frames(&mut game, 100);
    click(&mut game, center(rect), MouseButton::Left);
    assert!(game.hud.unlock.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_save_button_round_trips_the_game() {
    let dir = temp_dir("save");
    let mut game = new_game(&dir);
    press(&mut game, Key::ch('1'));
    let p = tile_pos(&game, 4, 4);
    click(&mut game, p, MouseButton::Left);
    press(&mut game, Key::Escape);
    let goal = game.world.hub_goals.current_goal.definition.to_short_key();
    Hud::pin_shape(&game.world, &mut game.extras, "RuRuRuRu");
    game.key_down(Key::ch('W'));
    frames(&mut game, 20);
    game.key_up(Key::ch('W'));
    frames(&mut game, 60);
    for r in &upgrades()[UpgradeId::Miner.index()][0].required {
        game.world
            .hub_goals
            .stored_shapes
            .add(r.shape, r.amount as i64);
    }
    assert!(game.world.try_unlock_upgrade(UpgradeId::Miner));

    // The save button is the third game-menu button.
    let save = game.hud.menu_rect(VIEW, &game.world, 2);
    click(&mut game, center(save), MouseButton::Left);
    assert!(game.savegame.as_ref().unwrap().internal_id.is_some());
    let camera = game.camera.center;
    let entities = game.world.entities.len();
    drop(game);

    let loaded = new_game(&dir);
    assert_eq!(loaded.world.entities.len(), entities);
    assert_eq!(
        building_at(&loaded.world, 4, 4),
        Some((MetaBuilding::Belt, Rotation::R0))
    );
    assert_eq!(loaded.world.hub_goals.upgrade_level(UpgradeId::Miner), 1);
    assert!(
        loaded.world.improvements.get(UpgradeId::Miner) > 1.0,
        "the upgrade applies again after loading"
    );
    assert!(
        loaded
            .extras
            .pinned_shapes
            .contains(&"RuRuRuRu".to_string())
    );
    assert!(!loaded.extras.pinned_shapes.contains(&goal));
    assert!((loaded.camera.center[0] - camera[0]).abs() < 1e-3);
    assert!((loaded.camera.center[1] - camera[1]).abs() < 1e-3);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The first level played the way a person would: a miner on a circle
/// deposit and a dragged belt into the hub, both placed with keys and the
/// mouse, then the game left running until the hub has its 30 circles. The
/// level-complete screen comes up, the cutter (its reward) unlocks, and the
/// hub moves on to the next goal.
#[test]
fn playing_the_first_level_to_the_end() {
    let dir = temp_dir("level1");
    let mut game = new_game(&dir);
    frames(&mut game, 2);
    let goal = game.world.hub_goals.current_goal;
    assert_eq!(game.world.hub_goals.level, 1);
    assert_eq!(goal.definition.to_short_key(), "CuCuCuCu");
    assert_eq!(goal.required, 30.0);

    // The cutter is locked: its key selects nothing.
    press(&mut game, Key::ch('5'));
    assert_eq!(game.placer.current(), None);

    // The nearest circle deposit that is on screen.
    let on_screen = |game: &Game, x: i32, y: i32| {
        let (sx, sy) = game
            .camera
            .world_to_screen(x as f32 * 32.0 + 16.0, y as f32 * 32.0 + 16.0);
        let [w, h] = game.camera.viewport;
        sx > 40.0 && sy > 80.0 && sx < w - 40.0 && sy < h - 140.0
    };
    let mut best = None;
    for x in -30..30 {
        for y in -20..20 {
            if (-3..3).contains(&x) && (-3..3).contains(&y) || !on_screen(&game, x, y) {
                continue;
            }
            if let Some(MapResource::Shape(shape)) = game.world.map.lower_layer_content_xy(x, y)
                && shape == goal.definition
            {
                let d = x.abs() + y.abs();
                if best.is_none_or(|(_, _, bd)| d < bd) {
                    best = Some((x, y, d));
                }
            }
        }
    }
    let (mx, my, _) = best.expect("a circle deposit on screen");
    // The way toward the hub (tiles -2..=1 on both axes) from a tile.
    let facing = |x: i32, y: i32| {
        if x < -2 {
            Direction::Right
        } else if x > 1 {
            Direction::Left
        } else if y < -2 {
            Direction::Bottom
        } else {
            Direction::Top
        }
    };
    let arrow = |d: Direction| match d {
        Direction::Top => Key::ArrowUp,
        Direction::Right => Key::ArrowRight,
        Direction::Bottom => Key::ArrowDown,
        Direction::Left => Key::ArrowLeft,
    };

    // '4' picks the miner; an arrow aims it; a click places it.
    press(&mut game, Key::ch('4'));
    assert_eq!(game.placer.current(), Some(MetaBuilding::Miner));
    press(&mut game, arrow(facing(mx, my)));
    let p = tile_pos(&game, mx, my);
    click(&mut game, p, MouseButton::Left);
    assert_eq!(
        building_at(&game.world, mx, my).map(|b| b.0),
        Some(MetaBuilding::Miner)
    );

    // '1' picks the belt; dragging along the way to the hub lays it.
    let mut path = Vec::new();
    let v = facing(mx, my).to_vector();
    let (mut x, mut y) = (mx + v.x, my + v.y);
    while !((-2..=1).contains(&x) && (-2..=1).contains(&y)) {
        path.push((x, y));
        let v = facing(x, y).to_vector();
        x += v.x;
        y += v.y;
    }
    press(&mut game, Key::ch('1'));
    assert_eq!(game.placer.current(), Some(MetaBuilding::Belt));
    let first = tile_pos(&game, path[0].0, path[0].1);
    game.mouse_move(first);
    game.mouse_down(first, MouseButton::Left);
    frames(&mut game, 1);
    for &(x, y) in &path[1..] {
        game.mouse_move(tile_pos(&game, x, y));
        frames(&mut game, 1);
    }
    let last = *path.last().expect("a belt");
    let end = tile_pos(&game, last.0, last.1);
    game.mouse_up(end, MouseButton::Left);
    frames(&mut game, 1);
    // Each belt carries toward the hub; the corner is a curve (a belt's
    // rotation is where items come in, its rotation variant turns them).
    for &(x, y) in &path {
        let id = game
            .world
            .map
            .layer_content_xy(x, y, Layer::Regular)
            .expect("a belt");
        let e = game.world.entities.get(id).expect("entity");
        let data = shapez_sim::building::building_data(e.static_map.code);
        assert_eq!(data.meta, MetaBuilding::Belt);
        let out = match data.rotation_variant {
            0 => e.static_map.rotation,
            1 => e.static_map.rotation.plus(Rotation::R270),
            _ => e.static_map.rotation.plus(Rotation::R90),
        };
        assert_eq!(out, facing(x, y).to_angle(), "belt at {x},{y}");
    }
    press(&mut game, Key::Escape);

    // Left running, the hub counts circles until the level is done (well
    // within five minutes of game time).
    let mut seconds = 0;
    while game.world.hub_goals.level == 1 {
        assert!(seconds < 300, "level 1 not done after {seconds} s");
        for _ in 0..60 {
            game.frame(FRAME);
        }
        game.draw();
        seconds += 1;
    }
    frames(&mut game, 1);
    assert_eq!(game.world.hub_goals.level, 2);
    let unlock = game.hud.unlock.as_ref().expect("the level-complete screen");
    assert_eq!(unlock.level, 1);
    assert!(
        game.world
            .hub_goals
            .is_reward_unlocked(shapez_sim::levels::Reward::CutterAndTrash)
    );
    assert_eq!(
        game.world.hub_goals.current_goal.definition.to_short_key(),
        "----CuCu"
    );

    // Its button works after 1.5 seconds; then the cutter can be picked.
    frames(&mut game, 100);
    let rect = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.hud.unlock_button_rect(&canvas).expect("button")
    };
    click(&mut game, center(rect), MouseButton::Left);
    assert!(game.hud.unlock.is_none());
    press(&mut game, Key::ch('5'));
    assert_eq!(game.placer.current(), Some(MetaBuilding::Cutter));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn copying_rotating_and_pasting_a_blueprint() {
    let dir = temp_dir("blueprint");
    let mut game = new_game(&dir);
    frames(&mut game, 2);
    game.camera.zoom = 1.0;
    game.camera.center = [0.0, 0.0];
    // Three belts facing right and a cutter after them.
    for x in 4..7 {
        game.world.place_building_like_player(
            MetaBuilding::Belt,
            TileVec::new(x, -4),
            Rotation::R90,
            Variant::Default,
        );
    }
    game.world.place_building_like_player(
        MetaBuilding::Cutter,
        TileVec::new(7, -4),
        Rotation::R90,
        Variant::Default,
    );
    let before = game.world.entities.len();

    // Ctrl + drag selects them; C before level 12 only says it's locked.
    let select = |game: &mut Game| {
        game.key_down(Key::Ctrl);
        let (a, b) = (tile_pos(game, 3, -5), tile_pos(game, 8, -3));
        game.mouse_move(a);
        game.mouse_down(a, MouseButton::Left);
        game.mouse_move(b);
        game.mouse_up(b, MouseButton::Left);
        game.key_up(Key::Ctrl);
        frames(game, 1);
    };
    select(&mut game);
    assert_eq!(game.mass.selected.len(), 4);
    press(&mut game, Key::ch('C'));
    assert!(game.dialogs.is_open());
    assert!(game.blueprints.current().is_none());
    let ok = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs.button_rect(&canvas, 0).expect("the ok button")
    };
    click(&mut game, center(ok), MouseButton::Left);
    frames(&mut game, 30);
    assert!(!game.dialogs.is_open(), "ok closes the info dialog");
    assert_eq!(game.mass.selected.len(), 4);

    game.world
        .hub_goals
        .gained_rewards
        .push(shapez_sim::levels::Reward::Blueprints);
    press(&mut game, Key::ch('C'));
    assert!(game.mass.selected.is_empty());
    let cost = game
        .blueprints
        .current()
        .expect("a blueprint in hand")
        .cost();
    assert_eq!(cost, 18, "findNiceIntegerValue(4 * 4^1.1)");

    // Without blueprint shapes a click places nothing.
    let p = tile_pos(&game, 4, 3);
    click(&mut game, p, MouseButton::Left);
    assert_eq!(game.world.entities.len(), before);
    assert_eq!(game.blueprints.events.errors, 1);

    // With them it pastes (the blueprint's origin is the middle of the
    // copy) and pays.
    game.world
        .hub_goals
        .stored_shapes
        .add(shapez_sim::blueprint::BLUEPRINT_SHAPE_KEY, 50);
    click(&mut game, p, MouseButton::Left);
    assert_eq!(game.world.entities.len(), before + 4);
    assert_eq!(
        game.world
            .hub_goals
            .stored_shapes
            .get(shapez_sim::blueprint::BLUEPRINT_SHAPE_KEY),
        32
    );
    let pasted: Vec<_> = (2..8)
        .filter_map(|x| building_at(&game.world, x, 3))
        .collect();
    assert_eq!(pasted.len(), 4, "{pasted:?}");

    // R turns it clockwise; the next paste goes down a column.
    press(&mut game, Key::ch('R'));
    let p = tile_pos(&game, 12, 3);
    click(&mut game, p, MouseButton::Left);
    let column: Vec<_> = (-1..7)
        .filter_map(|y| building_at(&game.world, 12, y))
        .collect();
    assert_eq!(column.len(), 4, "{column:?}");
    assert!(column.iter().all(|(_, r)| *r == Rotation::R180));

    // A right click lets go of it; V takes the last one up again, and
    // Escape drops it before opening the menu.
    click(&mut game, p, MouseButton::Right);
    assert!(game.blueprints.current().is_none());
    press(&mut game, Key::ch('V'));
    assert!(game.blueprints.current().is_some());
    press(&mut game, Key::Escape);
    assert!(game.blueprints.current().is_none());
    assert!(!game.settings_menu.visible);

    // Picking a building drops the blueprint; V with a building in hand
    // swaps it for the blueprint.
    press(&mut game, Key::ch('V'));
    press(&mut game, Key::ch('1'));
    assert!(game.blueprints.current().is_none());
    assert_eq!(game.placer.current(), Some(MetaBuilding::Belt));
    press(&mut game, Key::ch('V'));
    assert!(game.blueprints.current().is_some());
    assert_eq!(game.placer.current(), None);
    frames(&mut game, 2);
    assert!(game.blueprints.current().is_some());

    // A cut is free to paste once.
    press(&mut game, Key::Escape);
    select(&mut game);
    press(&mut game, Key::ch('X'));
    assert_eq!(game.world.entities.len(), before + 4);
    let held = game.blueprints.current().expect("the cut");
    assert!(held.is_effectively_free());
    let p = tile_pos(&game, 4, -9);
    click(&mut game, p, MouseButton::Left);
    assert_eq!(game.world.entities.len(), before + 8);
    assert_eq!(
        game.world
            .hub_goals
            .stored_shapes
            .get(shapez_sim::blueprint::BLUEPRINT_SHAPE_KEY),
        14,
        "a cut pastes free once"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wires_layer_levers_and_constant_signals() {
    use shapez_sim::color::Color;
    use shapez_sim::item::Item;
    use shapez_sim::levels::Reward;

    let dir = temp_dir("wires");
    let mut game = new_game(&dir);
    frames(&mut game, 2);
    game.camera.zoom = 1.0;
    game.camera.center = [0.0, 0.0];

    // E does nothing until the wires are unlocked.
    press(&mut game, Key::ch('E'));
    assert_eq!(game.world.current_layer, Layer::Regular);
    game.world.hub_goals.gained_rewards.extend(Reward::ALL);
    press(&mut game, Key::ch('E'));
    assert_eq!(game.world.current_layer, Layer::Wires);

    // The wires toolbar: 1 is the wire, 3 the constant signal.
    press(&mut game, Key::ch('1'));
    assert_eq!(game.placer.current(), Some(MetaBuilding::Wire));
    press(&mut game, Key::ch('3'));
    assert_eq!(game.placer.current(), Some(MetaBuilding::ConstantSignal));

    // Placing one asks for its value; an empty or wrong value is refused.
    let p = tile_pos(&game, 2, 2);
    click(&mut game, p, MouseButton::Left);
    let signal = game
        .world
        .map
        .layer_content_xy(2, 2, Layer::Wires)
        .expect("the constant signal");
    assert!(game.dialogs.is_open());
    press(&mut game, Key::Enter);
    assert!(game.dialogs.is_open(), "an empty value is invalid");
    assert!(game.dialogs.error);
    game.text_input("purple-ish");
    press(&mut game, Key::Enter);
    assert!(game.dialogs.is_open());
    // Backspace and typing over the selection.
    press(&mut game, Key::Code(8));
    assert_eq!(game.dialogs.focused_input().unwrap().value, "purple-is");
    game.key_down(Key::Ctrl);
    press(&mut game, Key::ch('A'));
    game.key_up(Key::Ctrl);
    game.text_input(" Red ");
    press(&mut game, Key::Enter);
    assert!(!game.dialogs.is_open());
    let value = |game: &Game, id| game.world.entities.get(id).unwrap().constant_signal();
    assert_eq!(value(&game, signal), Some(Some(Item::Color(Color::Red))));

    // Escape on a newly placed one deletes it again (placing let go of
    // the building).
    assert_eq!(game.placer.current(), None);
    press(&mut game, Key::ch('3'));
    let q = tile_pos(&game, 4, 2);
    click(&mut game, q, MouseButton::Left);
    assert!(game.dialogs.is_open());
    press(&mut game, Key::Escape);
    assert!(!game.dialogs.is_open());
    assert!(
        game.world
            .map
            .layer_content_xy(4, 2, Layer::Wires)
            .is_none()
    );

    // With nothing in hand a click edits it: the text box starts with the
    // value, selected; the link opens the shape viewer; picking an item
    // sets it at once.
    assert_eq!(game.placer.current(), None);
    click(&mut game, p, MouseButton::Left);
    let input = game.dialogs.focused_input().expect("the focused text box");
    assert_eq!((input.value.as_str(), input.selection()), ("red", (0, 3)));
    let link = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs
            .link_rect(&canvas)
            .expect("the shape viewer link")
    };
    click(&mut game, center(link), MouseButton::Left);
    assert_eq!(game.dialogs.open_url, Some("https://viewer.shapez.io"));
    assert!(game.dialogs.is_open());
    let item = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs
            .item_rect(&canvas, 1)
            .expect("the true boolean")
    };
    click(&mut game, center(item), MouseButton::Left);
    assert!(!game.dialogs.is_open());
    assert_eq!(value(&game, signal), Some(Some(Item::Boolean(true))));

    // Z copies the value under the mouse.
    game.mouse_move(p);
    press(&mut game, Key::ch('Z'));
    assert_eq!(game.copied.as_deref(), Some("1"));

    // A lever flips on a left click, from either layer. On the wires layer
    // a right click on it does nothing (upstream's lever handler takes it
    // without deleting); on the regular layer the placer deletes it.
    let lever = game
        .world
        .place_building_like_player(
            MetaBuilding::Lever,
            TileVec::new(6, 6),
            Rotation::R0,
            Variant::Default,
        )
        .expect("a lever");
    let l = tile_pos(&game, 6, 6);
    click(&mut game, l, MouseButton::Left);
    assert_eq!(game.world.entities.get(lever).unwrap().lever(), Some(true));
    click(&mut game, l, MouseButton::Right);
    assert_eq!(game.world.entities.get(lever).unwrap().lever(), Some(true));
    press(&mut game, Key::ch('E'));
    assert_eq!(game.world.current_layer, Layer::Regular);
    click(&mut game, l, MouseButton::Left);
    assert_eq!(game.world.entities.get(lever).unwrap().lever(), Some(false));
    click(&mut game, l, MouseButton::Right);
    assert!(game.world.entities.get(lever).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_game_asks_for_upstreams_sounds() {
    use shapez_app::audio::{self, Sound};
    let dir = temp_dir("sounds");
    let mut game = new_game(&dir);
    frames(&mut game, 2);
    // The interactive tutorial's first hint chimes.
    let start = audio::take();
    assert_eq!(
        game.hud.tutorial_step().is_some(),
        start.contains(&Sound::TutorialStep)
    );

    // Picking the belt clicks; a locked building (the cutter) errors.
    press(&mut game, Key::ch('1'));
    assert_eq!(audio::take(), vec![Sound::UiClick]);
    press(&mut game, Key::ch('5'));
    assert_eq!(audio::take(), vec![Sound::UiError]);
    assert_eq!(game.placer.current(), Some(MetaBuilding::Belt));

    // Placing a belt has the belt's sound, a drag over three more tiles
    // only one more.
    let a = tile_pos(&game, 5, 6);
    let b = tile_pos(&game, 8, 6);
    game.mouse_move(a);
    game.mouse_down(a, MouseButton::Left);
    assert_eq!(audio::take(), vec![Sound::PlaceBelt]);
    game.mouse_move(b);
    frames(&mut game, 1);
    game.mouse_up(b, MouseButton::Left);
    frames(&mut game, 1);
    assert_eq!(audio::take(), vec![Sound::PlaceBelt]);

    // Deselect (a click), then a right click deletes one.
    press(&mut game, Key::ch('1'));
    assert_eq!(game.placer.current(), None);
    assert_eq!(audio::take(), vec![Sound::UiClick]);
    click(&mut game, a, MouseButton::Right);
    assert_eq!(audio::take(), vec![Sound::DestroyBuilding]);
    assert_eq!(building_at(&game.world, 5, 6), None);

    // C with nothing selected errors (`startCopy`).
    // (After a moment: the proxy skips a sound while more than five
    // started in the last 0.1 s, as it would just now.)
    frames(&mut game, 6);
    press(&mut game, Key::ch('C'));
    assert_eq!(audio::take(), vec![Sound::UiError]);
}

#[test]
fn markers_are_made_renamed_deleted_and_used_on_the_overview() {
    use shapez_app::audio::{self, Sound};
    let dir = temp_dir("markers");
    let mut game = new_game(&dir);
    frames(&mut game, 2);
    game.camera.zoom = 1.0;
    game.camera.center = [320.0, -96.0];
    assert_eq!(game.extras.waypoints.len(), 1, "the hub's");

    // M names a marker at the camera's center; an empty name is refused.
    press(&mut game, Key::ch('M'));
    assert!(game.dialogs.is_open());
    press(&mut game, Key::Enter);
    assert!(game.dialogs.is_open(), "an empty name is invalid");
    // The description links the shape viewer.
    let link = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs
            .link_rect(&canvas)
            .expect("the shape viewer link")
    };
    click(&mut game, center(link), MouseButton::Left);
    assert_eq!(
        game.dialogs.open_url.take(),
        Some("https://viewer.shapez.io")
    );
    assert!(game.dialogs.is_open());
    // The link took the focus; a click on the box gives it back.
    let input = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs.input_rect(&canvas).expect("the name box")
    };
    click(&mut game, center(input), MouseButton::Left);
    game.dialogs.focused_input().expect("focused again");
    game.text_input("base");
    press(&mut game, Key::Enter);
    assert!(!game.dialogs.is_open());
    let base = &game.extras.waypoints[1];
    assert_eq!(base.label.as_deref(), Some("base"));
    assert_eq!((base.center.x, base.center.y), (320.0, -96.0));
    assert_eq!(base.layer, Layer::Regular);

    // The list stays sorted, with the hub first.
    game.camera.center = [-640.0, 320.0];
    press(&mut game, Key::ch('M'));
    game.text_input("Alpha");
    press(&mut game, Key::Enter);
    let labels: Vec<_> = game
        .extras
        .waypoints
        .iter()
        .map(|w| w.label.clone())
        .collect();
    assert_eq!(
        labels,
        vec![None, Some("Alpha".into()), Some("base".into())]
    );

    // The list's edit button renames one.
    let (_, edit) = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        Hud::waypoint_row_rects(&canvas, &game.extras, 2).expect("base's row")
    };
    click(&mut game, center(edit), MouseButton::Left);
    assert!(game.dialogs.is_open());
    // The old name is there, selected (`focus()` then `select()`).
    let input = game.dialogs.focused_input().expect("the name box");
    assert_eq!(input.value, "base");
    assert_eq!(input.selected_text(), "base");
    game.text_input("base two");
    press(&mut game, Key::Enter);
    assert_eq!(game.extras.waypoints[2].label.as_deref(), Some("base two"));

    // On the overview a right click on empty map makes a marker there.
    game.camera.zoom = 0.5;
    game.camera.center = [0.0, 0.0];
    frames(&mut game, 1);
    let spot = [200.0, 500.0];
    let (wx, wy) = game.camera.screen_to_world(spot[0], spot[1]);
    click(&mut game, spot, MouseButton::Right);
    assert!(game.dialogs.is_open());
    game.text_input("far");
    press(&mut game, Key::Enter);
    let far = game
        .extras
        .waypoints
        .iter()
        .position(|w| w.label.as_deref() == Some("far"))
        .expect("far");
    let w = &game.extras.waypoints[far];
    assert_eq!((w.center.x as f32, w.center.y as f32), (wx, wy));

    // A left click on it moves the camera there.
    let (sx, sy) = game.camera.world_to_screen(wx, wy);
    audio::take();
    click(&mut game, [sx, sy - 4.0], MouseButton::Left);
    assert_eq!(audio::take(), vec![Sound::UiClick]);
    assert_eq!(game.controls.desired_center, Some([wx, wy]));

    // The hub's can't be edited: a right click on it errors.
    frames(&mut game, 120);
    game.camera.zoom = 0.5;
    game.camera.center = [0.0, 0.0];
    frames(&mut game, 1);
    let hub = &game.extras.waypoints[0];
    let (hx, hy) = game
        .camera
        .world_to_screen(hub.center.x as f32, hub.center.y as f32);
    frames(&mut game, 6);
    audio::take();
    click(&mut game, [hx, hy - 4.0], MouseButton::Right);
    assert_eq!(audio::take(), vec![Sound::UiError]);
    assert!(!game.dialogs.is_open());

    // A right click on another edits it; delete removes it.
    let (bx, by) = game.camera.world_to_screen(320.0, -96.0);
    click(&mut game, [bx, by - 4.0], MouseButton::Right);
    assert!(game.dialogs.is_open());
    let delete = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs.button_rect(&canvas, 0).expect("delete")
    };
    click(&mut game, center(delete), MouseButton::Left);
    assert!(!game.dialogs.is_open());
    assert!(
        !game
            .extras
            .waypoints
            .iter()
            .any(|w| w.label.as_deref() == Some("base two"))
    );

    // The marker survives a save and load.
    game.save().expect("save");
    let loaded = new_game(&dir);
    assert!(
        loaded
            .extras
            .waypoints
            .iter()
            .any(|w| w.label.as_deref() == Some("far"))
    );
}

#[test]
fn hud_toggle_fps_info_base_screenshot_and_rebound_keys() {
    use shapez_app::debug_info::Mode;
    use shapez_app::input::keymap;
    let dir = temp_dir("keys");
    let mut game = new_game(&dir);
    frames(&mut game, 2);

    // F2 hides the HUD: its buttons take no clicks (the click falls
    // through to the map), keys still work. F2 again brings it back.
    press(&mut game, Key::F2);
    assert!(game.hud.ui_hidden);
    let save = game.hud.menu_rect(VIEW, &game.world, 2);
    click(&mut game, center(save), MouseButton::Left);
    assert!(game.savegame.as_ref().unwrap().internal_id.is_none());
    press(&mut game, Key::ch('1'));
    assert_eq!(game.placer.current(), Some(MetaBuilding::Belt));
    press(&mut game, Key::ch('1'));
    press(&mut game, Key::F2);
    assert!(!game.hud.ui_hidden);

    // F4 cycles the debug info: regular, detailed, off.
    press(&mut game, Key::Code(115));
    assert_eq!(game.debug_info.mode, Mode::Regular);
    press(&mut game, Key::Code(115));
    assert_eq!(game.debug_info.mode, Mode::Detailed);
    press(&mut game, Key::Code(115));
    assert_eq!(game.debug_info.mode, Mode::Disabled);

    // F3 warns first; cancel exports nothing, ok the hub's two chunks.
    press(&mut game, Key::Code(114));
    assert!(game.dialogs.is_open());
    press(&mut game, Key::Escape);
    let button = |game: &mut Game, i: usize| {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs.button_rect(&canvas, i).expect("button")
    };
    if game.dialogs.is_open() {
        let cancel = button(&mut game, 0);
        click(&mut game, center(cancel), MouseButton::Left);
    }
    assert!(game.export.is_none());
    press(&mut game, Key::Code(114));
    let ok = button(&mut game, 1);
    click(&mut game, center(ok), MouseButton::Left);
    let export = game.export.take().expect("the export");
    assert_eq!((export.width, export.height), (256, 256));
    assert!(!export.list.is_empty());

    // Rebound keys: rotate-to-up on I, mass select on J.
    keymap::set_overrides(&[
        ("rotateToUp".to_string(), 73.0),
        ("massSelectStart".to_string(), 74.0),
    ]);
    press(&mut game, Key::ch('1'));
    press(&mut game, Key::ArrowRight);
    assert_eq!(game.placer.base_rotation(), Rotation::R90);
    press(&mut game, Key::ArrowUp);
    assert_eq!(
        game.placer.base_rotation(),
        Rotation::R90,
        "no longer bound"
    );
    press(&mut game, Key::ch('I'));
    assert_eq!(game.placer.base_rotation(), Rotation::R0);
    press(&mut game, Key::ch('1'));
    let p = tile_pos(&game, 6, 6);
    game.key_down(Key::ch('J'));
    game.mouse_move(p);
    game.mouse_down(p, MouseButton::Left);
    assert!(game.mass.is_dragging());
    game.mouse_up(p, MouseButton::Left);
    game.key_up(Key::ch('J'));
    keymap::set_overrides(&[]);
}

#[test]
fn the_info_buttons_open_the_shape_viewer() {
    let dir = temp_dir("viewer");
    let mut game = new_game(&dir);
    frames(&mut game, 2);
    let goal = game.world.hub_goals.current_goal.definition;

    // The goal's pinned row: its info button shows the goal's layers.
    let info = Hud::pinned_info_rect_at(VIEW, 0);
    click(&mut game, center(info), MouseButton::Left);
    assert_eq!(game.hud.shape_viewer.map(|v| v.shape), Some(goal));
    // It blocks the map and every key but Escape.
    press(&mut game, Key::ch('1'));
    assert_eq!(game.placer.current(), None);
    // Copy key copies the short key and closes it.
    let viewer = game.hud.shape_viewer.unwrap();
    let (_, copy) = with_canvas(&mut game, |canvas, _| viewer.buttons(canvas));
    click(&mut game, center(copy), MouseButton::Left);
    assert!(game.hud.shape_viewer.is_none());
    assert_eq!(game.copied.as_deref(), Some(goal.to_short_key().as_str()));

    // The shop's requirements have one each; Escape closes the viewer and
    // leaves the shop open, the close button works too.
    press(&mut game, Key::ch('F'));
    assert!(game.hud.shop_open);
    let info = with_canvas(&mut game, |canvas, world| {
        Hud::shop_info_rect(canvas, world, UpgradeId::Belt, 0)
    })
    .expect("a requirement");
    click(&mut game, center(info), MouseButton::Left);
    let wanted =
        shapez_sim::shape::Shape::parse(upgrades()[UpgradeId::Belt.index()][0].required[0].shape)
            .unwrap();
    assert_eq!(game.hud.shape_viewer.map(|v| v.shape), Some(wanted));
    press(&mut game, Key::Escape);
    assert!(game.hud.shape_viewer.is_none());
    assert!(game.hud.shop_open);
    click(&mut game, center(info), MouseButton::Left);
    let viewer = game.hud.shape_viewer.unwrap();
    let (close, _) = with_canvas(&mut game, |canvas, _| viewer.buttons(canvas));
    click(&mut game, center(close), MouseButton::Left);
    assert!(game.hud.shape_viewer.is_none());
    press(&mut game, Key::Escape);
    assert!(!game.hud.shop_open);

    // With the HUD hidden (F2) the pinned shapes take no clicks, but the
    // shop (a dialog) still shows and works.
    press(&mut game, Key::F2);
    let info = Hud::pinned_info_rect_at(VIEW, 0);
    click(&mut game, center(info), MouseButton::Left);
    assert!(game.hud.shape_viewer.is_none());
    press(&mut game, Key::ch('F'));
    let info = with_canvas(&mut game, |canvas, world| {
        Hud::shop_info_rect(canvas, world, UpgradeId::Belt, 0)
    })
    .unwrap();
    click(&mut game, center(info), MouseButton::Left);
    assert!(game.hud.shape_viewer.is_some());
}

/// `requestClose` of the level-complete screen: with hints on, closing it
/// at level 3 shows the upgrades introduction (whose button opens the shop)
/// and at level 5 the keybindings introduction (whose first button goes to
/// the keybindings page, the second just closes it). With hints off,
/// neither shows.
#[test]
fn levels_three_and_five_introduce_upgrades_and_keybindings() {
    let dir = temp_dir("intros");
    let mut game = new_game(&dir);
    let close_level = |game: &mut Game| {
        game.world.hub_goals.on_goal_completed(SEED);
        frames(game, 100);
        let rect = {
            let mut list = DrawList::default();
            let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
            game.hud.unlock_button_rect(&canvas).expect("button")
        };
        click(game, center(rect), MouseButton::Left);
        assert!(game.hud.unlock.is_none());
    };
    let dialog_button = |game: &mut Game, index: usize| {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs.button_rect(&canvas, index).expect("a button")
    };

    // Level 1 -> 2: nothing follows.
    close_level(&mut game);
    assert_eq!(game.world.hub_goals.level, 2);
    assert!(!game.dialogs.is_open());

    // 2 -> 3: the upgrades introduction; its one button is locked for a
    // second, then opens the shop.
    close_level(&mut game);
    assert_eq!(game.world.hub_goals.level, 3);
    let top = game.dialogs.stack.last().expect("a dialog");
    assert_eq!(top.purpose, Purpose::UpgradesIntroduction);
    assert_eq!(top.title, t("dialogs.upgradesIntroduction.title"));
    assert_eq!(top.buttons.len(), 1);
    let show = dialog_button(&mut game, 0);
    click(&mut game, center(show), MouseButton::Left);
    assert!(game.dialogs.is_open(), "the timeout button is locked");
    frames(&mut game, 70);
    click(&mut game, center(show), MouseButton::Left);
    assert!(!game.dialogs.is_open());
    assert!(game.hud.shop_open, "show upgrades opens the shop");
    press(&mut game, Key::Escape);
    assert!(!game.hud.shop_open);

    // 3 -> 4: nothing.
    close_level(&mut game);
    assert!(!game.dialogs.is_open());

    // 4 -> 5: the keybindings introduction; ok closes it, the other button
    // asks the shell for the keybindings page.
    close_level(&mut game);
    assert_eq!(game.world.hub_goals.level, 5);
    let top = game.dialogs.stack.last().expect("a dialog");
    assert_eq!(top.purpose, Purpose::KeybindingsIntroduction);
    let ids: Vec<&str> = top.buttons.iter().map(|b| b.id).collect();
    assert_eq!(ids, ["showKeybindings", "ok"]);
    let keys = dialog_button(&mut game, 0);
    click(&mut game, center(keys), MouseButton::Left);
    assert!(!game.dialogs.is_open());
    assert_eq!(game.request, Some(StateRequest::Keybindings));

    // With hints off nothing follows level 5 either.
    let dir2 = temp_dir("intros-off");
    let mut quiet = new_game(&dir2);
    quiet.hud.offer_hints = false;
    for _ in 0..4 {
        close_level(&mut quiet);
        assert!(!quiet.dialogs.is_open());
    }
    assert_eq!(quiet.world.hub_goals.level, 5);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

/// `HUDInteractiveTutorial.draw`: with the miner in hand on level 1 the
/// map rings a free circle patch; once a miner stands there, the belt in
/// hand draws the way to the hub and "hold and drag". With hints off,
/// neither shows.
#[test]
fn tutorial_hints_draw_on_the_map_while_their_building_is_in_hand() {
    use shapez_app::tutorial_overlay::extractor_tile;
    use shapez_render::canvas::{log_text, take_text_log};

    let dir = temp_dir("tutorial-overlay");
    let mut game = new_game(&dir);
    assert_eq!(
        shapez_sim::tutorial::current_hint(&game.world),
        Some("1_1_extractor")
    );
    let patch = extractor_tile(&game.world).expect("a free circle patch by the hub");
    // What taking the miner adds to the frame, with hints on and off.
    let added = |game: &mut Game, hints: bool| {
        game.hud.offer_hints = hints;
        game.placer.set_current(None, &game.world);
        let bare = game.draw().len();
        game.placer
            .set_current(Some(MetaBuilding::Miner), &game.world);
        game.draw().len() - bare
    };
    let ring = added(&mut game, true) - added(&mut game, false);
    assert!(ring >= 2, "the ring: a fill and a stroke ({ring})");
    game.hud.offer_hints = true;

    game.world
        .place_building_like_player(MetaBuilding::Miner, patch, Rotation::R0, Variant::Default)
        .expect("miner");
    assert_eq!(
        shapez_sim::tutorial::current_hint(&game.world),
        Some("1_2_conveyor")
    );
    game.placer
        .set_current(Some(MetaBuilding::Belt), &game.world);
    let drag = t("ingame.interactiveTutorial.hints.1_2_hold_and_drag");
    log_text();
    game.draw();
    assert!(take_text_log().contains(&drag));
    game.hud.offer_hints = false;
    game.draw();
    assert!(!take_text_log().contains(&drag));
}

/// `HUDMinerHighlight`: hovering a chainable miner on a resource shows how
/// many miners its chain has and what they make together.
#[test]
fn hovering_a_miner_chain_shows_its_output() {
    use shapez_render::canvas::{log_text, take_text_log};

    let dir = temp_dir("miner-highlight");
    let mut game = new_game(&dir);
    let on_resource = |w: &World, x: i32, y: i32| {
        w.map
            .chunk_at_tile(x, y)
            .and_then(|c| c.lower_layer_at(x, y))
            .is_some()
            && w.map.layer_content_xy(x, y, Layer::Regular).is_none()
    };
    // Three resource tiles in a row near the hub, on screen.
    let visible = |x: i32, y: i32| {
        let (sx, sy) = game
            .camera
            .world_to_screen(x as f32 * 32.0 + 16.0, y as f32 * 32.0 + 16.0);
        sx > 0.0 && sy > 0.0 && sx < VIEW[0] && sy < VIEW[1] - 100.0
    };
    let (x, y) = (-12..12)
        .flat_map(|y| (-14..10).map(move |x| (x, y)))
        .find(|&(x, y)| (0..3).all(|i| on_resource(&game.world, x + i, y) && visible(x + i, y)))
        .expect("a resource row by the hub");
    for i in 0..3 {
        // Facing right: each miner feeds the next.
        game.world
            .place_building_like_player(
                MetaBuilding::Miner,
                TileVec::new(x + i, y),
                Rotation::R90,
                Variant::Chainable,
            )
            .expect("chainable miner");
    }
    let pos = tile_pos(&game, x + 1, y);
    game.mouse_move(pos);
    log_text();
    game.draw();
    let drawn = take_text_log();
    let three = t("ingame.connectedMiners.n_miners").replace("<amount>", "3");
    assert!(drawn.contains(&three), "{drawn:?}");

    // A lone miner on the plain ground shows nothing.
    game.mouse_move(tile_pos(&game, 0, 0));
    game.draw();
    assert!(!take_text_log().contains(&three));
}

/// `BeltUnderlaysSystem`: a balancer shows the belt running under each
/// tile towards whichever sides are connected.
#[test]
fn balancers_show_the_belt_under_them_towards_connected_sides() {
    use shapez_render::scene::belt_underlay_clip;

    let dir = temp_dir("underlays");
    let mut game = new_game(&dir);
    let w = &mut game.world;
    let place = |w: &mut World, b: MetaBuilding, x: i32, y: i32| {
        w.place_building_like_player(b, TileVec::new(x, y), Rotation::R0, Variant::Default)
            .expect("placed")
    };
    place(w, MetaBuilding::Balancer, 5, 5);
    let (left, right) = (TileVec::new(5, 5), TileVec::new(6, 5));
    assert_eq!(belt_underlay_clip(w, left, Direction::Top), None);
    place(w, MetaBuilding::Belt, 5, 6);
    assert_eq!(
        belt_underlay_clip(w, left, Direction::Top),
        Some((0.5, 0.5))
    );
    place(w, MetaBuilding::Belt, 5, 4);
    assert_eq!(
        belt_underlay_clip(w, left, Direction::Top),
        Some((0.0, 1.0))
    );
    assert_eq!(belt_underlay_clip(w, right, Direction::Top), None);
    place(w, MetaBuilding::Belt, 6, 4);
    assert_eq!(
        belt_underlay_clip(w, right, Direction::Top),
        Some((0.0, 0.5))
    );
}

/// `itemConsumptionAnimations`: an item a building takes keeps sliding
/// into it for half a tile, from a belt and straight from a miner.
#[test]
fn items_slide_into_the_building_that_takes_them() {
    let dir = temp_dir("acceptor-anim");
    let mut game = new_game(&dir);
    let w = &mut game.world;
    let free = |w: &World, x: i32, y: i32| {
        w.map
            .chunk_at_tile(x, y)
            .and_then(|c| c.lower_layer_at(x, y))
            .is_some()
            && w.map.layer_content_xy(x, y, Layer::Regular).is_none()
    };
    // A miner on a patch, a trash right of it, and a second miner feeding
    // a belt into another trash.
    let empty = |w: &World, x: i32, y: i32| w.map.layer_content_xy(x, y, Layer::Regular).is_none();
    let (x, y) = (-20..20)
        .flat_map(|y| (-20..20).map(move |x| (x, y)))
        .find(|&(x, y)| {
            free(w, x, y)
                && free(w, x, y + 2)
                && empty(w, x + 1, y)
                && empty(w, x + 1, y + 2)
                && empty(w, x + 2, y + 2)
        })
        .expect("resources");
    let put = |w: &mut World, b: MetaBuilding, tx: i32, ty: i32, r: Rotation| {
        w.place_building_like_player(b, TileVec::new(tx, ty), r, Variant::Default)
            .expect("placed")
    };
    put(w, MetaBuilding::Miner, x, y, Rotation::R90);
    let direct = put(w, MetaBuilding::Trash, x + 1, y, Rotation::R0);
    put(w, MetaBuilding::Miner, x, y + 2, Rotation::R90);
    put(w, MetaBuilding::Belt, x + 1, y + 2, Rotation::R90);
    let via_belt = put(w, MetaBuilding::Trash, x + 2, y + 2, Rotation::R0);

    let mut seen = std::collections::HashSet::new();
    for _ in 0..60 * 8 {
        game.frame(FRAME);
        let anims = &game.world.acceptor_animations;
        for id in anims.buildings() {
            for (progress, a) in anims.of(id) {
                // 0 right after an ejector hands over (it runs after the acceptors).
                assert!((0.0..=1.0).contains(&progress));
                assert_eq!(a.direction, Direction::Left, "from the left, locally");
                seen.insert(id);
            }
        }
    }
    assert!(seen.contains(&direct), "from the miner's ejector");
    assert!(seen.contains(&via_belt), "from the belt");
}

#[test]
fn reviewing_a_puzzle_opens_the_submit_form_and_retries_after_an_error() {
    let assets = Assets::load_default().expect("assets");
    let mut game = Game::new_puzzle_edit(assets, VIEW, 1.0);
    frames(&mut game, 2);
    // Reviewing an empty puzzle says what's missing.
    let review = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.puzzle
            .as_ref()
            .unwrap()
            .rect_of(&canvas, &game.world, "review")
            .expect("the editor's review button")
    };
    click(&mut game, center(review), MouseButton::Left);
    assert_eq!(
        game.dialogs.stack.last().map(|d| d.content.clone()),
        Some(t("puzzleMenu.validation.noProducers"))
    );
    // Its OK has no key: Enter leaves it up.
    press(&mut game, Key::Enter);
    let ok = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs.button_rect(&canvas, 0).unwrap()
    };
    click(&mut game, center(ok), MouseButton::Left);
    assert!(!game.dialogs.is_open());
    // A producer feeding a goal acceptor down a belt.
    let item = shapez_sim::item::Item::Shape(shapez_sim::shape::Shape::parse("CuCuCuCu").unwrap());
    let place = |world: &mut World, meta, y| {
        world
            .try_place_building(
                meta,
                TileVec::new(0, y),
                Rotation::R0,
                0,
                Rotation::R0,
                Variant::Default,
            )
            .expect("fits")
    };
    let p = place(&mut game.world, MetaBuilding::ConstantProducer, 2);
    game.world
        .entities
        .get_mut(p)
        .unwrap()
        .set_constant_signal(Some(Some(item)));
    place(&mut game.world, MetaBuilding::Belt, 1);
    place(&mut game.world, MetaBuilding::GoalAcceptor, 0);
    // The goal only takes its item while playing: run until it is green.
    frames(&mut game, 240);
    assert_eq!(game.world.validate_puzzle(), None);
    click(&mut game, center(review), MouseButton::Left);
    let top = game.dialogs.stack.last().map(|d| d.content.clone());
    assert_eq!(
        top.as_deref(),
        Some(t("puzzleMenu.validatingPuzzle").as_str()),
        "{:?}",
        game.world.validate_puzzle()
    );
    // 750 ms later the review has simulated and the form is up.
    frames(&mut game, 50);
    let form = game
        .dialogs
        .stack
        .last()
        .and_then(|d| d.form.clone())
        .expect("the submit form");
    assert_eq!(
        game.dialogs.stack.last().unwrap().purpose,
        Purpose::SubmitPuzzle
    );
    assert_eq!(form.items.len(), 8);
    assert!(form.items[0].equals(&item));
    // Pick the goal's shape as the icon, name it and submit.
    let (icon, name) = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        (
            game.dialogs.item_rect(&canvas, 0).unwrap(),
            game.dialogs.before_input_rect(&canvas).unwrap(),
        )
    };
    click(&mut game, center(icon), MouseButton::Left);
    click(&mut game, center(name), MouseButton::Left);
    game.text_input("square one");
    shapez_app::api::set_token(None);
    press(&mut game, Key::Enter);
    // Not logged in: the submit fails and offers a retry.
    frames(&mut game, 2);
    let d = game.dialogs.stack.last().expect("the error");
    assert_eq!(d.purpose, Purpose::PuzzleSubmitError);
    assert!(d.content.ends_with(" not-logged-in"), "{}", d.content);
    let retry = {
        let mut list = DrawList::default();
        let canvas = Canvas::new(&mut list, &mut game.assets, game.camera, game.dpr);
        game.dialogs.button_rect(&canvas, 1).unwrap()
    };
    click(&mut game, center(retry), MouseButton::Left);
    let form = game
        .dialogs
        .stack
        .last()
        .and_then(|d| d.form.clone())
        .expect("the form again");
    assert_eq!(form.before.unwrap().input.value, "square one");
    assert_eq!(form.input.value, "CuCuCuCu");
}

#[test]
fn a_new_puzzle_opens_with_its_zone_in_the_middle_of_the_window() {
    // `initNewGame` returns before it moves the camera when the mode has no
    // hub, so a puzzle's camera stays on (0, 0), the zone's center.
    let assets = Assets::load_default().expect("assets");
    let mut game = Game::new_puzzle_edit(assets, VIEW, 1.0);
    frames(&mut game, 2);
    assert_eq!(game.camera.center, [0.0, 0.0]);
    assert!(game.extras.waypoints.is_empty(), "no hub, no hub waypoint");
}

#[test]
fn a_controller_lays_belts_zooms_and_moves_the_map() {
    use shapez_app::gamepad::{Button, PadMapper, PadState};

    let dir = temp_dir("pad");
    let mut game = new_game(&dir);
    frames(&mut game, 2);
    let mut pad = PadMapper::new();
    let send = |game: &mut Game, pad: &mut PadMapper, state: &PadState| {
        for input in pad.update(state, FRAME, VIEW, game.mouse) {
            input.send(game);
        }
        frames(game, 1);
    };

    // The right bumper goes through the toolbar: the miner first (after
    // the belt, as upstream's Tab does), then round to the belt.
    let rb = PadState::default().with(Button::RightBumper);
    send(&mut game, &mut pad, &rb);
    send(&mut game, &mut pad, &PadState::default());
    assert_eq!(game.placer.current(), Some(MetaBuilding::Miner));
    for _ in 0..12 {
        if game.placer.current() == Some(MetaBuilding::Belt) {
            break;
        }
        send(&mut game, &mut pad, &rb);
        send(&mut game, &mut pad, &PadState::default());
    }
    assert_eq!(game.placer.current(), Some(MetaBuilding::Belt));

    // Hold A at a tile and push the right stick right: a line of belts.
    let start = tile_pos(&game, 3, 2);
    game.mouse_move(start);
    let a = PadState::default().with(Button::South);
    send(&mut game, &mut pad, &a);
    let right = PadState {
        right_stick: [0.7, 0.0],
        ..a
    };
    let goal = tile_pos(&game, 8, 2)[0];
    while game.mouse.unwrap()[0] < goal {
        send(&mut game, &mut pad, &right);
    }
    send(&mut game, &mut pad, &PadState::default());
    for x in 3..=8 {
        assert_eq!(
            building_at(&game.world, x, 2),
            Some((MetaBuilding::Belt, Rotation::R90)),
            "belt at {x},2"
        );
    }

    // B stops placing; the triggers zoom; the left stick moves the map.
    let b = PadState::default().with(Button::East);
    send(&mut game, &mut pad, &b);
    send(&mut game, &mut pad, &PadState::default());
    assert_eq!(game.placer.current(), None);
    let zoom = game.camera.zoom;
    let rt = PadState {
        right_trigger: 1.0,
        ..PadState::default()
    };
    for _ in 0..20 {
        send(&mut game, &mut pad, &rt);
    }
    send(&mut game, &mut pad, &PadState::default());
    frames(&mut game, 30);
    assert!(game.camera.zoom > zoom, "{} -> {}", zoom, game.camera.zoom);
    let center = game.camera.center;
    let left = PadState {
        left_stick: [-1.0, 0.0],
        ..PadState::default()
    };
    for _ in 0..30 {
        send(&mut game, &mut pad, &left);
    }
    send(&mut game, &mut pad, &PadState::default());
    assert!(game.camera.center[0] < center[0] - 10.0);
    let _ = std::fs::remove_dir_all(&dir);
}
