//! Screenshots for comparing shapez.rs with upstream, frame for frame.
//!
//! - `parity_shot save SCENE SAVES_DIR` writes a savegame in upstream's
//!   format (scenes: `fresh`, `factory`, `bench`, `blueprints`, `wires`), and with `$PARITY_SETTINGS` set
//!   (`id=value,...`) the app settings beside it.
//! - `$PARITY_OPEN` (`shop`, `statistics`, `signal`, `viewer:KEY`) opens that dialog for
//!   the shot; `$PARITY_LAYER=wires` shows the wires layer.
//! - `parity_shot shot SAVES_DIR OUT.png [WIDTH HEIGHT]` opens the newest
//!   savegame there and renders one frame of it, HUD included, offscreen.
//!
//! `tools/parity/` loads the same savegame in upstream's desktop build and
//! screenshots it, then diffs the two.

use std::path::PathBuf;

use shapez_app::game::Game;
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};
use shapez_sim::building::{MetaBuilding, Variant};
use shapez_sim::{Direction, Layer, MapResource, Rotation, TileVec, World};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("save") => save(&args[2], PathBuf::from(&args[3])),
        Some("shot") => {
            let w: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1280);
            let h: u32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(720);
            shot(PathBuf::from(&args[2]), PathBuf::from(&args[3]), w, h)
        }
        _ => {
            eprintln!("usage: parity_shot save SCENE DIR | shot DIR OUT.png [W H]");
            std::process::exit(2);
        }
    }
}

fn save(scene: &str, dir: PathBuf) {
    std::fs::create_dir_all(&dir).expect("saves dir");
    let mut assets = Assets::load_default().expect("assets");
    // One frame is drawn: load the tutorial GIF in it.
    assets.blocking_loads = true;
    let mut game =
        Game::open_latest(dir.clone(), assets, [1280.0, 720.0], 1.0, 1234).expect("open");
    match scene {
        "fresh" => {}
        "factory" => build_demo_factory(&mut game.world),
        // `shapez --bench`'s factory of side x side belt loops ($BENCH_SIDE,
        // 30: about 29,000 buildings, items moving), for resource use.
        "bench" => {
            let side = std::env::var("BENCH_SIDE")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(30);
            for op in shapez_sim::bench::build(side) {
                shapez_sim::bench::apply(&mut game.world, &op);
            }
        }
        // Blueprints unlocked, with 30 blueprint shapes in the hub.
        "blueprints" => {
            let goals = &mut game.world.hub_goals;
            goals
                .gained_rewards
                .push(shapez_sim::levels::Reward::Blueprints);
            goals
                .stored_shapes
                .add(shapez_sim::blueprint::BLUEPRINT_SHAPE_KEY, 30);
        }
        // Everything unlocked and a few wire circuits: a red constant
        // signal into a display, a lever into another, and a NOT gate.
        "wires" => build_wires(&mut game.world),
        // Three chainable miners in a row on a patch by the hub, feeding
        // right; prints the middle one's screen center (for MOUSE_X/Y).
        "miners" => {
            let world = &mut game.world;
            let free = |w: &World, x: i32, y: i32| {
                w.map
                    .chunk_at_tile(x, y)
                    .and_then(|c| c.lower_layer_at(x, y))
                    .is_some()
                    && w.map.layer_content_xy(x, y, Layer::Regular).is_none()
            };
            let (x, y) = (-6..6)
                .flat_map(|y| (-12..10).map(move |x| (x, y)))
                .find(|&(x, y)| (0..3).all(|i| free(world, x + i, y)))
                .expect("a resource row by the hub");
            for i in 0..3 {
                world
                    .place_building_like_player(
                        MetaBuilding::Miner,
                        TileVec::new(x + i, y),
                        Rotation::R90,
                        Variant::Chainable,
                    )
                    .expect("miner");
            }
            let (sx, sy) = game
                .camera
                .world_to_screen((x + 1) as f32 * 32.0 + 16.0, y as f32 * 32.0 + 16.0);
            eprintln!("middle miner at {sx} {sy} (tile {}, {y})", x + 1);
        }
        // Balancers, a merger, a splitter and a reader with belts under
        // and over them (the belt underlays).
        "balancers" => {
            let world = &mut game.world;
            world
                .hub_goals
                .gained_rewards
                .extend(shapez_sim::levels::Reward::ALL);
            let mut place = |meta, variant, x, y| {
                world
                    .place_building_like_player(meta, TileVec::new(x, y), Rotation::R0, variant)
                    .expect("placed");
            };
            // The 2x1 balancer: in and out on its left, out only on its right.
            place(MetaBuilding::Balancer, Variant::Default, 4, -4);
            place(MetaBuilding::Belt, Variant::Default, 4, -3);
            place(MetaBuilding::Belt, Variant::Default, 4, -5);
            place(MetaBuilding::Belt, Variant::Default, 5, -5);
            // Merger and splitter: in and out; a reader: in only.
            for (i, (meta, variant)) in [
                (MetaBuilding::Balancer, Variant::Merger),
                (MetaBuilding::Balancer, Variant::Splitter),
                (MetaBuilding::Reader, Variant::Default),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 8 + 3 * i as i32;
                place(meta, variant, x, -4);
                place(MetaBuilding::Belt, Variant::Default, x, -3);
                if meta != MetaBuilding::Reader {
                    place(MetaBuilding::Belt, Variant::Default, x, -5);
                }
            }
        }
        other => panic!("unknown scene {other}"),
    }
    game.save().expect("save");
    // Upstream reads only its own `.bin` files: write the game as one too.
    if let Some(sg) = &game.savegame
        && let Some(id) = &sg.internal_id
    {
        let bytes = sg.store.export(id).expect("export");
        std::fs::write(sg.store.legacy_path_of(id), bytes).expect("bin");
        let list = shapez_save::file::SavegameList {
            savegames: sg.store.savegames().to_vec(),
        };
        std::fs::write(dir.join("savegames.bin"), list.to_bytes()).expect("list");
    }
    if let Some(settings) = env_settings() {
        std::fs::write(dir.join("app_settings.bin"), settings.to_bytes()).expect("settings");
    }
}

