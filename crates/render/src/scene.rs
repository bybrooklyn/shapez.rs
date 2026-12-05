//! Drawing the world: a port of what upstream's `GameCore.draw` puts on the
//! map, in the same order, so overlaps come out the same.
//!
//! 1. `map.drawBackground`: the tile grid, then per visible chunk the map
//!    resources and the belts.
//! 2. `belt.drawBeltItems`: items on every belt path.
//! 3. `map.drawForeground`: per chunk the dynamic layer (ejected items,
//!    miners), then per chunk the static layer (building sprites, storage
//!    overlays, processor overlays).
//! 4. `hub.draw`: the goal on the hub.
//!
//! Below zoom 0.9 the map overview fades in instead (`drawOverlay`).
//!
//! Not drawn yet: belt underlays (balancer), item acceptor animations (the
//! simulation doesn't track them), the wires layer.

use std::collections::HashSet;
use std::f32::consts::PI;
use std::hash::{Hash, Hasher};

use shapez_sim::building::{MetaBuilding, Variant, building_data};
use shapez_sim::entity::{StaticMapEntity, UndergroundMode};
use shapez_sim::item_processor::ProcessingRequirement;
use shapez_sim::map::CHUNK_SIZE;
use shapez_sim::{Color, Direction, Entity, Item, MapResource, Rotation, World};

use crate::atlas::Region;
use crate::camera::{Camera, TILE_SIZE};
use crate::canvas::Canvas;
use crate::draw::{Rect, Rgba, Space};
use crate::format::format_big_number;
use crate::image::{Image, premultiply};
use crate::strings;
use crate::text::Align;

/// `BELT_ANIM_COUNT`.
pub const BELT_ANIM_COUNT: usize = 14;
/// `globalConfig.itemSpacingOnBelts`.
pub const ITEM_SPACING_ON_BELTS: f64 = 0.63;
/// `globalConfig.defaultItemDiameter`.
pub const DEFAULT_ITEM_DIAMETER: f32 = 20.0;
/// `globalConfig.mapChunkOverviewMinZoom`.
pub const OVERVIEW_MIN_ZOOM: f32 = 0.9;
/// `globalConfig.chunkAggregateSize`.
pub const CHUNK_AGGREGATE_SIZE: i32 = 4;
/// `CHUNK_OVERLAY_RES`: overview pixels per tile.
pub const CHUNK_OVERLAY_RES: u32 = 3;

const HALF_TILE: f32 = TILE_SIZE / 2.0;
const CHUNK_WORLD: f32 = TILE_SIZE * CHUNK_SIZE as f32;

/// The light theme (`themes/light.json`).
pub mod theme {
    use crate::draw::Rgba;

    pub const BACKGROUND: Rgba = Rgba::hex(0xeceef2);
    pub const GRID_REGULAR: Rgba = Rgba::hex(0xe3e7ea);
    pub const GRID_LINE_WIDTH: f32 = 0.5;
    pub const RESOURCE_SHAPE: u32 = 0xe0e2e8;
    pub const RESOURCE_RED: u32 = 0xf3bcb6;
    pub const RESOURCE_GREEN: u32 = 0xcfefa0;
    pub const RESOURCE_BLUE: u32 = 0xb2e0fa;
    pub const OVERVIEW_FILLED: u32 = 0xc5ccd6;
    pub const OVERVIEW_EMPTY: u32 = 0xa6afbb;
    pub const OVERVIEW_BELT: u32 = 0x777777;
}

/// `getBackgroundColorAsResource()` for an item, if it has one.
pub fn resource_background(item: &Item) -> Option<u32> {
    match item {
        Item::Shape(_) => Some(theme::RESOURCE_SHAPE),
        Item::Color(Color::Red) => Some(theme::RESOURCE_RED),
        Item::Color(Color::Green) => Some(theme::RESOURCE_GREEN),
        Item::Color(Color::Blue) => Some(theme::RESOURCE_BLUE),
        // Upstream indexes the theme with the color name and gets
        // `undefined`, which leaves the fill style unchanged.
        _ => None,
    }
}

fn resource_item(resource: &MapResource) -> Item {
    match resource {
        MapResource::Color(c) => Item::Color(*c),
        MapResource::Shape(s) => Item::Shape(*s),
    }
}

/// `smoothPulse(time)`.
pub fn smooth_pulse(time: f64) -> f64 {
    (time * 4.0).sin() * 0.5 + 0.5
}

