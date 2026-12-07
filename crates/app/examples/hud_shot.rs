//! Renders the game with its HUD offscreen, the way a player sees it:
//! `cargo run -p shapez-app --example hud_shot -- OUTDIR [WIDTH HEIGHT]`.
//! Writes `hud.png` (playing, a belt selected), `shop.png`, `unlock.png`
//! `notification.png`, and the markers: `marker-dialog.png`,
//! `markers.png` (the list) and `markers-overview.png`, the F4 overlay
//! (`debug-info.png`, `debug-info-detailed.png`), F2's `hud-hidden.png`
//! and F3's export, `base.png`.

use std::path::PathBuf;

use shapez_app::game::Game;
use shapez_app::input::Key;
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen, render_offscreen_tiled};
use shapez_sim::building::{MetaBuilding, Variant};
use shapez_sim::levels::upgrades;
use shapez_sim::{Direction, MapResource, TileVec, UpgradeId, World};

const FRAME: f64 = 1000.0 / 60.0;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(args.get(1).cloned().unwrap_or_else(|| "screenshots".into()));
    let w: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(720);
    std::fs::create_dir_all(&out).expect("create output dir");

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
    let mut game = Game::new_game(1234, assets, [w as f32, h as f32], 1.0);
    build_demo_factory(&mut game.world);
    // A couple of levels in, so the shop and stats buttons show.
    for _ in 0..2 {
        let seed = 1234;
        game.world.hub_goals.on_goal_completed(seed);
    }
    run(&mut game, 1);
    game.hud.unlock = None;
    game.hud.notifications.clear();
    for r in &upgrades()[UpgradeId::Belt.index()][0].required {
        game.world
            .hub_goals
            .stored_shapes
            .add(r.shape, r.amount as i64);
    }
    run(&mut game, 60 * 30);
    game.hud.notifications.clear();

    let mut shot = |game: &mut Game, name: &str| {
        let camera = game.camera;
        let n = game.draw().len();
        renderer.upload(&gpu, &game.assets.atlas.take_uploads());
        let image = render_offscreen(&gpu, &mut renderer, w, h, [0.0; 4], &camera, &game.list);
        std::fs::write(out.join(name), image.to_png()).expect("write png");
        println!("{name}: {n} sprites");
    };

    // Playing: the belt picked, the cursor over a free tile.
    game.key_down(Key::ch('1'));
    game.key_up(Key::ch('1'));
    let (sx, sy) = game
        .camera
        .world_to_screen(6.0 * 32.0 + 16.0, -3.0 * 32.0 + 16.0);
    game.mouse_move([sx, sy]);
    run(&mut game, 2);
    shot(&mut game, "hud.png");

    // A notification (after saving).
    game.hud.on_game_saved(game.realtime);
    game.hud.notify(
        "A new upgrade is available!",
        shapez_app::hud::NotificationKind::Upgrade,
        game.realtime,
    );
    run(&mut game, 30);
    shot(&mut game, "notification.png");

    // The shop.
    game.key_down(Key::Escape);
    game.key_up(Key::Escape);
    game.key_down(Key::ch('F'));
    game.key_up(Key::ch('F'));
    game.mouse_move([w as f32 * 0.5, h as f32 * 0.5]);
    run(&mut game, 30);
    shot(&mut game, "shop.png");
    game.key_down(Key::Escape);
    game.key_up(Key::Escape);

    // Markers: the name dialog, then the list and the map overview.
    game.camera.center = [-320.0, -320.0];
    game.key_down(Key::ch('M'));
    game.key_up(Key::ch('M'));
    game.text_input("iron works");
    run(&mut game, 10);
    shot(&mut game, "marker-dialog.png");
    game.key_down(Key::Enter);
    game.key_up(Key::Enter);
    game.camera.center = [480.0, 160.0];
    game.key_down(Key::ch('M'));
    game.key_up(Key::ch('M'));
    game.text_input("CuCuCuCu");
    game.key_down(Key::Enter);
    game.key_up(Key::Enter);
    game.hud.notifications.clear();
    game.camera.center = [0.0, 0.0];
    run(&mut game, 10);
    shot(&mut game, "markers.png");
    game.camera.zoom = 0.4;
    game.controls.desired_zoom = None;
    // (Faded in by the draws, which `run` skips.)
    game.markers.opacity = 1.0;
    run(&mut game, 2);
    shot(&mut game, "markers-overview.png");
    game.camera.zoom = 1.0;

    // F4: the debug info, regular then detailed; F2: the HUD hidden.
    game.key_down(Key::Code(115));
    game.key_up(Key::Code(115));
    run(&mut game, 30);
    shot(&mut game, "debug-info.png");
    game.key_down(Key::Code(115));
    game.key_up(Key::Code(115));
    run(&mut game, 30);
    shot(&mut game, "debug-info-detailed.png");
    game.key_down(Key::Code(115));
    game.key_up(Key::Code(115));
    game.key_down(Key::F2);
    game.key_up(Key::F2);
    run(&mut game, 2);
    shot(&mut game, "hud-hidden.png");
    game.key_down(Key::F2);
    game.key_up(Key::F2);

    // The level-complete screen, after its button unlocks.
    game.world.hub_goals.on_goal_completed(1234);
    run(&mut game, 120);
    shot(&mut game, "unlock.png");

    // F3's export of the whole base, as the window renders it.
    let export =
        shapez_app::screenshot::build(&game.scene, &game.world, &mut game.assets, game.realtime);
    renderer.upload(&gpu, &game.assets.atlas.take_uploads());
    let image = render_offscreen_tiled(
        &gpu,
        &mut renderer,
        export.width,
        export.height,
        [0.0; 4],
        &export.camera,
        &export.list,
    );
    std::fs::write(out.join("base.png"), image.to_png()).expect("write png");
    println!("base.png: {}x{}", export.width, export.height);
}

fn run(game: &mut Game, frames: usize) {
    for _ in 0..frames {
        game.frame(FRAME);
    }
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