fn shot(dir: PathBuf, out: PathBuf, w: u32, h: u32) {
    let gpu = Gpu::headless().expect("gpu");
    let mut assets = Assets::load_default().expect("assets");
    // One frame is drawn: load the tutorial GIF in it.
    assets.blocking_loads = true;
    let mut renderer = SpriteRenderer::new(
        &gpu,
        wgpu::TextureFormat::Rgba8Unorm,
        ATLAS_SIZE,
        ATLAS_MIPS,
    );
    let mut game = Game::open_latest(dir.clone(), assets, [w as f32, h as f32], 1.0, 1234)
        .expect("open savegame");
    if let Ok(file) = std::fs::read(dir.join("app_settings.bin")) {
        game.apply_settings(&shapez_save::AppSettings::from_bytes(&file).expect("settings"));
    }
    // $PARITY_OPEN: a dialog open over the game (`shop` or `statistics`),
    // fully faded in, as run.sh opens it in upstream.
    match std::env::var("PARITY_OPEN").as_deref() {
        Ok("shop") => game.hud.open_shop(),
        // `viewer:KEY`: the shape viewer for that shape.
        Ok(v) if v.starts_with("viewer:") => {
            let shape = shapez_sim::shape::Shape::parse(&v[7..]).expect("a shape key");
            game.hud.shape_viewer = Some(shapez_app::shape_viewer::ShapeViewer::new(shape));
        }
        Ok("pause") => {
            let now = game.realtime - 10.0;
            game.settings_menu.show(&game.world, now);
        }
        Ok("statistics") => {
            let now = game.realtime;
            game.statistics.show(&game.world, &game.extras, now);
        }
        // The first constant signal's edit dialog (wires scene).
        Ok("signal") => {
            let id = game
                .world
                .entities
                .iter()
                .find(|e| e.constant_signal.is_some())
                .map(|e| e.uid)
                .expect("a constant signal");
            let now = game.realtime;
            shapez_app::constant_signal::open(
                &mut game.dialogs,
                &game.world,
                &game.extras.pinned_shapes,
                id,
                false,
                now,
            );
        }
        // `intro:N`: the level-complete screen closed at level N (3 or 5:
        // its introduction dialog).
        Ok(v) if v.starts_with("intro:") => {
            game.world.hub_goals.level = v[6..].parse().expect("a level");
            // Past the level-complete screens the jump would bring up.
            let now = game.realtime;
            game.hud.update(&game.world, now);
            game.hud.unlock = None;
            game.after_level_closed();
        }
        // `unlock:N`: level N's level-complete screen, its button unlocked.
        Ok(v) if v.starts_with("unlock:") => {
            let level: u64 = v[7..].parse().expect("a level");
            game.hud.unlock = Some(shapez_app::hud::UnlockScreen {
                level,
                reward: shapez_sim::levels::REGULAR_MODE_LEVELS[level as usize - 1].reward,
                shown_at: game.realtime - 10.0,
                delay: 0.0,
            });
        }
        Ok(other) => panic!("unknown PARITY_OPEN {other}"),
        Err(_) => {}
    }
    // $PARITY_LAYER=wires: the wires layer, its overlay faded fully in.
    let wires = std::env::var("PARITY_LAYER").as_deref() == Ok("wires");
    if wires {
        game.world.current_layer = shapez_sim::Layer::Wires;
    }
    // $PARITY_REWARDS: upstream reward keys (`reward_rotator_ccw,...`)
    // granted in both games.
    if let Ok(list) = std::env::var("PARITY_REWARDS") {
        for key in list.split(',') {
            let reward = shapez_sim::levels::Reward::from_name(key).expect("PARITY_REWARDS");
            if !game.world.hub_goals.gained_rewards.contains(&reward) {
                game.world.hub_goals.gained_rewards.push(reward);
            }
        }
    }
    // $PARITY_PLACE: a building (and variant) picked for placement,
    // `id` or `id:variant`, as run.sh picks it in upstream.
    if let Ok(spec) = std::env::var("PARITY_PLACE") {
        let (id, variant) = spec.split_once(':').unwrap_or((&spec, "default"));
        let meta = shapez_sim::building::MetaBuilding::from_id(id).expect("PARITY_PLACE building");
        game.placer.set_current(Some(meta), &game.world);
        game.hud.on_selection_changed(&game.world.mode, Some(meta));
        game.placer
            .set_variant(shapez_sim::building::Variant::from_name(variant).expect("variant"));
    }
    // $PARITY_ZOOM: the camera's zoom level, as run.sh sets upstream's.
    let zoomed = if let Ok(z) = std::env::var("PARITY_ZOOM") {
        game.camera.zoom = z.parse().expect("PARITY_ZOOM");
        true
    } else {
        false
    };
    // $PARITY_CAMERA=x,y: the camera's center in world pixels, as run.sh
    // sets upstream's; the compass then fades in over a hundred frames.
    let moved = if let Ok(c) = std::env::var("PARITY_CAMERA") {
        let (x, y) = c.split_once(',').expect("PARITY_CAMERA=x,y");
        game.camera.center = [x.parse().expect("x"), y.parse().expect("y")];
        true
    } else {
        false
    };
    // $MOUSE_X/$MOUSE_Y: the pointer, where upstream_shot.mjs puts it.
    if let (Ok(x), Ok(y)) = (std::env::var("MOUSE_X"), std::env::var("MOUSE_Y")) {
        game.mouse_move([x.parse().expect("MOUSE_X"), y.parse().expect("MOUSE_Y")]);
    }
    // A frame drawn first starts the overlays' entrance animations,
    // which a second later have run.
    game.draw();
    game.realtime += 1.0;
    game.frame(0.0);
    // The map overview fades in over a few frames, as the wires do.
    if wires || zoomed {
        for _ in 0..60 {
            game.frame(0.0);
        }
    }
    if moved {
        for _ in 0..120 {
            game.draw();
        }
    }
    // $PARITY_STEPS: pointer steps and frames written along the way, for
    // hover and press timing (`move X Y`, `down X Y`, `up X Y`, `run MS`
    // in 60 Hz frames, `snap PATH`).
    let mut snap = |game: &mut Game, path: &std::path::Path| {
        let camera = game.camera;
        game.draw();
        renderer.upload(&gpu, &game.assets.atlas.take_uploads());
        let image = render_offscreen(&gpu, &mut renderer, w, h, [0.0; 4], &camera, &game.list);
        std::fs::write(path, image.to_png()).expect("write png");
    };
    if let Ok(steps) = std::env::var("PARITY_STEPS") {
        use shapez_app::input::MouseButton;
        let words: Vec<&str> = steps.split_whitespace().collect();
        let num = |s: &str| -> f32 { s.parse().expect("a number") };
        let mut i = 0;
        while i < words.len() {
            match words[i] {
                "move" | "down" | "up" => {
                    let pos = [num(words[i + 1]), num(words[i + 2])];
                    game.mouse_move(pos);
                    match words[i] {
                        "down" => game.mouse_down(pos, MouseButton::Left),
                        "up" => game.mouse_up(pos, MouseButton::Left),
                        _ => {}
                    }
                    i += 3;
                }
                "run" => {
                    let mut left = num(words[i + 1]) as f64;
                    while left > 0.0 {
                        let dt = left.min(1000.0 / 60.0);
                        game.frame(dt);
                        game.draw();
                        left -= dt;
                    }
                    i += 2;
                }
                "snap" => {
                    snap(&mut game, std::path::Path::new(words[i + 1]));
                    i += 2;
                }
                other => panic!("unknown step {other}"),
            }
        }
    }
    snap(&mut game, &out);
}

