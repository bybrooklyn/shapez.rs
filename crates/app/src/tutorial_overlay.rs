//! `HUDInteractiveTutorial.draw`: the map drawing of the tutorial's first
//! steps, shown while the building the step asks for is selected. Step
//! 1_1 rings a free circle patch near the hub for the extractor, 1_2 draws
//! the way from a miner to the hub with running arrows and "hold and drag",
//! and 2_2 rings the tile beside each cutter's second output for the trash.

use std::f32::consts::PI;

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba, Space};
use shapez_render::text::Align;
use shapez_render::translations::t;
use shapez_sim::building::MetaBuilding;
use shapez_sim::item_processor::ProcessorType;
use shapez_sim::worldgen::MapResource;
use shapez_sim::{Layer, Rotation, TileVec, World};

use crate::placer::{stroke_polyline, stroke_rounded_rect};

const W: Space = Space::World;
const TILE: f32 = 32.0;
/// `rgb(74, 237, 134)`.
const GREEN: Rgba = Rgba::from_rgba(74, 237, 134, 1.0);
/// `globalConfig.mapChunkSize`.
const CHUNK: i32 = 16;

/// `smoothPulse(time)`.
fn smooth_pulse(time: f64) -> f32 {
    ((time * 4.0).sin() * 0.5 + 0.5) as f32
}

/// The pulsing green box (`roundRect` filled and stroked).
fn pulse_box(canvas: &mut Canvas, x: f32, y: f32, animation: f32) {
    let rect = Rect::new(
        x - 2.0 * animation,
        y - 2.0 * animation,
        TILE + 4.0 * animation,
        TILE + 4.0 * animation,
    );
    canvas.rounded_rect(W, rect, 3.0, GREEN.with_alpha(0.5 - animation * 0.2));
    stroke_rounded_rect(canvas, rect, 3.0, 2.0, GREEN);
}

/// Step 1_1's patch: the empty `CuCuCuCu` tile nearest the hub's corner
/// in the chunk below and left of it (the first of equals in upstream's
/// scan order).
pub fn extractor_tile(world: &World) -> Option<TileVec> {
    let mut closest: Option<(TileVec, f64)> = None;
    for i in (-(CHUNK - 1)..=0).rev() {
        for j in 0..CHUNK {
            let circle = matches!(
                world.map.chunk_at_tile(i, j).and_then(|c| c.lower_layer_at(i, j)),
                Some(MapResource::Shape(s)) if s.to_short_key() == "CuCuCuCu"
            );
            let distance = (i as f64).hypot(j as f64);
            if circle
                && closest.is_none_or(|(_, best)| distance < best)
                && world.map.layer_content_xy(i, j, Layer::Regular).is_none()
            {
                closest = Some((TileVec::new(i, j), distance));
            }
        }
    }
    closest.map(|(tile, _)| tile)
}

/// `draw(parameters)`. `now` is game time (the pulse), `realtime` real
/// time (the arrows), `dark` the theme (the text's color).
pub fn draw(
    canvas: &mut Canvas,
    world: &World,
    hint: Option<&str>,
    current: Option<MetaBuilding>,
    now: f64,
    realtime: f64,
    dark: bool,
) {
    let animation = smooth_pulse(now);
    match (hint, current) {
        (Some("1_1_extractor"), Some(MetaBuilding::Miner)) => {
            if let Some(tile) = extractor_tile(world) {
                pulse_box(
                    canvas,
                    tile.x as f32 * TILE,
                    tile.y as f32 * TILE,
                    animation,
                );
            }
        }
        (Some("1_2_conveyor"), Some(MetaBuilding::Belt)) => {
            draw_conveyor(canvas, world, animation, realtime, dark);
        }
        (Some("2_2_place_trash"), Some(MetaBuilding::Trash)) => {
            for e in world.entities.iter() {
                if world
                    .entities
                    .processor(e.uid)
                    .is_some_and(|p| p.processor_type == ProcessorType::Cutter)
                {
                    let slot = e.static_map.local_tile_to_world(TileVec::new(1, -1));
                    pulse_box(
                        canvas,
                        slot.x as f32 * TILE,
                        slot.y as f32 * TILE,
                        animation,
                    );
                }
            }
        }
        _ => {}
    }
}

