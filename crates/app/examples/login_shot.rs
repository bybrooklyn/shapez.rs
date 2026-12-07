//! Renders the puzzle login's token form offscreen.
//!
//!   login_shot SAVES_DIR OUT.png
use std::path::PathBuf;

use shapez_app::input::MouseButton;
use shapez_app::shell::Shell;
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};

fn run(shell: &mut Shell, ms: f64) {
    let mut left = ms;
    while left > 0.0 {
        shell.frame(16.0);
        left -= 16.0;
    }
}

fn press(shell: &mut Shell, p: (f32, f32)) {
    shell.mouse_move([p.0, p.1]);
    shell.mouse_down([p.0, p.1], MouseButton::Left);
    shell.mouse_up([p.0, p.1], MouseButton::Left);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (w, h) = (1280.0, 720.0);
    let assets = Assets::load_default().expect("assets");
    let mut shell = Shell::menu(PathBuf::from(&args[1]), assets, [w, h], 1.0, 1234).expect("saves");
    run(&mut shell, 500.0);
    let r = shell.menu_rect("puzzle").expect("puzzle button").center();
    press(&mut shell, r);
    run(&mut shell, 1100.0);
    if let Some(b) = shell.dialog_rect(1, false) {
        press(&mut shell, b.center());
    }
    run(&mut shell, 1000.0);
    shell.mouse_move([w - 2.0, h - 2.0]);
    run(&mut shell, 300.0);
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
}