/// `$PARITY_SETTINGS`: `id=value,id=value` over the default settings,
/// written as `app_settings.bin` beside the savegame so both games start
/// with them.
fn env_settings() -> Option<shapez_save::AppSettings> {
    use shapez_save::SettingValue;
    let spec = std::env::var("PARITY_SETTINGS").ok()?;
    let mut settings = shapez_save::AppSettings::default();
    for pair in spec.split(',').filter(|p| !p.is_empty()) {
        let (id, value) = pair.split_once('=').expect("id=value");
        let value = match settings.get(id) {
            Some(SettingValue::Bool(_)) => SettingValue::Bool(value == "true"),
            Some(SettingValue::Range(_)) => SettingValue::Range(value.parse().expect("number")),
            Some(SettingValue::Enum(_)) => SettingValue::Enum(value.to_string()),
            None => panic!("unknown setting {id}"),
        };
        assert!(settings.set(id, value), "bad value for {id}");
    }
    Some(settings)
}

/// A miner on the first goal's shape and a belt into the hub.
fn build_wires(world: &mut World) {
    use shapez_sim::building::{MetaBuilding as M, Variant};
    use shapez_sim::{Rotation as R, TileVec};
    world
        .hub_goals
        .gained_rewards
        .extend(shapez_sim::levels::Reward::ALL);
    let mut place = |meta, x, y, r| {
        world
            .place_building_like_player(meta, TileVec::new(x, y), r, Variant::Default)
            .expect("placed")
    };
    let signal = place(M::ConstantSignal, 2, -3, R::R90);
    for x in 3..7 {
        place(M::Wire, x, -3, R::R90);
    }
    place(M::Display, 7, -3, R::R90);
    let lever = place(M::Lever, 2, -1, R::R90);
    for x in 3..5 {
        place(M::Wire, x, -1, R::R90);
    }
    place(M::LogicGate, 5, -1, R::R90);
    place(M::Wire, 6, -1, R::R90);
    place(M::Display, 7, -1, R::R90);
    for y in -1..2 {
        place(M::Wire, 3, y + 1, R::R180);
    }
    if let Some(s) = world
        .entities
        .get_mut(signal)
        .and_then(|e| e.constant_signal.as_mut())
    {
        *s = Some(shapez_sim::Item::Color(shapez_sim::Color::Red));
    }
    if let Some(l) = world.entities.get_mut(lever).and_then(|e| e.lever.as_mut()) {
        *l = true;
    }
}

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
