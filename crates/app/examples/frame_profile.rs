//! Times the game's frames on the CPU (no GPU) through a scripted camera
//! run: zooming all the way out to the map overview one wheel step at a
//! time, panning across it, then zooming back in. Prints each frame's
//! `frame()` and `draw()` time, the atlas uploads it queued and whether
//! the atlas had to drop its dynamic entries, then a summary.
//!
//!   frame_profile [SAVES_DIR] [--gpu]
//!
//! Without SAVES_DIR it plays a fresh game. With --gpu each frame is also
//! rendered offscreen (uploads included), which on a software GPU mostly
//! times the software GPU.

use std::path::PathBuf;
use std::time::Instant;

use shapez_app::game::Game;
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};

const FRAME: f64 = 1000.0 / 60.0;
const VIEW: [f32; 2] = [1280.0, 720.0];

struct Sample {
    phase: &'static str,
    zoom: f32,
    frame_ms: f64,
    draw_ms: f64,
    gpu_ms: f64,
    /// Of `gpu_ms`, handing the atlas changes to the GPU.
    upload_ms: f64,
    uploads: usize,
    upload_bytes: usize,
    reset: bool,
    /// Pixels the sprites cover, in screens (overdraw: what a software or
    /// weak GPU pays for), and how many sprites.
    cover: f64,
    sprites: usize,
}

