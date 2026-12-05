//! Builds a small factory next to the hub, runs it for a while and renders
//! it offscreen: `cargo run -p shapez-render --example screenshot -- OUTDIR`.
//! Writes `world.png` (normal zoom), `close.png` (zoomed in) and
//! `overview.png` (the map overview).

use std::path::PathBuf;

use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::camera::Camera;
use shapez_render::canvas::Canvas;
use shapez_render::draw::DrawList;
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen};
use shapez_render::scene::Scene;
use shapez_sim::building::{MetaBuilding, Variant};
use shapez_sim::{Direction, MapResource, Rotation, TileVec, World};

fn main() {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "screenshots".into()),
    );
    std::fs::create_dir_all(&out).expect("create output dir");

    let mut world = World::new_game(1234, 60.0, shapez_sim::Improvements::default());
    build_demo_factory(&mut world);
    // Let it run for a minute of game time.
    for _ in 0..(60 * 60) {
        world.advance(1000.0 / 60.0);
    }
    println!(
        "level {} delivered {} entities {}",
        world.hub_goals.level,
        world.hub_goals.current_goal_delivered(&world.analytics),
        world.entities.len()
    );

    let gpu = Gpu::headless().expect("gpu");
    let mut assets = Assets::load_default().expect("assets");
    let mut renderer = SpriteRenderer::new(
        &gpu,
        wgpu::TextureFormat::Rgba8Unorm,
        ATLAS_SIZE,
        ATLAS_MIPS,
    );
    let (w, h) = (1280u32, 720u32);
    let shots = [
        (
            "world.png",
            [0.0, 64.0],
            Camera::initial_zoom([w as f32, h as f32]),
            1,
        ),
        ("close.png", [-160.0, 0.0], 3.0, 1),
        ("overview.png", [0.0, 0.0], 0.25, 30),
    ];
    for (name, center, zoom, frames) in shots {
        let mut camera = Camera::new([w as f32, h as f32]);
        camera.center = center;
        camera.zoom = zoom;
        let mut scene = Scene::new();
        let mut list = DrawList::default();
        // Run enough frames for the overview fade to settle.
        for _ in 0..frames {
            scene.prepare(&mut world, &camera);
        }
        assets.begin_frame();
        {
            let mut canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
            scene.draw(&mut canvas, &world, 12.34);
        }
        renderer.upload(&gpu, &assets.atlas.take_uploads());
        let image = render_offscreen(&gpu, &mut renderer, w, h, [0.0; 4], &camera, &list);
        std::fs::write(out.join(name), image.to_png()).expect("write png");
        println!("{name}: {} sprites", list.len());
    }
}

/// Finds a shape deposit near the hub, puts a miner on it and runs a belt
/// into the hub; adds a few other buildings around for the screenshot.
fn build_demo_factory(world: &mut World) {
    // Prefer the shape the first goal asks for, so the hub counts up.
    let goal = world.hub_goals.current_goal.definition;
    let mut best = None;
    for x in -24..24 {
        for y in -24..24 {
            if (-4..4).contains(&x) && (-4..4).contains(&y) {
                continue;
            }
            if let Some(MapResource::Shape(shape)) = world.map.lower_layer_content_xy(x, y)
                && shape == goal
            {
                let d = x.abs() + y.abs();
                if best.is_none_or(|(_, _, bd)| d < bd) {
                    best = Some((x, y, d));
                }
            }
        }
    }
    let (mx, my, _) = best.expect("a shape deposit near the hub");
    println!("miner at {mx},{my}");

    // Miners eject towards their rotation: face the hub horizontally first.
    let first = if mx < -2 {
        Direction::Right
    } else if mx > 1 {
        Direction::Left
    } else if my < 0 {
        Direction::Bottom
    } else {
        Direction::Top
    };
    world
        .place_building_like_player(
            MetaBuilding::Miner,
            TileVec::new(mx, my),
            first.to_angle(),
            Variant::Default,
        )
        .expect("place miner");

    // Belt from the tile after the miner to the hub (tiles -2..=1).
    let step = first.to_vector();
    let (mut x, mut y) = (mx + step.x, my + step.y);
    let mut placed = 0;
    loop {
        let dir = if x < -2 {
            Direction::Right
        } else if x > 1 {
            Direction::Left
        } else if y < -2 {
            Direction::Bottom
        } else {
            Direction::Top
        };
        world
            .place_building_like_player(
                MetaBuilding::Belt,
                TileVec::new(x, y),
                dir.to_angle(),
                Variant::Default,
            )
            .expect("place belt");
        placed += 1;
        let v = dir.to_vector();
        x += v.x;
        y += v.y;
        if (-2..=1).contains(&x) && (-2..=1).contains(&y) {
            break;
        }
        assert!(placed < 100, "belt route runs away");
    }

    // Some buildings to look at, south-west of the hub.
    let row = 6;
    let place = |world: &mut World, b, x, y, r: Rotation, v| {
        world.place_building_like_player(b, TileVec::new(x, y), r, v);
    };
    place(
        world,
        MetaBuilding::Cutter,
        -9,
        row,
        Rotation::R0,
        Variant::Default,
    );
    place(
        world,
        MetaBuilding::Rotator,
        -6,
        row,
        Rotation::R0,
        Variant::Default,
    );
    place(
        world,
        MetaBuilding::Rotator,
        -5,
        row,
        Rotation::R0,
        Variant::Ccw,
    );
    place(
        world,
        MetaBuilding::Stacker,
        -3,
        row,
        Rotation::R0,
        Variant::Default,
    );
    place(
        world,
        MetaBuilding::Mixer,
        0,
        row,
        Rotation::R0,
        Variant::Default,
    );
    place(
        world,
        MetaBuilding::Painter,
        3,
        row,
        Rotation::R0,
        Variant::Default,
    );
    place(
        world,
        MetaBuilding::Trash,
        6,
        row,
        Rotation::R0,
        Variant::Default,
    );
    place(
        world,
        MetaBuilding::Storage,
        -9,
        row + 3,
        Rotation::R0,
        Variant::Default,
    );
    place(
        world,
        MetaBuilding::Balancer,
        -5,
        row + 3,
        Rotation::R0,
        Variant::Default,
    );
    place(
        world,
        MetaBuilding::UndergroundBelt,
        -2,
        row + 3,
        Rotation::R90,
        Variant::Default,
    );
    place(
        world,
        MetaBuilding::Painter,
        1,
        row + 3,
        Rotation::R0,
        Variant::Quad,
    );
}