/// The building sprite under `sprites/buildings/` (`getSprite`), or `None`
/// for belts, which the belt system draws.
pub fn building_sprite(entity: &Entity) -> Option<String> {
    let data = building_data(entity.static_map.code);
    let suffix = |v: Variant| match v {
        Variant::Default => String::new(),
        v => format!("-{}", v.name()),
    };
    Some(match data.meta {
        MetaBuilding::Belt => return None,
        MetaBuilding::UndergroundBelt => {
            let mode = match entity.underground_belt.as_ref().map(|u| u.mode) {
                Some(UndergroundMode::Receiver) => "exit",
                _ => "entry",
            };
            format!("underground_belt_{mode}{}", suffix(data.variant))
        }
        meta => format!("{}{}", meta.id(), suffix(data.variant)),
    })
}

/// `getSilhouetteColor(variant, rotationVariant)`.
pub fn silhouette_color(meta: MetaBuilding, rotation_variant: u8) -> u32 {
    match meta {
        MetaBuilding::Belt => theme::OVERVIEW_BELT,
        MetaBuilding::Balancer => 0x555759,
        MetaBuilding::Cutter => 0x7dcda2,
        MetaBuilding::Hub => 0xeb5555,
        MetaBuilding::Miner => 0xb37dcd,
        MetaBuilding::Mixer => 0xcdbb7d,
        MetaBuilding::Painter => 0xcd9b7d,
        MetaBuilding::Rotator => 0x7dc6cd,
        MetaBuilding::Stacker => 0x9fcd7d,
        MetaBuilding::Storage => 0xbbdf6d,
        MetaBuilding::Trash => 0xed1d5d,
        MetaBuilding::UndergroundBelt => {
            if rotation_variant == 0 {
                0x6d9dff
            } else {
                0x71ff9c
            }
        }
    }
}

type Matrix = [u8; 9];

/// `rotateFlatMatrix3x3`: a quarter turn clockwise.
fn rotate_matrix(m: Matrix) -> Matrix {
    [m[6], m[3], m[0], m[7], m[4], m[1], m[8], m[5], m[2]]
}

/// `generateMatrixRotations(matrix)[rotation]`.
fn rotated_matrix(mut m: Matrix, rotation: Rotation) -> Matrix {
    for _ in 0..rotation.quarter_turns() {
        m = rotate_matrix(m);
    }
    m
}

/// `getSpecialOverlayRenderMatrix(rotation, rotationVariant, variant, entity)`.
pub fn overlay_matrix(entity: &Entity) -> Option<Matrix> {
    let data = building_data(entity.static_map.code);
    let base: Matrix = match (data.meta, data.variant) {
        (MetaBuilding::Belt, _) => match entity.belt.map(|b| b.direction) {
            Some(Direction::Left) => [0, 0, 0, 1, 1, 0, 0, 1, 0],
            Some(Direction::Right) => [0, 0, 0, 0, 1, 1, 0, 1, 0],
            _ => [0, 1, 0, 0, 1, 0, 0, 1, 0],
        },
        (MetaBuilding::Balancer, Variant::Merger | Variant::Splitter) => {
            [0, 1, 0, 0, 1, 1, 0, 1, 0]
        }
        (MetaBuilding::Balancer, Variant::MergerInverse | Variant::SplitterInverse) => {
            [0, 1, 0, 1, 1, 0, 0, 1, 0]
        }
        (MetaBuilding::Miner, Variant::Chainable) => [0, 1, 0, 1, 1, 1, 1, 1, 1],
        (MetaBuilding::Miner, _) => [1, 1, 1, 1, 0, 1, 1, 1, 1],
        (MetaBuilding::Rotator, Variant::Ccw) => [1, 1, 0, 0, 1, 1, 1, 1, 0],
        (MetaBuilding::Rotator, Variant::Rotate180) => [1, 1, 0, 1, 1, 1, 0, 1, 1],
        (MetaBuilding::Rotator, _) => [0, 1, 1, 1, 1, 0, 0, 1, 1],
        (MetaBuilding::Trash, _) => [1, 1, 0, 1, 1, 1, 0, 1, 1],
        (MetaBuilding::UndergroundBelt, _) => {
            if data.rotation_variant == 0 {
                [1, 1, 1, 0, 1, 0, 0, 1, 0]
            } else {
                [0, 1, 0, 0, 1, 0, 1, 1, 1]
            }
        }
        _ => return None,
    };
    Some(rotated_matrix(base, entity.static_map.rotation))
}

fn live(world: &World, id: shapez_sim::EntityId) -> &Entity {
    world.entities.get(id).expect("chunk lists a live entity")
}

/// Per-frame state of the world view.
#[derive(Debug, Clone)]
pub struct Scene {
    /// `GameCore.overlayAlpha`: how far the map overview has faded in.
    pub overlay_alpha: f32,
}

impl Default for Scene {
    fn default() -> Self {
        Scene::new()
    }
}

