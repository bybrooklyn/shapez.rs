//! Renders the main menu offscreen, for comparing with upstream's
//! (`tools/parity/upstream_shot.mjs` with `MAIN_MENU=1`).
//!
//!   [SHAPEZ_LANG=id] menu_shot SAVES_DIR OUT.png [MS [W H]] [move X Y] [click X Y]
//!       [press NAME] [scroll Y] [request settings|keybindings]
//!
//! `press NAME` clicks a part of the menu by name (`changelog`, `import`,
//! ...) once it has faded in, and gives the next state its fade; `scroll Y`
//! scrolls a textual state's box.
//! Runs `MS` milliseconds of frames (default 3000) and prints the boxes of
//! the main parts as JSON.

use std::path::PathBuf;

use shapez_app::input::MouseButton;
use shapez_app::shell::{Screen, Shell};
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::canvas::Canvas;
use shapez_render::draw::DrawList;
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: menu_shot SAVES_DIR OUT.png [MS [W H]] [move X Y] [click X Y]");
        std::process::exit(2);
    }
    let ms: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3000.0);
    let w: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1280.0);
    let h: f32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(720.0);
    let assets = Assets::load_default().expect("assets");
    let mut shell =
        Shell::menu(PathBuf::from(&args[1]), assets, [w, h], 1.0, 1234).expect("open saves");
    // As the game starts: auto-detect resolves to a language.
    shell.init_language();
    // `SHAPEZ_LANG=ja` draws the menu in that language.
    if let Ok(id) = std::env::var("SHAPEZ_LANG") {
        shapez_render::translations::set_language_id(&id).expect("language");
    }
    let frame: f64 = 1000.0 / 60.0;
    let gpu = Gpu::headless().expect("gpu");
    let mut renderer = SpriteRenderer::new(
        &gpu,
        wgpu::TextureFormat::Rgba8Unorm,
        ATLAS_SIZE,
        ATLAS_MIPS,
    );
    // Draws the frame as it stands and writes it to `path`.
    let mut snap = |shell: &mut Shell, path: &str| {
        shell.draw();
        let uploads = shell.assets_mut().atlas.take_uploads();
        renderer.upload(&gpu, &uploads);
        let camera = shell.camera();
        let image = render_offscreen(
            &gpu,
            &mut renderer,
            w as u32,
            h as u32,
            [0.0; 4],
            &camera,
            shell.list(),
        );
        std::fs::write(path, image.to_png()).expect("write png");
    };
    let mut i = 6;
    while i + 1 < args.len() {
        if args[i] == "press" {
            let mut left = 500.0;
            while left > 0.0 {
                shell.frame(frame);
                left -= frame;
            }
            let (x, y) = shell.menu_rect(&args[i + 1]).expect("a menu part").center();
            shell.mouse_move([x, y]);
            shell.mouse_down([x, y], MouseButton::Left);
            shell.mouse_up([x, y], MouseButton::Left);
            shell.mouse_move([w - 2.0, h - 2.0]);
            i += 2;
            continue;
        }
        // `dialog N`: the open dialog's button N (after a timed button's
        // second); `ppress NAME`: a part of the puzzle menu; `spress NAME`:
        // a part of the settings; `sopt N`: an open chooser's option N;
        // `type TEXT`;
        // `wait MS`.
        if matches!(
            args[i].as_str(),
            "dialog" | "ppress" | "spress" | "sopt" | "type" | "wait"
        ) {
            let wait = match args[i].as_str() {
                "dialog" => 1100.0,
                "wait" => args[i + 1].parse().expect("ms"),
                _ => 500.0,
            };
            let mut left = wait;
            while left > 0.0 {
                shell.frame(frame);
                left -= frame;
            }
            let r = match args[i].as_str() {
                "dialog" => shell.dialog_rect(args[i + 1].parse().expect("an index"), false),
                "ppress" => shell.puzzle_menu_rect(&args[i + 1]),
                "spress" => shell.settings_rect(&args[i + 1]),
                "sopt" => shell.settings_option(args[i + 1].parse().expect("an index")),
                "type" => {
                    shell.text_input(&args[i + 1]);
                    None
                }
                _ => None,
            };
            if let Some(r) = r {
                let (x, y) = r.center();
                shell.mouse_move([x, y]);
                shell.mouse_down([x, y], MouseButton::Left);
                shell.mouse_up([x, y], MouseButton::Left);
            } else if matches!(args[i].as_str(), "dialog" | "ppress" | "spress" | "sopt") {
                panic!("no {} {}", args[i], args[i + 1]);
            }
            i += 2;
            continue;
        }
        // `request settings`: the game's pause menu settings button (the
        // settings float over the game).
        if args[i] == "request" {
            let mut left = 500.0;
            while left > 0.0 {
                shell.frame(frame);
                left -= frame;
            }
            if let Screen::Game(g) = &mut shell.screen {
                g.request = match args[i + 1].as_str() {
                    "settings" => Some(shapez_app::game::StateRequest::Settings),
                    "keybindings" => Some(shapez_app::game::StateRequest::Keybindings),
                    other => panic!("can't request {other}"),
                };
            } else {
                panic!("not in the game");
            }
            i += 2;
            continue;
        }
        // `snap PATH`: writes the frame as it stands; `run MS`: runs frames
        // without drawing; `down X Y` / `up X Y`: one half of a click.
        if args[i] == "snap" {
            snap(&mut shell, &args[i + 1]);
            i += 2;
            continue;
        }
        if args[i] == "run" {
            let mut left: f64 = args[i + 1].parse().expect("ms");
            while left > 0.0 {
                shell.frame(frame.min(left));
                left -= frame;
            }
            i += 2;
            continue;
        }
        if args[i] == "scroll" {
            let mut left = 600.0;
            while left > 0.0 {
                shell.frame(frame);
                left -= frame;
            }
            shell.textual_scroll(args[i + 1].parse().expect("a y"));
            i += 2;
            continue;
        }
        let (x, y) = (args[i + 1].parse().unwrap(), args[i + 2].parse().unwrap());
        match args[i].as_str() {
            "move" => shell.mouse_move([x, y]),
            "down" => {
                shell.mouse_move([x, y]);
                shell.mouse_down([x, y], MouseButton::Left);
            }
            "up" => {
                shell.mouse_move([x, y]);
                shell.mouse_up([x, y], MouseButton::Left);
            }
            "click" => {
                shell.mouse_move([x, y]);
                shell.mouse_down([x, y], MouseButton::Left);
                shell.mouse_up([x, y], MouseButton::Left);
            }
            other => panic!("can't read {other}"),
        }
        i += 3;
    }
    let mut left = ms;
    while left > 0.0 {
        shell.frame(frame.min(left));
        left -= frame;
    }
    snap(&mut shell, &args[2]);
    let camera = shell.camera();
    println!("state {}", shell.state_name());
    if let Screen::Menu(menu) = &shell.screen {
        let mut list = DrawList::default();
        let mut assets = Assets::load_default().expect("assets");
        let canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
        for name in [
            "main", "import", "new_game", "mods", "settings", "exit", "puzzle", "resume:0",
            "delete:0",
        ] {
            if let Some(r) = menu.rect_of(&canvas, name) {
                println!("{name:10} [{:.1}, {:.1}, {:.1}, {:.1}]", r.x, r.y, r.w, r.h);
            }
        }
    }
}
