//! Renders the settings screen offscreen, for comparing with upstream's
//! (`tools/parity/upstream_shot.mjs` with `MAIN_MENU=1` and a click on the
//! settings button).
//!
//!   settings_shot SAVES_DIR OUT.png [CATEGORY [W H]] [click NAME]... [move NAME]
//!
//! Opens the main menu, clicks its settings button, picks category
//! `CATEGORY` (0 general .. 3 advanced), then clicks or hovers the named
//! parts (`value:<i>`, `option:<i>`, `category:<i>`, ...) and prints the
//! boxes of the cards as JSON. `click keybindings` (or `mods`, `about`)
//! opens a textual state, whose parts are `back`, `reset`, `edit:<id>`
//! and `resetOne:<id>`; `key <keyCode>` presses a key and `scroll <y>`
//! scrolls its box.

use std::path::PathBuf;

use shapez_app::input::{Key, MouseButton};
use shapez_app::shell::{Screen, Shell};
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};

fn run(shell: &mut Shell, ms: f64) {
    let frame = 1000.0 / 60.0;
    let mut left = ms;
    while left > 0.0 {
        shell.frame(frame);
        left -= frame;
    }
}

fn rect(shell: &mut Shell, name: &str) -> [f32; 2] {
    let r = match name.split_once(':') {
        Some(("option", i)) => shell.settings_option(i.parse().unwrap()),
        _ if shell.state_name() == "settings" => shell.settings_rect(name),
        _ => shell.textual_rect(name),
    }
    .unwrap_or_else(|| panic!("no {name}"));
    let (x, y) = r.center();
    [x, y]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: settings_shot SAVES_DIR OUT.png [CATEGORY [W H]] [click NAME]...");
        std::process::exit(2);
    }
    let category: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
    let w: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1280.0);
    let h: f32 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(720.0);
    let assets = Assets::load_default().expect("assets");
    let mut shell =
        Shell::menu(PathBuf::from(&args[1]), assets, [w, h], 1.0, 1234).expect("open saves");
    run(&mut shell, 500.0);
    let (x, y) = shell
        .menu_rect("settings")
        .expect("settings button")
        .center();
    shell.mouse_move([x, y]);
    shell.mouse_down([x, y], MouseButton::Left);
    shell.mouse_up([x, y], MouseButton::Left);
    run(&mut shell, 600.0);
    if let Screen::Settings(st) = &mut shell.screen {
        st.set_category(category);
    }
    // Park the pointer off every control.
    shell.mouse_move([w - 2.0, h - 2.0]);
    let mut i = 6;
    while i + 1 < args.len() {
        match args[i].as_str() {
            "key" => {
                shell.key_down(Key::from_code(args[i + 1].parse().expect("a key code")));
                run(&mut shell, 600.0);
                i += 2;
                continue;
            }
            "scroll" => {
                shell.textual_scroll(args[i + 1].parse().expect("a y"));
                i += 2;
                continue;
            }
            _ => {}
        }
        let p = rect(&mut shell, &args[i + 1]);
        match args[i].as_str() {
            "move" => shell.mouse_move(p),
            "click" => {
                shell.mouse_move(p);
                shell.mouse_down(p, MouseButton::Left);
                shell.mouse_up(p, MouseButton::Left);
                shell.mouse_move([w - 2.0, h - 2.0]);
            }
            other => panic!("can't read {other}"),
        }
        run(&mut shell, 600.0);
        i += 2;
    }
    run(&mut shell, 600.0);
    let gpu = Gpu::headless().expect("gpu");
    let mut renderer = SpriteRenderer::new(
        &gpu,
        wgpu::TextureFormat::Rgba8Unorm,
        ATLAS_SIZE,
        ATLAS_MIPS,
    );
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
    std::fs::write(&args[2], image.to_png()).expect("write png");
    println!("state {}", shell.state_name());
    let mut out = Vec::new();
    for name in ["back", "category:0", "about", "privacy"]
        .into_iter()
        .map(String::from)
        .chain((0..14).flat_map(|i| [format!("card:{i}"), format!("value:{i}")]))
    {
        if let Some(r) = shell.settings_rect(&name) {
            out.push(format!(
                "\"{name}\": [{:.2}, {:.2}, {:.2}, {:.2}]",
                r.x, r.y, r.w, r.h
            ));
        }
    }
    println!("{{{}}}", out.join(", "));
}
