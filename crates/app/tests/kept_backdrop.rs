//! The pause menu's blurred backdrop: while the paused game under it stays
//! the same, later frames draw it from a kept copy. They must be the same
//! pixels as blurring the scene afresh; a few sprites moving under it are
//! blurred again only around them, and a moved camera blurs afresh.

use shapez_app::game::Game;
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::draw::NEAREST;
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};
use shapez_render::image::Image;

const W: u32 = 640;
const H: u32 = 360;

/// The next frame through `renderer`; the atlas's changes go to `other`
/// too, so both draw from the same atlas.
fn shot(
    gpu: &Gpu,
    renderer: &mut SpriteRenderer,
    other: &mut SpriteRenderer,
    game: &mut Game,
) -> Image {
    game.frame(1000.0 / 60.0);
    game.draw();
    let uploads = game.assets.atlas.take_uploads();
    renderer.upload(gpu, &uploads);
    other.upload(gpu, &uploads);
    let camera = game.camera;
    render_offscreen(
        gpu,
        renderer,
        W,
        H,
        [0.0, 0.0, 0.0, 1.0],
        &camera,
        &game.list,
    )
}

#[test]
fn the_pause_menu_backdrop_is_kept_while_the_game_under_it_is_still() {
    let gpu = Gpu::headless().expect("a GPU (or a software one)");
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut kept = SpriteRenderer::new(&gpu, format, ATLAS_SIZE, ATLAS_MIPS);
    let mut fresh = SpriteRenderer::new(&gpu, format, ATLAS_SIZE, ATLAS_MIPS);
    fresh.keep_backdrops = false;
    let assets = Assets::load_default().expect("assets");
    let mut game = Game::new_game(1234, assets, [W as f32, H as f32], 1.0);
    for _ in 0..30 {
        shot(&gpu, &mut kept, &mut fresh, &mut game);
    }
    let now = game.realtime;
    game.settings_menu.show(&game.world, now);
    // Let the menu's fade-in finish: after that the frames repeat.
    for _ in 0..90 {
        game.frame(1000.0 / 60.0);
    }
    shot(&gpu, &mut kept, &mut fresh, &mut game);
    // The first two frames blur afresh (the second fills the copy); the
    // rest come from it. Each must match a renderer that never keeps one.
    for i in 0..4 {
        let a = shot(&gpu, &mut kept, &mut fresh, &mut game);
        let b = render_offscreen(
            &gpu,
            &mut fresh,
            W,
            H,
            [0.0, 0.0, 0.0, 1.0],
            &game.camera,
            &game.list,
        );
        assert!(a.data == b.data, "frame {i} differs from a fresh blur");
    }
    // Over a new game the tutorial's arrow bobs under the menu: patched
    // around it, never blurred whole again.
    for i in 0..20 {
        let a = shot(&gpu, &mut kept, &mut fresh, &mut game);
        let b = render_offscreen(
            &gpu,
            &mut fresh,
            W,
            H,
            [0.0, 0.0, 0.0, 1.0],
            &game.camera,
            &game.list,
        );
        assert!(
            a.data == b.data,
            "frame {} differs from a fresh blur",
            i + 4
        );
    }
    let [_, patched, reused] = kept.backdrop_counts;
    assert!(
        patched + reused >= 20,
        "kept copy used: {:?}",
        kept.backdrop_counts
    );
    // The camera moves under the menu: the copy must not be reused.
    let before = shot(&gpu, &mut kept, &mut fresh, &mut game);
    game.camera.center[0] += 64.0;
    let after = shot(&gpu, &mut kept, &mut fresh, &mut game);
    let b = render_offscreen(
        &gpu,
        &mut fresh,
        W,
        H,
        [0.0, 0.0, 0.0, 1.0],
        &game.camera,
        &game.list,
    );
    assert!(after.data == b.data, "the moved frame matches a fresh blur");
    assert!(
        after.data != before.data,
        "moving the camera changes the frame"
    );
}

/// Under a dialog's opaque sheet nothing is blurred, as nothing of it
/// shows: every pixel must be as if it were.
#[test]
fn the_blur_left_out_under_a_dialog_never_shows() {
    let gpu = Gpu::headless().expect("a GPU (or a software one)");
    let format = wgpu::TextureFormat::Rgba8Unorm;
    // The menus' blur (5 CSS pixels) runs at full size on the first and at
    // half on the others.
    for (w, h, scale) in [(640u32, 360u32, 0.75), (1280, 720, 1.0), (1500, 1100, 1.5)] {
        let mut renderer = SpriteRenderer::new(&gpu, format, ATLAS_SIZE, ATLAS_MIPS);
        let assets = Assets::load_default().expect("assets");
        let screen = [w as f32 / scale, h as f32 / scale];
        let mut game = Game::new_game(1234, assets, screen, scale);
        for i in 0..90 {
            if i == 20 {
                game.hud.open_shop();
            }
            game.frame(1000.0 / 60.0);
            game.draw();
        }
        renderer.upload(&gpu, &game.assets.atlas.take_uploads());
        let camera = game.camera;
        let mut shot = |list: &_| {
            // As under a running game: a new frame, not a kept one.
            renderer.keep_backdrops = false;
            render_offscreen(
                &gpu,
                &mut renderer,
                w,
                h,
                [0.0, 0.0, 0.0, 1.0],
                &camera,
                list,
            )
        };
        let fast = shot(&game.list);
        // A sheet that asks for the nearest texel looks the same but isn't
        // taken for one, so everything is blurred.
        let white = game.list.white.expect("the atlas's white pixels").uv;
        let at = game.list.backdrop_blurs[0].at;
        let mut whole = game.list.clone();
        let mut sheets = 0;
        for inst in &mut whole.instances[at..] {
            let area = 4.0 * inst.half_size[0] * inst.half_size[1];
            if inst.uv == white && inst.color[3] == 1.0 && area * 8.0 >= screen[0] * screen[1] {
                inst.flags |= NEAREST;
                sheets += 1;
            }
        }
        assert!(sheets > 0, "{w}x{h}: the shop's sheet is one opaque box");
        assert!(
            fast.data == shot(&whole).data,
            "{w}x{h} differs from a whole blur"
        );
    }
}
