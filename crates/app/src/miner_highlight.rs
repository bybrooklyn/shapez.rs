//! `hud/parts/miner_highlight.js`: hovering a chainable miner on a
//! resource darkens every miner of its chain and shows their combined
//! output beside the pointer (in red, the belt's limit, when it is more
//! than a belt carries).

use std::collections::HashSet;

use shapez_render::camera::Camera;
use shapez_render::canvas::{Canvas, GAME_CANVAS_BOLD};
use shapez_render::draw::{Rect, Rgba, Space};
use shapez_render::text::Align;
use shapez_render::translations::t;
use shapez_sim::entity::EntityId;
use shapez_sim::{Layer, TileVec, World};

use crate::building_info::format_items_per_second;

const W: Space = Space::World;
const TILE: f32 = 32.0;

/// `THEME.map.connectedMiners` (the same in both themes).
const OVERLAY: Rgba = Rgba::from_rgba(40, 50, 60, 0.5);
const BACKGROUND: Rgba = Rgba::from_rgba(40, 50, 60, 0.8);
const TEXT: Rgba = Rgba::hex(0xffffff);
const TEXT_CAPPED: Rgba = Rgba::hex(0xef5072);

fn chainable_miner(world: &World, id: EntityId) -> bool {
    world
        .entities
        .get(id)
        .and_then(|e| e.miner.as_ref())
        .is_some_and(|m| m.chainable)
}

/// `findConnectedMiners(entity, seenUids)`: the miner, the one it feeds
/// and everything feeding into either, depth first, as upstream lists them.
pub fn find_connected_miners(
    world: &World,
    id: EntityId,
    seen: &mut HashSet<EntityId>,
) -> Vec<EntityId> {
    let mut results = Vec::new();
    let Some(entity) = world.entities.get(id) else {
        return results;
    };
    let origin = entity.static_map.origin;
    if seen.insert(id) {
        results.push(id);
    }
    if let Some(connected) = world.chained_miner_of(id)
        && !seen.contains(&connected)
    {
        results.push(connected);
        seen.insert(connected);
        results.extend(find_connected_miners(world, connected, seen));
    }
    for dx in -1..=1 {
        for dy in -1..=1 {
            let Some(other) =
                world
                    .map
                    .layer_content_xy(origin.x + dx, origin.y + dy, Layer::Regular)
            else {
                continue;
            };
            if chainable_miner(world, other)
                && !seen.contains(&other)
                && world.chained_miner_of(other) == Some(id)
            {
                results.push(other);
                seen.insert(other);
                results.extend(find_connected_miners(world, other, seen));
            }
        }
    }
    results
}

/// `draw(parameters)`: on the regular layer, off the overview, with the
/// pointer over a chainable miner standing on a resource.
pub fn draw(
    canvas: &mut Canvas,
    world: &World,
    camera: &Camera,
    mouse: Option<[f32; 2]>,
    overview: bool,
    ui_scale: f32,
) {
    let Some(mouse) = mouse else {
        return;
    };
    if world.current_layer != Layer::Regular || overview {
        return;
    }
    let (wx, wy) = camera.screen_to_world(mouse[0], mouse[1]);
    let tile = TileVec::new((wx / TILE).floor() as i32, (wy / TILE).floor() as i32);
    let Some(id) = world.map.layer_content_xy(tile.x, tile.y, Layer::Regular) else {
        return;
    };
    if !chainable_miner(world, id) {
        return;
    }
    let on_resource = world
        .map
        .chunk_at_tile(tile.x, tile.y)
        .and_then(|c| c.lower_layer_at(tile.x, tile.y))
        .is_some();
    if !on_resource {
        return;
    }

    let connected = find_connected_miners(world, id, &mut HashSet::new());
    for &miner in &connected {
        let origin = world.entities.get(miner).expect("listed").static_map.origin;
        canvas.rounded_rect(
            W,
            Rect::new(
                origin.x as f32 * TILE + 5.0,
                origin.y as f32 * TILE + 5.0,
                TILE - 10.0,
                TILE - 10.0,
            ),
            3.0,
            OVERLAY,
        );
    }

    // `round2Digits(length * getMinerBaseSpeed())`.
    let throughput =
        (connected.len() as f64 * world.improvements.miner_base_speed() * 100.0).round() / 100.0;
    let max_throughput = world.improvements.belt_base_speed();
    let scale = 1.0 / camera.zoom * ui_scale;
    let capped = throughput > max_throughput;
    let (x, y) = (wx, wy);
    canvas.rounded_rect(
        W,
        Rect::new(
            x + 5.0 * scale,
            y - 3.0 * scale,
            if capped { 100.0 } else { 65.0 } * scale,
            if capped { 45.0 } else { 30.0 } * scale,
        ),
        2.0,
        BACKGROUND,
    );
    canvas.text(
        W,
        &format_items_per_second(throughput, false),
        x + 10.0 * scale,
        y + 10.0 * scale,
        10.0 * scale,
        GAME_CANVAS_BOLD,
        TEXT,
        Align::Left,
    );
    let miners = if connected.len() == 1 {
        t("ingame.connectedMiners.one_miner")
    } else {
        t("ingame.connectedMiners.n_miners").replace("<amount>", &connected.len().to_string())
    };
    canvas.text(
        W,
        &miners,
        x + 10.0 * scale,
        y + 22.0 * scale,
        8.0 * scale,
        GAME_CANVAS_BOLD,
        TEXT.with_alpha(0.6),
        Align::Left,
    );
    if capped {
        canvas.text(
            W,
            &t("ingame.connectedMiners.limited_items").replace(
                "<max_throughput>",
                &format_items_per_second(max_throughput, false),
            ),
            x + 10.0 * scale,
            y + 34.0 * scale,
            8.0 * scale,
            GAME_CANVAS_BOLD,
            TEXT_CAPPED,
            Align::Left,
        );
    }
}