/// Chunk coordinates in view, inclusive (`drawVisibleChunks`).
fn visible_chunk_range(camera: &Camera, cells: i32) -> (i32, i32, i32, i32) {
    let [x, y, w, h] = camera.visible_world();
    let span = (cells * CHUNK_SIZE) as f32;
    let to_cell = |v: f32| (v / TILE_SIZE / span).floor() as i32;
    (to_cell(x), to_cell(y), to_cell(x + w), to_cell(y + h))
}

impl Scene {
    pub fn new() -> Scene {
        Scene { overlay_alpha: 0.0 }
    }

    /// Before drawing a frame: fades the overview and creates the chunks the
    /// frame will draw, as upstream's map view does with
    /// `getChunk(x, y, true)` (chunks exist once they have been seen).
    pub fn prepare(&mut self, world: &mut World, camera: &Camera) {
        let desired = if camera.zoom < OVERVIEW_MIN_ZOOM {
            1.0
        } else {
            0.0
        };
        self.overlay_alpha = self.overlay_alpha * 0.75 + desired * 0.25;
        if world.entities.len() > 5000 {
            self.overlay_alpha = desired;
        }
        if self.overlay_alpha < 0.99 {
            let (x0, y0, x1, y1) = visible_chunk_range(camera, 1);
            for cx in x0..=x1 {
                for cy in y0..=y1 {
                    world.map.chunk_or_create(cx, cy);
                }
            }
        }
        if self.overlay_alpha > 0.01 {
            let (x0, y0, x1, y1) = visible_chunk_range(camera, CHUNK_AGGREGATE_SIZE);
            for ax in x0..=x1 {
                for ay in y0..=y1 {
                    for dx in 0..CHUNK_AGGREGATE_SIZE {
                        for dy in 0..CHUNK_AGGREGATE_SIZE {
                            world.map.chunk_or_create(
                                ax * CHUNK_AGGREGATE_SIZE + dx,
                                ay * CHUNK_AGGREGATE_SIZE + dy,
                            );
                        }
                    }
                }
            }
        }
    }

    /// Draws the world. `realtime` is real seconds since the game started
    /// (`time.realtimeNow()`), which drives the belt animation.
    pub fn draw(&self, canvas: &mut Canvas, world: &World, realtime: f64) {
        let view = WorldView::new(canvas, world);
        let mut frame = Frame {
            canvas,
            world,
            visible: view.visible,
            drawn: HashSet::new(),
        };
        if self.overlay_alpha < 0.99 {
            frame.draw_background(realtime);
            frame.draw_belt_items();
            frame.draw_foreground();
            frame.draw_hubs();
        }
        if self.overlay_alpha > 0.01 {
            frame.draw_overlay(self.overlay_alpha);
        }
    }
}

struct WorldView {
    visible: Rect,
}

impl WorldView {
    fn new(canvas: &Canvas, _world: &World) -> WorldView {
        let [x, y, w, h] = canvas.camera.visible_world();
        WorldView {
            visible: Rect::new(x, y, w, h),
        }
    }
}

struct Frame<'c, 'a, 'w> {
    canvas: &'c mut Canvas<'a>,
    world: &'w World,
    visible: Rect,
    /// `drawnUids`: entities spanning several chunks are drawn once.
    drawn: HashSet<(u8, u64)>,
}

