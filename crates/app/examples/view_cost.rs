//! What each view of the drawing race costs the processor, with no window
//! and no graphics card: the views of `tools/race/meter.rs` over the same
//! factory, timing the game's work (`frame()`) and building the draw list
//! (`draw()`) apart.
//!
//!   view_cost FACTORY.json [FRAMES]
//!
//! `VIEW=name` runs the views whose names contain it, and `VIEW_LISTS=DIR`
//! writes each view's last draw list there, to compare two builds.

#![allow(dead_code)]

use std::time::Instant;

use shapez_app::game::Game;
use shapez_render::assets::Assets;

#[path = "../../../tools/race/meter.rs"]
mod meter;
use meter::{CENTER, Over, VIEWS};

fn median(t: &mut [f64]) -> f64 {
    t.sort_by(f64::total_cmp);
    t[t.len() / 2]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let text = std::fs::read_to_string(&args[0]).expect("the factory file");
    let frames: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(240);
    let shapez_sim::save::Value::Object(o) =
        shapez_sim::save::json::parse(&text).expect("the factory's JSON")
    else {
        panic!("not a savegame object");
    };
    let (mut world, _, _) =
        shapez_sim::World::from_dump_repairing(o.get("dump").expect("dump"), 60.0).expect("load");
    for _ in 0..3600 {
        world.tick();
    }
    let assets = Assets::load_default().expect("assets");
    let size = [1280.0, 720.0];
    let mut game = Game::new_game(1, assets, size, 1.0);
    game.world = world;
    println!("view                     game ms   list ms   worst    sprites  upload KB");
    let only = std::env::var("VIEW").unwrap_or_default();
    for view in VIEWS.iter().filter(|v| v.name.contains(&only)) {
        match view.over {
            Over::Shop => game.hud.open_shop(),
            Over::Statistics => game
                .statistics
                .show(&game.world, &game.extras, game.realtime),
            Over::Pause => game.settings_menu.show(&game.world, game.realtime),
            Over::Nothing => {}
        }
        let (mut a, mut b, mut both) = (Vec::new(), Vec::new(), Vec::new());
        let mut bytes = 0;
        for i in 0..frames + 60 {
            let t = i as f32 / 60.0;
            let width = size[0] / (32.0 * view.zoom);
            let shift = (t * std::f32::consts::TAU / 6.0).sin() * view.swing * width;
            game.camera.zoom = view.zoom;
            game.camera.center = [(CENTER[0] + shift) * 32.0, (CENTER[1] + shift * 0.3) * 32.0];
            let t0 = Instant::now();
            game.frame(1000.0 / 60.0);
            let t1 = Instant::now();
            game.draw();
            let t2 = Instant::now();
            let uploads = game.assets.atlas.take_uploads();
            if i >= 60 {
                a.push((t1 - t0).as_secs_f64() * 1000.0);
                b.push((t2 - t1).as_secs_f64() * 1000.0);
                both.push((t2 - t0).as_secs_f64() * 1000.0);
                bytes += uploads
                    .iter()
                    .flat_map(|u| &u.levels)
                    .map(|l| l.data.len())
                    .sum::<usize>();
            }
        }
        both.sort_by(f64::total_cmp);
        println!(
            "{:24} {:7.3}   {:7.3}  {:7.3}  {:7}  {:9.1}",
            view.name,
            median(&mut a),
            median(&mut b),
            both[both.len() - 1],
            game.list.len(),
            bytes as f64 / frames as f64 / 1024.0
        );
        if let Some(dir) = std::env::var_os("VIEW_LISTS") {
            let mut out = String::new();
            for i in &game.list.instances {
                out.push_str(&format!("{i:?}\n"));
            }
            let file = std::path::Path::new(&dir).join(view.name.replace([' ', ','], "-"));
            std::fs::write(file, out).expect("write");
        }
        game.hud.close_shop();
        game.statistics.close();
        game.settings_menu.close();
    }
}