/// Step 1_2: from the last miner facing up or right (upstream's distance
/// check never keeps the closest) along its column or row to the hub.
fn draw_conveyor(canvas: &mut Canvas, world: &World, animation: f32, realtime: f64, dark: bool) {
    let Some(miner) = world
        .entities
        .iter()
        .filter(|e| world.entities.miner(e.uid).is_some())
        .filter(|e| matches!(e.static_map.rotation, Rotation::R0 | Rotation::R90))
        .last()
    else {
        return;
    };
    let origin = miner.static_map.origin;
    let (ox, oy) = (origin.x as f32, origin.y as f32);
    let up = miner.static_map.rotation == Rotation::R0;
    let offset = if up { (0.5, 0.0) } else { (1.0, 0.5) };
    let anchor = if up {
        (ox + 0.5, 0.5)
    } else {
        (-0.5, oy + 0.5)
    };
    let target = if up { (-2.1, 0.5) } else { (-0.5, 2.1) };
    let px = |p: (f32, f32)| (p.0 * TILE, p.1 * TILE);
    let start = (ox + offset.0, oy + offset.1);
    stroke_polyline(
        canvas,
        &[px(start), px(anchor), px(target)],
        TILE / 2.0,
        GREEN.with_alpha(0.1 + animation * 0.1),
    );

    // The arrows: a tile apart, first along the miner's facing to the
    // corner, then towards the hub.
    let rotation = miner.static_map.rotation.degrees() as f32;
    let mut arrows = Vec::new();
    let dist2 = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
    let norm = |a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        if len == 0.0 {
            (0.0, 0.0)
        } else {
            (dx / len, dy / len)
        }
    };
    let mut max_iter = 999;
    let mut pos = start;
    let delta = norm(pos, anchor);
    while dist2(pos, anchor) > 1.0 && max_iter > 0 {
        max_iter -= 1;
        pos = (pos.0 + delta.0, pos.1 + delta.1);
        arrows.push(((pos.0 - offset.0, pos.1 - offset.1), rotation));
    }
    let mut pos = anchor;
    let delta = norm(pos, target);
    let local = if up { (-1.5, -0.5) } else { (-0.5, 0.5) };
    while dist2(pos, target) > 1.0 && max_iter > 0 {
        max_iter -= 1;
        pos = (pos.0 + delta.0, pos.1 + delta.1);
        arrows.push(((pos.0 + local.0, pos.1 + local.1), 90.0 - rotation));
    }
    let region = canvas.assets.sprite("ui/lock_arrow");
    let phase = ((realtime * 1.5) % 1.0).clamp(0.0, 1.0) as f32;
    for ((x, y), degrees) in arrows {
        let (cx, cy) = (x * TILE + TILE / 2.0, y * TILE + TILE / 2.0);
        let rect = Rect::new(cx - 6.0, cy - phase * TILE - 6.0, 12.0, 12.0);
        canvas
            .list
            .sprite_rotated(W, &region, rect, (cx, cy), degrees * PI / 180.0, GREEN);
    }

    // `THEME.map.tutorialDragText`, 15px.
    let color = if dark {
        GREEN
    } else {
        Rgba::from_rgba(30, 40, 60, 1.0)
    };
    let text = t("ingame.interactiveTutorial.hints.1_2_hold_and_drag");
    if up {
        let (x, y) = (ox * TILE - 2.0, oy * TILE - 10.0);
        let start = canvas.list.len();
        canvas.text(W, &text, x, y, 15.0, false, color, Align::Left);
        canvas.list.rotate_from(start, (x, y), -PI / 2.0);
    } else {
        canvas.text(
            W,
            &text,
            ox * TILE + 40.0,
            oy * TILE + 50.0,
            15.0,
            false,
            color,
            Align::Left,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pulse_is_upstreams() {
        assert_eq!(smooth_pulse(0.0), 0.5);
        assert!((smooth_pulse(std::f64::consts::PI / 8.0) - 1.0).abs() < 1e-6);
    }
}