impl Frame<'_, '_, '_> {
    fn chunks(&self, cells: i32) -> Vec<(i32, i32)> {
        let (x0, y0, x1, y1) = visible_chunk_range(&self.canvas.camera, cells);
        let mut out = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                out.push((x, y));
            }
        }
        out
    }

    /// `drawSpriteOnBoundsClipped(parameters, sprite, extrudePixels)`.
    fn draw_on_bounds(&mut self, sm: &StaticMapEntity, region: &Region, extrude: f32) {
        let bounds = sm.tile_space_bounds();
        let culled = Rect::new(
            bounds.x as f32 * TILE_SIZE - extrude * 4.0,
            bounds.y as f32 * TILE_SIZE - extrude * 4.0,
            bounds.w as f32 * TILE_SIZE + extrude * 8.0,
            bounds.h as f32 * TILE_SIZE + extrude * 8.0,
        );
        if !culled.intersects(&self.visible) {
            return;
        }
        let size = sm.tile_size();
        let (sx, sy) = (size.x as f32, size.y as f32);
        let wx = sm.origin.x as f32 * TILE_SIZE;
        let wy = sm.origin.y as f32 * TILE_SIZE;
        let rect = Rect::new(
            wx - extrude * sx,
            wy - extrude * sy,
            TILE_SIZE * sx + 2.0 * extrude * sx,
            TILE_SIZE * sy + 2.0 * extrude * sy,
        );
        let degrees = sm.rotation.degrees();
        if degrees == 0 {
            self.canvas.sprite(Space::World, region, rect, Rgba::WHITE);
        } else {
            let pivot = (wx + HALF_TILE, wy + HALF_TILE);
            let angle = degrees as f32 * PI / 180.0;
            self.canvas
                .list
                .sprite_rotated(Space::World, region, rect, pivot, angle, Rgba::WHITE);
        }
    }

    // ---- 1. Background ------------------------------------------------

    fn draw_background(&mut self, realtime: f64) {
        let v = self.visible;
        self.canvas.fill(Space::World, v, theme::BACKGROUND);
        self.draw_grid();
        for (cx, cy) in self.chunks(1) {
            self.draw_map_resources(cx, cy);
            self.draw_belts(cx, cy, realtime);
        }
    }

    /// The cached tile pattern: a 0.5 px line on each tile edge, so 1 px
    /// between tiles. Lines thinner than a physical pixel are drawn one
    /// pixel wide and faded, which is what the pattern looks like when the
    /// browser scales it down.
    fn draw_grid(&mut self) {
        let v = self.visible;
        let ppu = self.canvas.pixels_per_unit(Space::World);
        let full = 2.0 * theme::GRID_LINE_WIDTH;
        let (width, alpha) = if full * ppu >= 1.0 {
            (full, 1.0)
        } else {
            (1.0 / ppu, full * ppu)
        };
        let color = theme::GRID_REGULAR.with_alpha(alpha);
        let x0 = (v.x / TILE_SIZE).floor() as i32;
        let x1 = ((v.x + v.w) / TILE_SIZE).ceil() as i32;
        let y0 = (v.y / TILE_SIZE).floor() as i32;
        let y1 = ((v.y + v.h) / TILE_SIZE).ceil() as i32;
        for x in x0..=x1 {
            let lx = x as f32 * TILE_SIZE - width / 2.0;
            self.canvas
                .fill(Space::World, Rect::new(lx, v.y, width, v.h), color);
        }
        for y in y0..=y1 {
            let ly = y as f32 * TILE_SIZE - width / 2.0;
            self.canvas
                .fill(Space::World, Rect::new(v.x, ly, v.w, width), color);
        }
    }

    /// `MapResourcesSystem.drawChunk`: each resource tile's background at
    /// half alpha, then its item at half alpha unless a building covers it.
    fn draw_map_resources(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let mut backgrounds = Vec::new();
        let mut items = Vec::new();
        for x in 0..CHUNK_SIZE {
            for y in 0..CHUNK_SIZE {
                let (tx, ty) = (chunk.tile_x + x, chunk.tile_y + y);
                let Some(resource) = chunk.lower_layer_at(tx, ty) else {
                    continue;
                };
                let item = resource_item(resource);
                let rect = Rect::new(
                    tx as f32 * TILE_SIZE,
                    ty as f32 * TILE_SIZE,
                    TILE_SIZE,
                    TILE_SIZE,
                );
                if let Some(color) = resource_background(&item) {
                    backgrounds.push((rect, color));
                }
                if chunk
                    .layer_content(tx, ty, shapez_sim::Layer::Regular)
                    .is_none()
                {
                    items.push((rect, item));
                }
            }
        }
        for (rect, color) in backgrounds {
            self.canvas
                .fill(Space::World, rect, Rgba::hex(color).with_alpha(0.5));
        }
        for (rect, item) in items {
            if !rect.intersects(&self.visible) {
                continue;
            }
            let (x, y) = rect.center();
            self.canvas
                .item(Space::World, &item, x, y, DEFAULT_ITEM_DIAMETER, 0.5);
        }
    }

    /// `BeltSystem.drawChunk`: the animated belt sprites.
    fn draw_belts(&mut self, cx: i32, cy: i32, realtime: f64) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let speed = self.world.improvements.belt_base_speed().min(10.0);
        let index = ((realtime * speed * BELT_ANIM_COUNT as f64 * 126.0 / 42.0)
            * ITEM_SPACING_ON_BELTS)
            .floor() as i64;
        let frame = index.rem_euclid(BELT_ANIM_COUNT as i64);
        let ids = chunk.contained_regular.clone();
        for id in ids {
            let entity = live(self.world, id);
            let Some(belt) = entity.belt else {
                continue;
            };
            let dir = match belt.direction {
                Direction::Left => "left",
                Direction::Right => "right",
                _ => "forward",
            };
            let region = self.canvas.assets.sprite(&format!("belt/{dir}_{frame}"));
            let sm = entity.static_map;
            self.draw_on_bounds(&sm, &region, 0.0);
        }
    }

    // ---- 2. Belt items ------------------------------------------------

    /// `BeltPath.draw` for every path. Upstream batches runs of equal items
    /// into cached strips; drawing them one by one looks the same.
    fn draw_belt_items(&mut self) {
        let world = self.world;
        let mut draws = Vec::new();
        for path in world.belts.paths() {
            if path.items.is_empty() {
                continue;
            }
            let mut current_pos = path.spacing_to_first_item;
            let mut index = 0;
            let mut track_pos = 0.0;
            'path: for &id in &path.entity_path {
                let entity = live(self.world, id);
                let belt = entity.belt.expect("belt path entity is a belt");
                let length = belt.effective_length_tiles();
                while track_pos + length >= current_pos - 1e-5 {
                    let local = belt.transform_belt_to_local_space(current_pos - track_pos);
                    let pos = entity.static_map.local_pos_to_world(local);
                    let (next_distance, item) = path.items[index];
                    let x = pos.x as f32 * TILE_SIZE + HALF_TILE;
                    let y = pos.y as f32 * TILE_SIZE + HALF_TILE;
                    let r = DEFAULT_ITEM_DIAMETER;
                    if Rect::new(x - r, y - r, 2.0 * r, 2.0 * r).intersects(&self.visible) {
                        draws.push((item, x, y));
                    }
                    current_pos += next_distance;
                    index += 1;
                    if index >= path.items.len() {
                        break 'path;
                    }
                }
                track_pos += length;
            }
        }
        for (item, x, y) in draws {
            self.canvas
                .item(Space::World, &item, x, y, DEFAULT_ITEM_DIAMETER, 1.0);
        }
    }

    // ---- 3. Foreground ------------------------------------------------

    fn draw_foreground(&mut self) {
        let chunks = self.chunks(1);
        for &(cx, cy) in &chunks {
            self.draw_ejected_items(cx, cy);
            self.draw_miners(cx, cy);
        }
        for &(cx, cy) in &chunks {
            self.draw_static_entities(cx, cy);
            self.draw_storage(cx, cy);
            self.draw_processor_overlays(cx, cy);
        }
    }

    /// `ItemEjectorSystem.drawChunk`: items leaving a building.
    fn draw_ejected_items(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let (tx0, ty0) = (chunk.tile_x, chunk.tile_y);
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            let Some(ejector) = &entity.item_ejector else {
                continue;
            };
            let sm = &entity.static_map;
            // Only the balancer turns `renderFloatingItems` off.
            let floating = building_data(sm.code).meta != MetaBuilding::Balancer;
            for slot in &ejector.slots {
                let Some(item) = slot.item else {
                    continue;
                };
                if !floating && slot.cached_target_entity.is_none() {
                    continue;
                }
                let mut progress = slot.progress;
                if let Some(path) = slot.cached_belt_path {
                    let path = self.world.belts.get(path);
                    let max = (0.5 + path.spacing_to_first_item - ITEM_SPACING_ON_BELTS) * 2.0;
                    progress = progress.min(max);
                }
                if progress < 0.05 {
                    continue;
                }
                let real = sm.local_tile_to_world(slot.pos);
                if real.x < tx0
                    || real.x >= tx0 + CHUNK_SIZE
                    || real.y < ty0
                    || real.y >= ty0 + CHUNK_SIZE
                {
                    continue;
                }
                let dir = sm.local_direction_to_world(slot.direction).to_vector();
                let tile_x = real.x as f64 + 0.5 + dir.x as f64 * 0.5 * progress;
                let tile_y = real.y as f64 + 0.5 + dir.y as f64 * 0.5 * progress;
                draws.push((item, tile_x as f32 * TILE_SIZE, tile_y as f32 * TILE_SIZE));
            }
        }
        for (item, x, y) in draws {
            self.canvas
                .item(Space::World, &item, x, y, DEFAULT_ITEM_DIAMETER, 1.0);
        }
    }

    /// `MinerSystem.drawChunk`: a resource-colored square hides the ejector
    /// animation under the miner, then the mined item.
    fn draw_miners(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            let Some(miner) = &entity.miner else {
                continue;
            };
            let Some(item) = miner.cached_mined_item else {
                continue;
            };
            draws.push((entity.static_map.origin, item));
        }
        for (origin, item) in draws {
            let padding = 3.0;
            let rect = Rect::new(
                origin.x as f32 * TILE_SIZE + padding,
                origin.y as f32 * TILE_SIZE + padding,
                TILE_SIZE - 2.0 * padding,
                TILE_SIZE - 2.0 * padding,
            );
            if let Some(color) = resource_background(&item) {
                self.canvas.fill(Space::World, rect, Rgba::hex(color));
            }
            self.canvas.item(
                Space::World,
                &item,
                (0.5 + origin.x as f32) * TILE_SIZE,
                (0.5 + origin.y as f32) * TILE_SIZE,
                DEFAULT_ITEM_DIAMETER,
                1.0,
            );
        }
    }

    /// `StaticMapEntitySystem.drawChunk`: building sprites, extruded by
    /// 2 px per tile so neighbours overlap a little.
    fn draw_static_entities(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let ids = chunk.contained_regular.clone();
        for id in ids {
            let entity = live(self.world, id);
            let Some(name) = building_sprite(entity) else {
                continue;
            };
            if !self.drawn.insert((0, id.0)) {
                continue;
            }
            let sm = entity.static_map;
            let region = self.canvas.assets.sprite(&format!("buildings/{name}"));
            self.draw_on_bounds(&sm, &region, 2.0);
        }
    }

    /// `StorageSystem.drawChunk`: the stored item, the overlay plate and
    /// the count, faded by `overlayOpacity`.
    fn draw_storage(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            let Some(storage) = &entity.storage else {
                continue;
            };
            let Some(item) = storage.stored_item else {
                continue;
            };
            if !self.drawn.insert((1, id.0)) {
                continue;
            }
            let b = entity.static_map.tile_space_bounds();
            let cx = (b.x as f32 + b.w as f32 / 2.0) * TILE_SIZE;
            let cy = (b.y as f32 + b.h as f32 / 2.0) * TILE_SIZE;
            draws.push((
                item,
                cx,
                cy,
                storage.overlay_opacity as f32,
                storage.stored_count,
            ));
        }
        for (item, x, y, alpha, count) in draws {
            self.canvas.item(Space::World, &item, x, y, 30.0, alpha);
            self.canvas.named(
                Space::World,
                "misc/storage_overlay",
                Rect::new(x - 15.0, y + 15.0, 30.0, 15.0),
                Rgba::WHITE.with_alpha(alpha),
            );
            self.canvas.text(
                Space::World,
                &format_big_number(count as f64),
                x,
                y + 25.5,
                10.0,
                true,
                Rgba::hex(0x64666e).with_alpha(alpha),
                Align::Center,
            );
        }
    }

    /// `ItemProcessorOverlaysSystem.drawChunk`: the quad painter wants a
    /// wire signal; with no wires it always shows the pulsing
    /// "disconnected" icon.
    fn draw_processor_overlays(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            let Some(processor) = &entity.item_processor else {
                continue;
            };
            if processor.processing_requirement != Some(ProcessingRequirement::PainterQuad) {
                continue;
            }
            if !self.drawn.insert((2, id.0)) {
                continue;
            }
            draws.push(entity.static_map.origin);
        }
        let pulse = smooth_pulse(self.world.time.now()) as f32;
        for origin in draws {
            self.canvas.named_centered(
                Space::World,
                "misc/processor_disconnected",
                (origin.x as f32 + 0.5) * TILE_SIZE,
                (origin.y as f32 + 0.5) * TILE_SIZE,
                TILE_SIZE * (0.7 + 0.2 * pulse),
                0.6 + 0.4 * pulse,
            );
        }
    }

    // ---- 4. Hub -------------------------------------------------------

    /// `HubSystem.draw`: the goal, drawn into a 128 px texture and stretched
    /// over the hub extruded by 8 px, so its text is 1.125x the size given.
    fn draw_hubs(&mut self) {
        let hubs: Vec<_> = self
            .world
            .entities
            .iter()
            .filter(|e| e.hub)
            .map(|e| e.static_map)
            .collect();
        for sm in hubs {
            let bounds = Rect::new(
                sm.origin.x as f32 * TILE_SIZE - 8.0,
                sm.origin.y as f32 * TILE_SIZE - 8.0,
                144.0,
                144.0,
            );
            if bounds.intersects(&self.visible) {
                self.draw_hub_text(bounds.x, bounds.y);
            }
        }
    }

    /// `redrawHubBaseTexture`, with hub-local pixels mapped to the world.
    fn draw_hub_text(&mut self, ox: f32, oy: f32) {
        const SCALE: f32 = 144.0 / 128.0;
        const HUB: f32 = 128.0;
        let goals = &self.world.hub_goals;
        let at = |x: f32, y: f32| (ox + x * SCALE, oy + y * SCALE);
        let grey = Rgba::hex(0x64666e);
        let red = Rgba::hex(0xfd0752);
        let text = |canvas: &mut Canvas,
                    s: &str,
                    x: f32,
                    y: f32,
                    size: f32,
                    bold: bool,
                    color: Rgba,
                    align: Align| {
            let (wx, wy) = at(x, y);
            canvas.text(Space::World, s, wx, wy, size * SCALE, bold, color, align);
        };
        if goals.is_end_of_demo_reached() {
            let s = strings::HUB_END_OF_DEMO.to_uppercase();
            text(
                self.canvas,
                &s,
                HUB / 2.0,
                HUB / 2.0 + 6.0,
                12.0,
                true,
                red,
                Align::Center,
            );
            return;
        }
        let goal = goals.current_goal;
        let (sx, sy) = at(45.0, 58.0);
        self.canvas
            .shape(Space::World, &goal.definition, sx, sy, 36.0 * SCALE, 1.0);

        let (tx, ty) = (70.0, 61.0);
        if goal.throughput_only {
            let s =
                strings::SHAPES_PER_SECOND.replace("<shapes>", &format_big_number(goal.required));
            text(self.canvas, &s, tx, ty, 12.0, true, grey, Align::Left);
        } else {
            let delivered = goals.current_goal_delivered(&self.world.analytics);
            let size = if delivered > 9999.0 {
                16.0
            } else if delivered > 999.0 {
                20.0
            } else {
                25.0
            };
            text(
                self.canvas,
                &format_big_number(delivered),
                tx,
                ty,
                size,
                true,
                grey,
                Align::Left,
            );
            let required = format!("/ {}", format_big_number(goal.required));
            text(
                self.canvas,
                &required,
                tx,
                ty + 13.0,
                13.0,
                false,
                Rgba::hex(0xa4a6b0),
                Align::Left,
            );
        }

        let reward = strings::reward_title(goal.reward).to_uppercase();
        let size = if reward.chars().count() > 12 {
            8.0
        } else {
            10.0
        };
        text(
            self.canvas,
            &reward,
            HUB / 2.0,
            105.0,
            size,
            true,
            red,
            Align::Center,
        );

        let white = Rgba::WHITE;
        text(
            self.canvas,
            &goals.level.to_string(),
            27.0,
            32.0,
            10.0,
            true,
            white,
            Align::Center,
        );
        text(
            self.canvas,
            strings::HUB_LEVEL_SHORTCUT,
            27.0,
            22.0,
            6.0,
            true,
            white,
            Align::Center,
        );

        let deliver = strings::HUB_DELIVER.to_uppercase();
        text(
            self.canvas,
            &deliver,
            HUB / 2.0,
            30.0,
            10.0,
            true,
            grey,
            Align::Center,
        );
        let unlock = strings::HUB_TO_UNLOCK.to_uppercase();
        let size = if unlock.chars().count() > 15 {
            8.0
        } else {
            10.0
        };
        text(
            self.canvas,
            &unlock,
            HUB / 2.0,
            92.0,
            size,
            true,
            grey,
            Align::Center,
        );
    }

    // ---- Overview -----------------------------------------------------

    /// `MapChunkAggregate.drawOverlay` for every visible aggregate: a
    /// 3 px per tile silhouette map, drawn without smoothing, then one item
    /// per shape patch.
    fn draw_overlay(&mut self, alpha: f32) {
        let world = self.world;
        let dims = CHUNK_WORLD * CHUNK_AGGREGATE_SIZE as f32;
        let zoom = self.canvas.camera.zoom;
        for (ax, ay) in self.chunks(CHUNK_AGGREGATE_SIZE) {
            let key = format!("agg/{ax}/{ay}/{:x}", aggregate_hash(world, ax, ay));
            let region = self
                .canvas
                .assets
                .cached(&key, || aggregate_overlay(world, ax, ay));
            let rect = Rect::new(ax as f32 * dims, ay as f32 * dims, dims, dims);
            self.canvas.list.sprite_crisp(
                Space::World,
                &region,
                rect,
                Rgba::WHITE.with_alpha(alpha),
            );

            if zoom > 0.1 {
                // mapResourcesScale defaults to 0.5.
                let diameter = (70.0 / zoom.powf(0.35)) * (0.2 + 2.0 * 0.5);
                for dx in 0..CHUNK_AGGREGATE_SIZE {
                    for dy in 0..CHUNK_AGGREGATE_SIZE {
                        let Some(chunk) = world.map.chunk(
                            ax * CHUNK_AGGREGATE_SIZE + dx,
                            ay * CHUNK_AGGREGATE_SIZE + dy,
                        ) else {
                            continue;
                        };
                        let xoffs = rect.x + dx as f32 * CHUNK_WORLD;
                        let yoffs = rect.y + dy as f32 * CHUNK_WORLD;
                        for patch in &chunk.patches {
                            let (MapResource::Shape(shape), Some((px, py))) =
                                (patch.item, patch.pos)
                            else {
                                continue;
                            };
                            self.canvas.shape(
                                Space::World,
                                &shape,
                                xoffs + px as f32 * TILE_SIZE,
                                yoffs + py as f32 * TILE_SIZE,
                                diameter,
                                alpha,
                            );
                        }
                    }
                }
            }
        }
    }
}

