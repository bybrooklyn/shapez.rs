//! This game's side of the drawing race (`tools/race/README.md`): opens
//! the factory `tools/race/factory.py` writes in the game's own window and
//! times its frames, view by view, with vsync off.
//!
//!   draw_race FACTORY.json
//!
//! It plays on a copy in a temporary folder, deleted at the end: the
//! player's savegames and settings are neither read nor written.

use std::cell::RefCell;

use shapez_app::shell::{Screen, Shell};
use shapez_app::window::{App, WindowOptions};
use shapez_save::store::SaveStore;
use winit::event_loop::{ControlFlow, EventLoop};

#[path = "../../../tools/race/meter.rs"]
mod meter;
use meter::{Meter, Over};

thread_local! {
    static METER: RefCell<Option<Meter>> = const { RefCell::new(None) };
}

/// Imports the factory as the game does and plays its first minute, so the
/// belts are full.
fn prepare(file: &str, dir: &std::path::Path) {
    let text = std::fs::read_to_string(file).expect("the factory file");
    let shapez_sim::save::Value::Object(o) =
        shapez_sim::save::json::parse(&text).expect("the factory's JSON")
    else {
        panic!("the factory isn't a savegame object");
    };
    let data = shapez_save::file::SavegameData {
        dump: o.get("dump").cloned(),
        last_update: shapez_save::store::now_ms(),
        mods: Vec::new(),
    };
    let mut store = SaveStore::open(dir).expect("a temporary folder");
    let id = store
        .import(&shapez_save::text::to_text(&data).into_bytes())
        .expect("import");
    let mut loaded = store.load(&id, 60.0).expect("load");
    for _ in 0..3600 {
        loaded.world.tick();
    }
    println!("shapez.rs: {} buildings", loaded.world.entities.len());
    store
        .save(&id, &loaded.world, &loaded.extras)
        .expect("save");
    store.flush().expect("save");
}

fn each_frame(shell: &mut Shell, pixels: [u32; 2]) -> bool {
    let muted = |s: &mut Shell| {
        for id in ["soundVolume", "musicVolume"] {
            s.settings.set(id, shapez_save::SettingValue::Range(0.0));
        }
    };
    let Screen::Game(game) = &mut shell.screen else {
        return false;
    };
    let size = game.camera.viewport;
    let next = METER.with_borrow_mut(|m| {
        m.get_or_insert_with(|| Meter::new("shapez.rs"))
            .frame(size, pixels)
    });
    let Some((view, [x, y])) = next else {
        return false;
    };
    game.prefs.autosave_seconds = None;
    game.mouse = None;
    game.camera.zoom = view.zoom;
    game.camera.center = [x * 32.0, y * 32.0];
    if game.hud.shop_open != (view.over == Over::Shop) {
        if view.over == Over::Shop {
            game.hud.open_shop();
        } else {
            game.hud.close_shop();
        }
    }
    if game.statistics.visible != (view.over == Over::Statistics) {
        if view.over == Over::Statistics {
            game.statistics
                .show(&game.world, &game.extras, game.realtime);
        } else {
            game.statistics.close();
        }
    }
    if game.settings_menu.visible != (view.over == Over::Pause) {
        if view.over == Over::Pause {
            game.settings_menu.show(&game.world, game.realtime);
        } else {
            game.settings_menu.close();
        }
    }
    muted(shell);
    true
}

fn main() {
    let Some(file) = std::env::args().nth(1) else {
        eprintln!("usage: draw_race FACTORY.json");
        std::process::exit(2);
    };
    let dir = std::env::temp_dir().join(format!("shapez-draw-race-{}", std::process::id()));
    prepare(&file, &dir);
    let size = std::env::var("RACE_SIZE").ok().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some([w.parse().ok()?, h.parse().ok()?])
    });
    let event_loop = EventLoop::new().expect("a display");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(WindowOptions {
        saves: dir.clone(),
        new_game: false,
        continue_game: true,
        frames: None,
        each_frame: Some(each_frame),
        size,
    });
    event_loop.run_app(&mut app).expect("the window");
    let error = app.error.take();
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
    if let Some(e) = error {
        eprintln!("shapez.rs: {e}");
        std::process::exit(1);
    }
}
