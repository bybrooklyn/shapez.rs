//! What a frosted menu costs to draw: renders the same frame with and
//! without the shop open (its blur over the whole frame) and with the
//! settings page's wider frost, many times each, and prints the medians.
//!
//!   blur_bench [RUNS] [WIDTH HEIGHT]
//!
//! The frames are read back (`render_offscreen`), so each time holds that
//! copy too; the differences between the rows are the blurs.

use std::time::Instant;

use shapez_app::game::Game;
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::draw::Rect;
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let runs: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(60);
    let w: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1280);
    let h: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(720);
    let gpu = Gpu::headless().expect("gpu");
    let assets = Assets::load_default().expect("assets");
    let mut renderer = SpriteRenderer::new(
        &gpu,
        wgpu::TextureFormat::Rgba8Unorm,
        ATLAS_SIZE,
        ATLAS_MIPS,
    );
    // The same frame is drawn again and again here: time the blur itself,
    // not the copy kept of a repeated one.
    renderer.keep_backdrops = false;
    let mut game = Game::new_game(1234, assets, [w as f32, h as f32], 1.0);
    for _ in 0..120 {
        game.frame(1000.0 / 60.0);
        game.draw();
    }
    let mut time = |game: &mut Game, frost: bool, no_blur: bool| {
        game.draw();
        if no_blur {
            game.list.backdrop_blurs.clear();
        }
        if frost {
            game.list
                .backdrop_blur(Rect::new(0.0, 0.0, w as f32, h as f32), 19.2);
        }
        renderer.upload(&gpu, &game.assets.atlas.take_uploads());
        let camera = game.camera;
        let mut t: Vec<f64> = (0..runs + 5)
            .map(|_| {
                let t0 = Instant::now();
                render_offscreen(
                    &gpu,
                    &mut renderer,
                    w,
                    h,
                    [0.0, 0.0, 0.0, 1.0],
                    &camera,
                    &game.list,
                );
                t0.elapsed().as_secs_f64() * 1000.0
            })
            .skip(5)
            .collect();
        t.sort_by(f64::total_cmp);
        (t[t.len() / 2], t[0])
    };
    let plain = time(&mut game, false, false);
    game.hud.open_shop();
    for _ in 0..60 {
        game.frame(1000.0 / 60.0);
    }
    let shop = time(&mut game, false, false);
    let shop_sharp = time(&mut game, false, true);
    game.hud.close_shop();
    for _ in 0..60 {
        game.frame(1000.0 / 60.0);
    }
    let frost = time(&mut game, true, false);
    for (name, (median, min)) in [
        ("plain", plain),
        ("shop", shop),
        ("shop without its blur", shop_sharp),
        ("plain with the frost", frost),
    ] {
        println!("{name:22}: median {median:6.2} ms, min {min:6.2} ms");
    }
}
