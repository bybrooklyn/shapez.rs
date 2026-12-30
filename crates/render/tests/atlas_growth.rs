//! The atlas's texture starts at half its height and grows when something
//! is packed below that: what was drawn before must stay, and what is drawn
//! after must come from the right place.

use shapez_render::atlas::Atlas;
use shapez_render::camera::Camera;
use shapez_render::draw::{DrawList, Rgba, Space};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};
use shapez_render::image::Image;

const SIZE: u32 = 4096;

#[test]
fn sprites_keep_their_pixels_when_the_texture_grows() {
    let gpu = Gpu::headless().expect("a GPU (or a software one)");
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = SpriteRenderer::new(&gpu, format, SIZE, 4);
    let mut atlas = Atlas::new(SIZE, 4);
    // Stripes, so a sprite read from the wrong rows shows.
    let striped = |a: [u8; 4], b: [u8; 4]| {
        let mut image = Image::filled(32, 32, a);
        for y in (0..32).step_by(4) {
            for x in 0..32 {
                let at = ((y * 32 + x) * 4) as usize;
                image.data[at..at + 4].copy_from_slice(&b);
            }
        }
        image
    };
    let first = striped([255, 0, 0, 255], [0, 0, 255, 255]);
    let second = striped([0, 255, 0, 255], [255, 255, 0, 255]);
    let camera = Camera {
        center: [0.0, 0.0],
        zoom: 1.0,
        viewport: [64.0, 32.0],
    };
    let mut draw = |atlas: &mut Atlas, sprites: &[&str]| {
        renderer.upload(&gpu, &atlas.take_uploads());
        let mut list = DrawList::default();
        for (i, key) in sprites.iter().enumerate() {
            let region = atlas.get(key).expect("packed");
            list.sprite(
                Space::Screen,
                &region,
                shapez_render::draw::Rect::new(32.0 * i as f32, 0.0, 32.0, 32.0),
                Rgba::WHITE,
            );
        }
        let clear = [0.0, 0.0, 0.0, 1.0];
        render_offscreen(&gpu, &mut renderer, 64, 32, clear, &camera, &list)
    };
    let half = |image: &Image, right: u32| {
        let mut out = Image::new(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                let at = ((y * 32 + x) * 4) as usize;
                out.data[at..at + 4].copy_from_slice(&image.pixel(x + 32 * right, y));
            }
        }
        out
    };
    atlas.insert("first", &first).expect("room");
    let before = draw(&mut atlas, &["first"]);
    assert!(half(&before, 0) == first);
    // Past the first height of the texture.
    atlas.insert("row", &Image::new(4000, 32)).expect("room");
    atlas.insert("filler", &Image::new(64, 2600)).expect("room");
    atlas.insert("second", &second).expect("room");
    assert!(atlas.get("second").unwrap().y > SIZE / 2);
    let after = draw(&mut atlas, &["first", "second"]);
    assert!(half(&after, 0) == first, "drawn before the growth");
    assert!(half(&after, 1) == second, "drawn after it");
}

/// Near the end of its rows the texture's next, taller one is filled a band
/// a frame; sprites packed meanwhile must reach it too.
#[test]
fn sprites_keep_their_pixels_when_the_texture_grows_over_frames() {
    let gpu = Gpu::headless().expect("a GPU (or a software one)");
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = SpriteRenderer::new(&gpu, format, SIZE, 4);
    let mut atlas = Atlas::new(SIZE, 4);
    let striped = |a: [u8; 4], b: [u8; 4]| {
        let mut image = Image::filled(32, 32, a);
        for y in (0..32).step_by(4) {
            for x in 0..32 {
                let at = ((y * 32 + x) * 4) as usize;
                image.data[at..at + 4].copy_from_slice(&b);
            }
        }
        image
    };
    let first = striped([255, 0, 0, 255], [0, 0, 255, 255]);
    let mid = striped([0, 255, 255, 255], [255, 0, 255, 255]);
    let last = striped([0, 255, 0, 255], [255, 255, 0, 255]);
    let camera = Camera {
        center: [0.0, 0.0],
        zoom: 1.0,
        viewport: [96.0, 32.0],
    };
    let mut draw = |atlas: &mut Atlas, sprites: &[&str]| {
        renderer.upload(&gpu, &atlas.take_uploads());
        let mut list = DrawList::default();
        for (i, key) in sprites.iter().enumerate() {
            let region = atlas.get(key).expect("packed");
            list.sprite(
                Space::Screen,
                &region,
                shapez_render::draw::Rect::new(32.0 * i as f32, 0.0, 32.0, 32.0),
                Rgba::WHITE,
            );
        }
        let clear = [0.0, 0.0, 0.0, 1.0];
        render_offscreen(&gpu, &mut renderer, 96, 32, clear, &camera, &list)
    };
    let third = |image: &Image, n: u32| {
        let mut out = Image::new(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                let at = ((y * 32 + x) * 4) as usize;
                out.data[at..at + 4].copy_from_slice(&image.pixel(x + 32 * n, y));
            }
        }
        out
    };
    atlas.insert("first", &first).expect("room");
    draw(&mut atlas, &["first"]);
    // Past seven eighths of the first height: the growth starts.
    atlas.insert("filler", &Image::new(64, 1800)).expect("room");
    draw(&mut atlas, &["first"]);
    // Packed while the rows are copied over, still within the first height.
    atlas.insert("mid", &mid).expect("room");
    assert!(atlas.get("mid").unwrap().y < SIZE / 2);
    let during = draw(&mut atlas, &["first", "mid"]);
    assert!(third(&during, 0) == first && third(&during, 1) == mid);
    for _ in 0..8 {
        draw(&mut atlas, &["first", "mid"]);
    }
    // Reaching below the first height, once the taller texture is in use.
    atlas.insert("row", &Image::new(4000, 200)).expect("room");
    atlas.insert("last", &last).expect("room");
    let row = atlas.get("row").unwrap();
    assert!(row.y + row.h > SIZE / 2);
    let after = draw(&mut atlas, &["first", "mid", "last"]);
    assert!(third(&after, 0) == first, "packed before the growth");
    assert!(third(&after, 1) == mid, "packed during it");
    assert!(third(&after, 2) == last, "packed after it");
}
