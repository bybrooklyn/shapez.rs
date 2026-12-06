//! Plays a script of mouse and key input into the game and prints what came
//! of it, for comparing with upstream fed the same input
//! (`tools/parity/upstream_input.mjs`).
//!
//!   input_replay SAVES_DIR SCRIPT [WIDTH HEIGHT]
//!
//! The script has one step per line (`#` starts a comment):
//! `move X Y`, `down left|right|middle`, `up left|right|middle`,
//! `key NAME` (press and release), `keydown NAME`, `keyup NAME`,
//! `wheel DELTA_Y` (browser sign: negative zooms in), `wait MS`,
//! `shot NAME.png` (a screenshot into `$SHOT_DIR`, default the current
//! directory), `stats_demo` (fills the production statistics and the hub's
//! storage with the same made-up numbers `upstream_input.mjs` uses).
//! Key names are Playwright's: `w`, `1`, `Escape`, `Shift`, `Tab`, ...
//!
//! Between steps the game runs frames of 1/60 s, as a browser would.

use std::path::PathBuf;

use shapez_app::game::Game;
use shapez_app::input::{Key, MouseButton};
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: input_replay SAVES_DIR SCRIPT [W H]");
        std::process::exit(2);
    }
    let w: f32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1280.0);
    let h: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(720.0);
    let script = std::fs::read_to_string(&args[2]).expect("script");
    let assets = Assets::load_default().expect("assets");
    let mut game = Game::open_latest(PathBuf::from(&args[1]), assets, [w, h], 1.0, 1234)
        .expect("open savegame");
    let frame = 1000.0 / 60.0;
    let mut gpu = None;
    game.frame(frame);
    for (n, line) in script.lines().enumerate() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let bad = |_: ()| -> ! { panic!("line {}: can't read {line:?}", n + 1) };
        match parts.as_slice() {
            ["move", x, y] => game.mouse_move([x.parse().unwrap(), y.parse().unwrap()]),
            ["down", b] => {
                let pos = game.mouse.unwrap_or([0.0, 0.0]);
                game.mouse_down(pos, button(b).unwrap_or_else(|| bad(())));
            }
            ["up", b] => {
                let pos = game.mouse.unwrap_or([0.0, 0.0]);
                game.mouse_up(pos, button(b).unwrap_or_else(|| bad(())));
            }
            ["key", k] => {
                let key = key(k).unwrap_or_else(|| bad(()));
                game.key_down(key);
                game.key_up(key);
            }
            ["keydown", k] => game.key_down(key(k).unwrap_or_else(|| bad(()))),
            ["keyup", k] => game.key_up(key(k).unwrap_or_else(|| bad(()))),
            ["wheel", dy] => {
                game.wheel(dy.parse().unwrap());
            }
            ["shot", name] => {
                let dir = std::env::var("SHOT_DIR").unwrap_or_else(|_| ".".into());
                shot(
                    &mut gpu,
                    &mut game,
                    &PathBuf::from(dir).join(name),
                    w as u32,
                    h as u32,
                );
                continue;
            }
            ["stats_demo"] => {
                stats_demo(&mut game.world);
                continue;
            }
            ["wait", ms] => {
                let mut left: f64 = ms.parse().unwrap();
                while left > 0.0 {
                    game.frame(frame.min(left));
                    left -= frame;
                }
                continue;
            }
            _ => bad(()),
        }
        // Each input lands between two frames.
        game.frame(frame);
    }
    print!("{}", state_json(&game));
}

/// Renders the current frame offscreen, as `parity_shot shot` does. One
/// renderer serves every shot, so the atlas uploads reach it in order.
fn shot(
    gpu: &mut Option<(Gpu, SpriteRenderer)>,
    game: &mut Game,
    out: &std::path::Path,
    w: u32,
    h: u32,
) {
    let (gpu, renderer) = gpu.get_or_insert_with(|| {
        let gpu = Gpu::headless().expect("gpu");
        let renderer = SpriteRenderer::new(
            &gpu,
            wgpu::TextureFormat::Rgba8Unorm,
            ATLAS_SIZE,
            ATLAS_MIPS,
        );
        (gpu, renderer)
    });
    let camera = game.camera;
    game.draw();
    renderer.upload(gpu, &game.assets.atlas.take_uploads());
    let image = render_offscreen(gpu, renderer, w, h, [0.0; 4], &camera, &game.list);
    std::fs::write(out, image.to_png()).expect("write png");
}

