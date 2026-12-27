//! The pause menu's blurred backdrop: while the paused game under it stays
//! the same, later frames draw it from a kept copy. They must be the same
//! pixels as blurring the scene afresh; a few sprites moving under it are
//! blurred again only around them, and a moved camera blurs afresh.

use shapez_app::game::Game;
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};
use shapez_render::image::Image;

const W: u32 = 640;
const H: u32 = 360;

/// The next frame through `renderer`; the atlas's changes go to `other`
/// too, so both draw from the same atlas.
fn shot(
    gpu: &Gpu,
    renderer: &mut SpriteRenderer,
    other: &SpriteRenderer,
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
        shot(&gpu, &mut kept, &fresh, &mut game);
    }
    let now = game.realtime;
    game.settings_menu.show(&game.world, now);
    // Let the menu's fade-in finish: after that the frames repeat.
    for _ in 0..90 {
        game.frame(1000.0 / 60.0);
    }
    shot(&gpu, &mut kept, &fresh, &mut game);
    // The first two frames blur afresh (the second fills the copy); the
    // rest come from it. Each must match a renderer that never keeps one.
    for i in 0..4 {
        let a = shot(&gpu, &mut kept, &fresh, &mut game);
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
        let a = shot(&gpu, &mut kept, &fresh, &mut game);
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
    let before = shot(&gpu, &mut kept, &fresh, &mut game);
    game.camera.center[0] += 64.0;
    let after = shot(&gpu, &mut kept, &fresh, &mut game);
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