/// A key for what an aggregate's overview shows: which chunks exist and
/// every building in them.
fn aggregate_hash(world: &World, ax: i32, ay: i32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for dx in 0..CHUNK_AGGREGATE_SIZE {
        for dy in 0..CHUNK_AGGREGATE_SIZE {
            let chunk = world.map.chunk(
                ax * CHUNK_AGGREGATE_SIZE + dx,
                ay * CHUNK_AGGREGATE_SIZE + dy,
            );
            let Some(chunk) = chunk else {
                0u8.hash(&mut h);
                continue;
            };
            1u8.hash(&mut h);
            chunk.contained_entities.len().hash(&mut h);
            for &id in &chunk.contained_regular {
                let e = world.entities.get(id).expect("live entity");
                id.0.hash(&mut h);
                e.static_map.code.0.hash(&mut h);
                e.static_map.rotation.degrees().hash(&mut h);
                e.static_map.origin.x.hash(&mut h);
                e.static_map.origin.y.hash(&mut h);
                e.belt.map(|b| b.direction.name()).hash(&mut h);
            }
        }
    }
    h.finish()
}

/// `generateOverlayBuffer` for an aggregate: 4x4 chunks at 3 px per tile.
fn aggregate_overlay(world: &World, ax: i32, ay: i32) -> Image {
    let res = CHUNK_OVERLAY_RES;
    let chunk_px = CHUNK_SIZE as u32 * res;
    let size = chunk_px * CHUNK_AGGREGATE_SIZE as u32;
    let mut image = Image::new(size, size);
    let fill = |image: &mut Image, x: u32, y: u32, w: u32, h: u32, rgb: u32| {
        let px = premultiply((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255);
        for yy in y..y + h {
            for xx in x..x + w {
                let i = ((yy * size + xx) * 4) as usize;
                image.data[i..i + 4].copy_from_slice(&px);
            }
        }
    };
    for dx in 0..CHUNK_AGGREGATE_SIZE {
        for dy in 0..CHUNK_AGGREGATE_SIZE {
            let Some(chunk) = world.map.chunk(
                ax * CHUNK_AGGREGATE_SIZE + dx,
                ay * CHUNK_AGGREGATE_SIZE + dy,
            ) else {
                // Upstream creates every chunk of a drawn aggregate first
                // (`prepare` does too), so this only happens off-frame.
                continue;
            };
            let (xoffs, yoffs) = (dx as u32 * chunk_px, dy as u32 * chunk_px);
            let base = if chunk.contained_entities.is_empty() {
                theme::OVERVIEW_EMPTY
            } else {
                theme::OVERVIEW_FILLED
            };
            fill(&mut image, xoffs, yoffs, chunk_px, chunk_px, base);
            for x in 0..CHUNK_SIZE {
                for y in 0..CHUNK_SIZE {
                    let (tx, ty) = (chunk.tile_x + x, chunk.tile_y + y);
                    let (px, py) = (xoffs + x as u32 * res, yoffs + y as u32 * res);
                    let lower = chunk
                        .lower_layer_at(tx, ty)
                        .map(resource_item)
                        .and_then(|i| resource_background(&i));
                    if let Some(id) = chunk.layer_content(tx, ty, shapez_sim::Layer::Regular) {
                        let entity = world.entities.get(id).expect("live entity");
                        let data = building_data(entity.static_map.code);
                        let color = silhouette_color(data.meta, data.rotation_variant);
                        match overlay_matrix(entity) {
                            Some(matrix) => {
                                if let Some(bg) = lower {
                                    fill(&mut image, px, py, res, res, bg);
                                }
                                for mx in 0..3 {
                                    for my in 0..3 {
                                        if matrix[(mx + my * 3) as usize] != 0 {
                                            fill(&mut image, px + mx, py + my, 1, 1, color);
                                        }
                                    }
                                }
                            }
                            None => fill(&mut image, px, py, res, res, color),
                        }
                        continue;
                    }
                    if let Some(bg) = lower {
                        fill(&mut image, px, py, res, res, bg);
                    }
                }
            }
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrices_rotate_clockwise() {
        // A belt going up, turned 90 degrees, goes right: the middle row.
        let up = [0, 1, 0, 0, 1, 0, 0, 1, 0];
        assert_eq!(
            rotated_matrix(up, Rotation::R90),
            [0, 0, 0, 1, 1, 1, 0, 0, 0]
        );
        // Underground sender's wide end moves from the top to the right.
        let sender = [1, 1, 1, 0, 1, 0, 0, 1, 0];
        assert_eq!(
            rotated_matrix(sender, Rotation::R90),
            [0, 0, 1, 1, 1, 1, 0, 0, 1]
        );
    }
}