/// The numbers of `upstream_input.mjs`'s `stats_demo`, slice by slice.
fn stats_demo(world: &mut shapez_sim::World) {
    use shapez_sim::analytics::DataSource;
    let history = &mut world.analytics.history;
    for i in 0..history[DataSource::Produced as usize].len() {
        let p = &mut history[DataSource::Produced as usize][i];
        p.add("CuCuCuCu", ((i * 37) % 23 + 5) as i64);
        if i >= 60 {
            p.add("RuRuRuRu", (i as i64 - 60) * 2);
        }
        if i == 95 {
            p.add("SuSuSuSu", 7);
        }
        if i == 98 {
            p.add("WuWuWuWu", 12);
        }
        if i >= 90 {
            p.add("CuRuSuWu", 3);
        }
        if i >= 50 {
            history[DataSource::Delivered as usize][i].add("CuCuCuCu", (i % 5) as i64);
        }
    }
    world.hub_goals.stored_shapes.add("CuCuCuCu", 1234567);
    world.hub_goals.stored_shapes.add("RuRuRuRu", 42);
}

fn button(name: &str) -> Option<MouseButton> {
    Some(match name {
        "left" => MouseButton::Left,
        "right" => MouseButton::Right,
        "middle" => MouseButton::Middle,
        _ => return None,
    })
}

fn key(name: &str) -> Option<Key> {
    Some(match name {
        "Escape" => Key::Escape,
        "Enter" => Key::Enter,
        "Space" | " " => Key::Space,
        "Tab" => Key::Tab,
        "Shift" => Key::Shift,
        "Control" => Key::Ctrl,
        "Alt" => Key::Alt,
        "ArrowUp" => Key::ArrowUp,
        "ArrowDown" => Key::ArrowDown,
        "ArrowLeft" => Key::ArrowLeft,
        "ArrowRight" => Key::ArrowRight,
        "+" | "Equal" => Key::Plus,
        "-" | "Minus" => Key::Minus,
        "F2" => Key::F2,
        "Delete" => Key::Delete,
        s if s.chars().count() == 1 && s.chars().all(|c| c.is_ascii_alphanumeric()) => {
            Key::ch(s.chars().next().unwrap())
        }
        _ => return None,
    })
}

/// The same fields `upstream_input.mjs` prints.
fn state_json(game: &Game) -> String {
    let mut entities: Vec<(u32, i32, i32, i32)> = game
        .world
        .entities
        .iter()
        .map(|e| {
            let s = &e.static_map;
            (s.code.0, s.origin.x, s.origin.y, s.rotation.degrees())
        })
        .collect();
    entities.sort();
    let list: Vec<String> = entities
        .iter()
        .map(|(c, x, y, r)| format!("[{c},{x},{y},{r}]"))
        .collect();
    let selected = game
        .placer
        .current()
        .map(|b| format!("\"{}\"", b.id()))
        .unwrap_or_else(|| "null".into());
    format!(
        "{{\"center\":[{:.3},{:.3}],\"zoom\":{:.5},\"selected\":{},\"shop\":{},\"menu\":{},\"stats\":{},\"stats_view\":{},\"dialogs\":{},\"entities\":[{}]}}\n",
        game.camera.center[0],
        game.camera.center[1],
        game.camera.zoom,
        selected,
        game.hud.shop_open,
        game.settings_menu.visible,
        game.statistics.visible,
        {
            let (source, mode, sorted, unit) = game.statistics.view();
            format!("[\"{source}\",\"{mode}\",{sorted},\"{unit}\"]")
        },
        game.dialogs.stack.len(),
        list.join(",")
    )
}