/// The screen area the list's sprites cover, in whole screens (each
/// sprite's rectangle cut to the screen; rotation ignored).
fn coverage(list: &shapez_render::draw::DrawList, zoom: f32) -> f64 {
    let mut px = 0.0f64;
    for inst in &list.instances {
        let scale = if inst.flags & 1 == 0 { zoom } else { 1.0 };
        let w = (2.0 * inst.half_size[0] * scale).min(VIEW[0]);
        let h = (2.0 * inst.half_size[1] * scale).min(VIEW[1]);
        px += (w.max(0.0) * h.max(0.0)) as f64;
    }
    px / (VIEW[0] * VIEW[1]) as f64
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let use_gpu = args.iter().any(|a| a == "--gpu");
    let dir = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let d = std::env::temp_dir().join(format!("shapez-profile-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            d
        });
    let assets = Assets::load_default().expect("assets");
    let mut game = Game::open_latest(dir, assets, VIEW, 1.0, 1234).expect("open");
    let mut gpu = use_gpu.then(|| {
        let gpu = Gpu::headless().expect("gpu");
        let renderer = SpriteRenderer::new(
            &gpu,
            wgpu::TextureFormat::Rgba8Unorm,
            ATLAS_SIZE,
            ATLAS_MIPS,
        );
        (gpu, renderer)
    });
    // `PROFILE_FACTORY=SIDE`: the camera run goes over `shapez --bench`'s
    // factory of SIDE x SIDE belt loops (30: 29,100 buildings), items
    // moving, instead of an empty map.
    if let Some(side) = std::env::var("PROFILE_FACTORY")
        .ok()
        .and_then(|s| s.parse::<i32>().ok())
    {
        let t = std::time::Instant::now();
        for op in shapez_sim::bench::build(side) {
            shapez_sim::bench::apply(&mut game.world, &op);
        }
        println!(
            "factory {side}: {} buildings, built in {:.0} ms",
            game.world.entities.len(),
            t.elapsed().as_secs_f64() * 1000.0
        );
        game.camera.center = [0.0, 0.0];
    }
    // Warm up: the first frames load and seal things (and, with --gpu,
    // upload the atlas and make the render target, as the window's first
    // frames do).
    for _ in 0..10 {
        game.frame(FRAME);
        game.draw();
        let uploads = game.assets.atlas.take_uploads();
        if let Some((gpu, renderer)) = &mut gpu {
            renderer.upload(gpu, &uploads);
            let camera = game.camera;
            let _ = render_offscreen(
                gpu,
                renderer,
                VIEW[0] as u32,
                VIEW[1] as u32,
                [0.0, 0.0, 0.0, 1.0],
                &camera,
                &game.list,
            );
        }
    }
    game.mouse_move([VIEW[0] / 2.0, VIEW[1] / 2.0]);

    let mut samples = Vec::new();
    // The frosted settings page's blur over the frame (the "frost" phase).
    let frost = std::cell::Cell::new(false);
    let max_fill = std::cell::Cell::new(0.0f32);
    let mut step = |game: &mut Game, phase: &'static str, samples: &mut Vec<Sample>| {
        let generation = game.assets.atlas.generation;
        let t0 = Instant::now();
        game.frame(FRAME);
        let t1 = Instant::now();
        game.draw();
        if frost.get() {
            // FROST_BLUR_REM (1.2) at about 16 px to the rem.
            let full = shapez_render::draw::Rect::new(0.0, 0.0, VIEW[0], VIEW[1]);
            game.list.backdrop_blur(full, 19.2);
        }
        let t2 = Instant::now();
        let uploads = game.assets.atlas.take_uploads();
        let upload_bytes = uploads
            .iter()
            .map(|u| u.levels.iter().map(|l| l.data.len()).sum::<usize>())
            .sum();
        let mut gpu_ms = 0.0;
        let mut upload_ms = 0.0;
        if let Some((gpu, renderer)) = &mut gpu {
            let t3 = Instant::now();
            renderer.upload(gpu, &uploads);
            upload_ms = t3.elapsed().as_secs_f64() * 1000.0;
            let camera = game.camera;
            let _ = render_offscreen(
                gpu,
                renderer,
                VIEW[0] as u32,
                VIEW[1] as u32,
                [0.0, 0.0, 0.0, 1.0],
                &camera,
                &game.list,
            );
            gpu_ms = t3.elapsed().as_secs_f64() * 1000.0;
        }
        samples.push(Sample {
            phase,
            zoom: game.camera.zoom,
            frame_ms: (t1 - t0).as_secs_f64() * 1000.0,
            draw_ms: (t2 - t1).as_secs_f64() * 1000.0,
            gpu_ms,
            upload_ms,
            uploads: uploads.len(),
            upload_bytes,
            reset: game.assets.atlas.generation != generation,
            cover: coverage(&game.list, game.camera.zoom),
            sprites: game.list.instances.len(),
        });
        max_fill.set(max_fill.get().max(game.assets.atlas.fill()));
    };

    // Zoom out: a wheel step every 3 frames until the zoom stops changing.
    let mut last = f32::MAX;
    while (game.camera.zoom - last).abs() > 1e-4 {
        last = game.camera.zoom;
        game.wheel(100.0);
        for _ in 0..3 {
            step(&mut game, "zoom out", &mut samples);
        }
    }
    for _ in 0..60 {
        step(&mut game, "settle", &mut samples);
    }
    // Pan across the overview with WASD-like drags of the camera.
    for i in 0..240 {
        let dx = if i < 120 { 60.0 } else { -60.0 };
        game.camera.center[0] += dx / game.camera.zoom * 0.2;
        game.camera.center[1] += 25.0 / game.camera.zoom * 0.2;
        step(&mut game, "pan", &mut samples);
    }
    // Back in.
    let mut last = f32::MIN;
    while (game.camera.zoom - last).abs() > 1e-4 {
        last = game.camera.zoom;
        game.wheel(-100.0);
        for _ in 0..3 {
            step(&mut game, "zoom in", &mut samples);
        }
    }

    // The pause menu over the factory (its backdrop blur), then the shop.
    let now = game.realtime;
    game.settings_menu.show(&game.world, now);
    for _ in 0..60 {
        step(&mut game, "pause", &mut samples);
    }
    game.settings_menu.close();
    for _ in 0..30 {
        step(&mut game, "pause", &mut samples);
    }
    game.hud.open_shop();
    for _ in 0..60 {
        step(&mut game, "shop", &mut samples);
    }
    game.hud.close_shop();
    frost.set(true);
    for _ in 0..60 {
        step(&mut game, "frost", &mut samples);
    }
    frost.set(false);

    // What one raw mouse move costs (a 1000 Hz mouse sends ~16 a frame).
    let t = Instant::now();
    for i in 0..1000 {
        game.mouse_move([200.0 + (i % 800) as f32, 300.0 + (i % 200) as f32]);
    }
    println!(
        "atlas: at most {:.0}% of its height used",
        max_fill.get() * 100.0
    );
    println!("mouse_move: {:.4} ms each", t.elapsed().as_secs_f64());
    let mut list_len = 0;
    for _ in 0..3 {
        list_len = game.draw().len();
    }
    println!(
        "draw list at zoom {:.2}: {list_len} sprites",
        game.camera.zoom
    );

    // A save (the autosave runs one inside a frame every two minutes), then
    // one with a 160 x 120 field of belts placed.
    // Three, each after the last one's file is written (autosaves are two
    // minutes apart): the first is cold (fresh allocations).
    let mut saves = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        game.save().expect("save");
        saves.push(format!("{:.1}", t.elapsed().as_secs_f64() * 1000.0));
        game.flush_saves().expect("flush");
        for _ in 0..30 {
            game.frame(FRAME);
            game.draw();
        }
    }
    println!("save: {} ms", saves.join(" / "));
    if std::env::var_os("PROFILE_BIG").is_some() {
        use shapez_sim::building::{MetaBuilding, Variant};
        use shapez_sim::{Rotation, TileVec};
        let mut placed = 0;
        for x in 10..170 {
            for y in -60..60 {
                if game
                    .world
                    .place_building_like_player(
                        MetaBuilding::Belt,
                        TileVec::new(x, y),
                        Rotation::R90,
                        Variant::Default,
                    )
                    .is_some()
                {
                    placed += 1;
                }
            }
        }
        for _ in 0..5 {
            game.frame(FRAME);
            game.draw();
        }
        let t = Instant::now();
        game.save().expect("save");
        println!(
            "save with {placed} belts: {:.1} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );
        let t = Instant::now();
        game.frame(FRAME);
        println!(
            "a frame with them: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );
    }

    // What every --gpu frame costs whatever it shows: an empty frame
    // rendered and read back.
    if let Some((gpu, renderer)) = &mut gpu {
        let empty = shapez_render::draw::DrawList::default();
        let mut t: Vec<f64> = (0..20)
            .map(|_| {
                let t0 = Instant::now();
                let _ = render_offscreen(
                    gpu,
                    renderer,
                    VIEW[0] as u32,
                    VIEW[1] as u32,
                    [0.0, 0.0, 0.0, 1.0],
                    &game.camera,
                    &empty,
                );
                t0.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        t.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("empty frame rendered and read back: {:.2} ms", t[10]);
    }
    let verbose = std::env::var_os("PROFILE_VERBOSE").is_some();
    if verbose {
        println!("phase     zoom   frame   draw    gpu  uploads  KB  sprites cover reset");
        for s in &samples {
            println!(
                "{:9} {:5.3} {:6.2} {:6.2} {:6.2} {:4} {:7.0} {:6} {:5.2} {}",
                s.phase,
                s.zoom,
                s.frame_ms,
                s.draw_ms,
                s.gpu_ms,
                s.uploads,
                s.upload_bytes as f64 / 1024.0,
                s.sprites,
                s.cover,
                if s.reset { "RESET" } else { "" }
            );
        }
    }
    for phase in [
        "zoom out", "settle", "pan", "zoom in", "pause", "shop", "frost",
    ] {
        let mut t: Vec<f64> = samples
            .iter()
            .filter(|s| s.phase == phase)
            .map(|s| s.frame_ms + s.draw_ms + s.gpu_ms)
            .collect();
        if t.is_empty() {
            continue;
        }
        t.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = t.len();
        let over = t.iter().filter(|&&x| x > 16.7).count();
        let resets = samples
            .iter()
            .filter(|s| s.phase == phase && s.reset)
            .count();
        let kb: usize = samples
            .iter()
            .filter(|s| s.phase == phase)
            .map(|s| s.upload_bytes)
            .sum();
        let mut up: Vec<f64> = samples
            .iter()
            .filter(|s| s.phase == phase)
            .map(|s| s.upload_ms)
            .collect();
        up.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut cover: Vec<f64> = samples
            .iter()
            .filter(|s| s.phase == phase)
            .map(|s| s.cover)
            .collect();
        cover.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "{phase:9}: {n:4} frames, median {:6.2} ms, p95 {:6.2}, max {:6.2}, over 16.7 ms: {over}, atlas resets: {resets}, uploads {:.1} MB ({:.2} ms median), sprites cover {:.1} screens",
            t[n / 2],
            t[n * 95 / 100],
            t[n - 1],
            kb as f64 / 1048576.0,
            up[n / 2],
            cover[n / 2]
        );
    }
}
