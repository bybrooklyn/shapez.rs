//! Screenshots for comparing shapez.rs with upstream, frame for frame.
//!
//! - `parity_shot save SCENE SAVES_DIR` writes a savegame in upstream's
//!   format (scenes: `fresh`, `factory`, `blueprints`), and with `$PARITY_SETTINGS` set
//!   (`id=value,...`) the app settings beside it.
//! - `$PARITY_OPEN` (`shop`, `statistics`) opens that dialog for the shot.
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
use shapez_sim::{Direction, MapResource, TileVec, World};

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
    let assets = Assets::load_default().expect("assets");
    let mut game =
        Game::open_latest(dir.clone(), assets, [1280.0, 720.0], 1.0, 1234).expect("open");
    match scene {
        "fresh" => {}
        "factory" => build_demo_factory(&mut game.world),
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
        other => panic!("unknown scene {other}"),
    }
    game.save().expect("save");
    if let Some(settings) = env_settings() {
        std::fs::write(dir.join("app_settings.bin"), settings.to_bytes()).expect("settings");
    }
}

fn shot(dir: PathBuf, out: PathBuf, w: u32, h: u32) {
    let gpu = Gpu::headless().expect("gpu");
    let assets = Assets::load_default().expect("assets");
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
        Ok("statistics") => {
            let now = game.realtime;
            game.statistics.show(&game.world, &game.extras, now);
        }
        Ok(other) => panic!("unknown PARITY_OPEN {other}"),
        Err(_) => {}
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
        game.hud.on_selection_changed(Some(meta));
        game.placer
            .set_variant(shapez_sim::building::Variant::from_name(variant).expect("variant"));
    }
    // $PARITY_ZOOM: the camera's zoom level, as run.sh sets upstream's.
    if let Ok(z) = std::env::var("PARITY_ZOOM") {
        game.camera.zoom = z.parse().expect("PARITY_ZOOM");
    }
    // $MOUSE_X/$MOUSE_Y: the pointer, where upstream_shot.mjs puts it.
    if let (Ok(x), Ok(y)) = (std::env::var("MOUSE_X"), std::env::var("MOUSE_Y")) {
        game.mouse_move([x.parse().expect("MOUSE_X"), y.parse().expect("MOUSE_Y")]);
    }
    game.realtime += 1.0;
    game.frame(0.0);
    let camera = game.camera;
    game.draw();
    renderer.upload(&gpu, &game.assets.atlas.take_uploads());
    let image = render_offscreen(&gpu, &mut renderer, w, h, [0.0; 4], &camera, &game.list);
    std::fs::write(out, image.to_png()).expect("write png");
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
