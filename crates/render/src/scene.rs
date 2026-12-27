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
//! 5. `wiresOverlay.draw`: the green tint over the map while the wires layer
//!    is shown (it fades), then on the wires layer per chunk the wires,
//!    the wires-layer buildings and every pin
//!    (`map.drawWiresForegroundLayer`).
//!
//! Below zoom 0.9 the map overview fades in instead (`drawOverlay`).

use std::collections::HashSet;
use std::f32::consts::PI;
use std::hash::{Hash, Hasher};

use shapez_sim::building::{MetaBuilding, Variant, building_data};
use shapez_sim::entity::{StaticMapEntity, UndergroundMode};
use shapez_sim::item_processor::ProcessingRequirement;
use shapez_sim::map::{CHUNK_SIZE, Layer};
use shapez_sim::wires::{PinType, WireType, is_truthy_item};
use shapez_sim::{Color, Direction, Entity, Item, MapResource, Rotation, World};

use crate::atlas::Region;
use crate::camera::{Camera, TILE_SIZE};
use crate::canvas::{Canvas, GAME_CANVAS_BOLD};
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

/// The map's colors (`THEME.map`, from `themes/light.json` and
/// `themes/dark.json`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub background: Rgba,
    pub grid_regular: Rgba,
    pub grid_line_width: f32,
    pub chunk_borders: Rgba,
    pub resource_shape: u32,
    pub resource_red: u32,
    pub resource_green: u32,
    pub resource_blue: u32,
    pub overview_empty: u32,
    pub overview_filled: u32,
    pub overview_belt: u32,
    /// `wires.overlayColor`: the tint over the overview on the wires layer.
    pub wires_overlay: Rgba,
    /// `wires.previewColor`: the wires seen through the layer preview.
    pub wires_preview: Rgba,
    /// `wires.highlightColor`: the network under the mouse.
    pub wires_highlight: Rgba,
    /// `map.zone.borderSolid`: the puzzle zone's outline.
    pub zone_border: Rgba,
    /// `map.zone.outerColor`: the veil around the puzzle zone.
    pub zone_outer: Rgba,
}

impl Theme {
    /// `themes/light.json`.
    pub const LIGHT: Theme = Theme {
        background: Rgba::hex(0xeceef2),
        grid_regular: Rgba::hex(0xe3e7ea),
        grid_line_width: 0.5,
        chunk_borders: Rgba::from_rgba(0, 30, 50, 0.03),
        resource_shape: 0xe0e2e8,
        resource_red: 0xf3bcb6,
        resource_green: 0xcfefa0,
        resource_blue: 0xb2e0fa,
        overview_empty: 0xa6afbb,
        overview_filled: 0xc5ccd6,
        overview_belt: 0x777777,
        wires_overlay: Rgba::from_rgba(97, 161, 152, 0.75),
        wires_preview: Rgba::from_rgba(97, 161, 152, 0.4),
        wires_highlight: Rgba::from_rgba(72, 137, 255, 1.0),
        zone_border: Rgba::from_rgba(23, 192, 255, 1.0),
        zone_outer: Rgba::from_rgba(240, 240, 255, 0.5),
    };

    /// `themes/dark.json`.
    pub const DARK: Theme = Theme {
        background: Rgba::hex(0x3e3f47),
        grid_regular: Rgba::from_rgba(255, 255, 255, 0.02),
        grid_line_width: 0.5,
        chunk_borders: Rgba::from_rgba(127, 190, 255, 0.04),
        resource_shape: 0x5d5f6a,
        resource_red: 0x854f56,
        resource_green: 0x667964,
        resource_blue: 0x5e7ca4,
        overview_empty: 0x444856,
        overview_filled: 0x646b7d,
        overview_belt: 0x9096a3,
        wires_overlay: Rgba::from_rgba(97, 161, 152, 0.75),
        wires_preview: Rgba::from_rgba(97, 161, 152, 0.5),
        wires_highlight: Rgba::from_rgba(0, 0, 255, 0.5),
        zone_border: Rgba::from_rgba(23, 192, 255, 1.0),
        zone_outer: Rgba::from_rgba(20, 20, 25, 0.5),
    };

    /// `getBackgroundColorAsResource()` for an item, if it has one.
    pub fn resource_background(&self, item: &Item) -> Option<u32> {
        match item {
            Item::Shape(_) => Some(self.resource_shape),
            Item::Color(Color::Red) => Some(self.resource_red),
            Item::Color(Color::Green) => Some(self.resource_green),
            Item::Color(Color::Blue) => Some(self.resource_blue),
            // Upstream indexes the theme with the color name and gets
            // `undefined`, which leaves the fill style unchanged.
            _ => None,
        }
    }
}

/// The settings that change how the world is drawn (`app.settings`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewSettings {
    /// Not `disableTileGrid`.
    pub tile_grid: bool,
    /// `displayChunkBorders`.
    pub chunk_borders: bool,
    /// `lowQualityMapResources`: only each patch's item.
    pub low_quality_map_resources: bool,
    /// `mapResourcesScale` (0..1): the patch items on the map overview.
    pub map_resources_scale: f32,
    /// `simplifiedBelts`: belt items only on the hovered belt.
    pub simplified_belts: bool,
    /// The map colors (`theme`).
    pub theme: Theme,
}

impl Default for ViewSettings {
    fn default() -> Self {
        ViewSettings {
            tile_grid: true,
            chunk_borders: false,
            low_quality_map_resources: false,
            map_resources_scale: 0.5,
            simplified_belts: false,
            theme: Theme::LIGHT,
        }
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
        MetaBuilding::Belt | MetaBuilding::Wire => return None,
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

/// `staticComp.getSprite()`: the sprite the static entity systems draw;
/// belts, wires and levers draw themselves.
pub fn static_sprite(entity: &Entity) -> Option<String> {
    if building_data(entity.static_map.code).meta == MetaBuilding::Lever {
        return None;
    }
    building_sprite(entity)
}

/// The wire sprite set of a wire (`sprites/wires/sets/{set}_{type}`),
/// for `"first"`, `"second"` or `"conflict"`.
pub fn wire_sprite(set: &str, wire_type: WireType) -> String {
    format!("wires/sets/{set}_{}", wire_type.name())
}

/// `getSpriteSetAndOpacityForWire`: the set and the alpha a wire is drawn
/// with, from its network.
pub fn wire_sprite_and_opacity(world: &World, entity: &Entity) -> Option<(String, f32)> {
    let wire = entity.wire.as_ref()?;
    let Some(net) = wire.linked_network else {
        return Some((wire_sprite(wire.variant.name(), wire.wire_type), 0.5));
    };
    let network = world.wires.network(net);
    if network.value_conflict {
        return Some((wire_sprite("conflict", wire.wire_type), 1.0));
    }
    let opacity = if is_truthy_item(network.current_value.as_ref()) {
        1.0
    } else {
        0.5
    };
    Some((wire_sprite(wire.variant.name(), wire.wire_type), opacity))
}

/// `getSilhouetteColor(variant, rotationVariant)`.
pub fn silhouette_color(
    theme: &Theme,
    meta: MetaBuilding,
    variant: Variant,
    rotation_variant: u8,
) -> u32 {
    match meta {
        MetaBuilding::Belt => theme.overview_belt,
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
        MetaBuilding::Wire => 0x61ef6f,
        MetaBuilding::ConstantSignal => 0x2b84fd,
        MetaBuilding::LogicGate => match variant {
            Variant::Xor => 0xf4a241,
            Variant::Or => 0xf4d041,
            Variant::Not => 0xf44184,
            _ => 0xf48d41,
        },
        MetaBuilding::Lever => 0x1a678b,
        MetaBuilding::Filter => 0xc45c2e,
        MetaBuilding::WireTunnel => 0x777a86,
        MetaBuilding::Display => 0xaaaaaa,
        MetaBuilding::VirtualProcessor => match variant {
            Variant::Rotator => 0x7dc6cd,
            Variant::Unstacker | Variant::Stacker => 0x9fcd7d,
            Variant::Painter => 0xcd9b7d,
            _ => 0x7dcda2,
        },
        MetaBuilding::Reader => 0x25fff2,
        MetaBuilding::Transistor => 0xbc3a61,
        MetaBuilding::Analyzer => 0x3a52bc,
        MetaBuilding::Comparator => 0x823cab,
        MetaBuilding::ItemProducer => 0xb37dcd,
        MetaBuilding::ConstantProducer => 0xbfd630,
        MetaBuilding::GoalAcceptor => 0xce418a,
        MetaBuilding::Block => 0x333333,
    }
}

/// `MapChunkView.drawSingleWiresOverviewTile`: the rectangles a tile's
/// silhouette fills, in tile units (0..1 from the tile's corner), and its
/// `getSilhouetteColor`.
pub fn wires_overview_tile(theme: &Theme, entity: &Entity) -> (Vec<[f32; 4]>, u32) {
    let data = building_data(entity.static_map.code);
    let color = silhouette_color(theme, data.meta, data.variant, data.rotation_variant);
    let third = 1.0 / CHUNK_OVERLAY_RES as f32;
    let rects = match overlay_matrix(entity) {
        Some(matrix) => (0..9)
            .filter(|i| matrix[*i] != 0)
            .map(|i| [(i % 3) as f32 * third, (i / 3) as f32 * third, third, third])
            .collect(),
        None => vec![[0.0, 0.0, 1.0, 1.0]],
    };
    (rects, color)
}

type Matrix = [u8; 9];

/// `BeltUnderlaysSystem.checkIsAcceptorConnected(tile, fromDirection)`.
fn acceptor_connected(world: &World, tile: shapez_sim::TileVec, from: Direction) -> bool {
    let Some(id) = world.map.layer_content_xy(tile.x, tile.y, Layer::Regular) else {
        return false;
    };
    let entity = live(world, id);
    let sm = &entity.static_map;
    if entity.belt.is_some() {
        return sm.local_direction_to_world(Direction::Bottom) == from;
    }
    entity.item_acceptor.as_ref().is_some_and(|acceptor| {
        acceptor.slots.iter().any(|slot| {
            sm.local_tile_to_world(slot.pos) == tile
                && sm.local_direction_to_world(slot.direction) == from
        })
    })
}

/// `BeltUnderlaysSystem.checkIsEjectorConnected(tile, toDirection)`.
fn ejector_connected(world: &World, tile: shapez_sim::TileVec, to: Direction) -> bool {
    let Some(id) = world.map.layer_content_xy(tile.x, tile.y, Layer::Regular) else {
        return false;
    };
    let entity = live(world, id);
    let sm = &entity.static_map;
    if let Some(belt) = entity.belt {
        return sm.local_direction_to_world(belt.direction) == to;
    }
    entity.item_ejector.as_ref().is_some_and(|ejector| {
        ejector.slots.iter().any(|slot| {
            sm.local_tile_to_world(slot.pos) == tile
                && sm.local_direction_to_world(slot.direction) == to
        })
    })
}

/// `computeBeltUnderlayType` for the underlay tile at `pos` facing
/// `direction` (world): the part of the belt sprite drawn, as (y, height)
/// of the tile, or `None` when neither side is connected.
pub fn belt_underlay_clip(
    world: &World,
    pos: shapez_sim::TileVec,
    direction: Direction,
) -> Option<(f32, f32)> {
    let v = direction.to_vector();
    let top = acceptor_connected(
        world,
        shapez_sim::TileVec::new(pos.x + v.x, pos.y + v.y),
        direction.inverted(),
    );
    let bottom = ejector_connected(
        world,
        shapez_sim::TileVec::new(pos.x - v.x, pos.y - v.y),
        direction,
    );
    // `enumUnderlayTypeToClipRect`.
    match (top, bottom) {
        (true, true) => Some((0.0, 1.0)),
        (true, false) => Some((0.0, 0.5)),
        (false, true) => Some((0.5, 0.5)),
        (false, false) => None,
    }
}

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
        (MetaBuilding::Wire, _) => match entity.wire.as_ref()?.wire_type {
            WireType::Forward => [0, 1, 0, 0, 1, 0, 0, 1, 0],
            WireType::Split => [0, 0, 0, 1, 1, 1, 0, 1, 0],
            WireType::Turn => [0, 0, 0, 0, 1, 1, 0, 1, 0],
            WireType::Cross => [0, 1, 0, 1, 1, 1, 0, 1, 0],
        },
        (MetaBuilding::WireTunnel, _) => [0, 1, 0, 1, 1, 1, 0, 1, 0],
        (MetaBuilding::ConstantSignal, _) => [0, 1, 0, 1, 1, 1, 1, 1, 1],
        (MetaBuilding::LogicGate, Variant::Not) => [0, 1, 0, 0, 1, 0, 0, 1, 0],
        (MetaBuilding::LogicGate, _) => [0, 1, 0, 1, 1, 1, 0, 1, 1],
        (MetaBuilding::Reader, _) => [0, 1, 0, 0, 1, 0, 0, 1, 0],
        (MetaBuilding::Transistor, Variant::Mirrored) => [0, 1, 0, 0, 1, 1, 0, 1, 0],
        (MetaBuilding::Transistor, _) => [0, 1, 0, 1, 1, 0, 0, 1, 0],
        (MetaBuilding::Analyzer, _) => [1, 1, 0, 1, 1, 1, 0, 1, 0],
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
    /// `HUDWiresOverlay.currentAlpha`: how far the wires tint has faded in.
    pub wires_alpha: f32,
    pub settings: ViewSettings,
    /// The tile under the mouse (`app.mousePosition`), which the
    /// simplified belts animate.
    pub mouse_tile: Option<(i32, i32)>,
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
        Scene {
            overlay_alpha: 0.0,
            wires_alpha: 0.0,
            settings: ViewSettings::default(),
            mouse_tile: None,
        }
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
        // `HUDWiresOverlay.update`.
        let desired_wires = if world.current_layer == Layer::Wires {
            1.0
        } else {
            0.0
        };
        self.wires_alpha = if world.entities.len() > 5000 {
            desired_wires
        } else {
            self.wires_alpha + (desired_wires - self.wires_alpha) * 0.12
        };
        if self.overlay_alpha < 0.99 {
            let (x0, y0, x1, y1) = visible_chunk_range(camera, 1);
            for cx in x0..=x1 {
                for cy in y0..=y1 {
                    world.map.chunk_or_create(cx, cy);
                }
            }
            // `GoalAcceptorSystem.drawChunk` eases each drawn acceptor's
            // `displayPercentage` toward its fill by a fifth per frame.
            let mut goals = Vec::new();
            for cx in x0..=x1 {
                for cy in y0..=y1 {
                    if let Some(chunk) = world.map.chunk(cx, cy) {
                        goals.extend(chunk.contained_regular.iter().copied());
                    }
                }
            }
            for id in goals {
                if let Some(goal) = world
                    .entities
                    .get_mut(id)
                    .and_then(|e| e.goal_acceptor.as_mut())
                {
                    let fill = (goal.current_delivered_items as f64
                        / shapez_sim::puzzle::GOAL_ACCEPTOR_ITEMS_REQUIRED as f64)
                        .clamp(0.0, 1.0);
                    goal.display_percentage += (fill - goal.display_percentage) * 0.2;
                }
            }
        }
        if self.overlay_alpha > 0.01 {
            let (x0, y0, x1, y1) = visible_chunk_range(camera, CHUNK_AGGREGATE_SIZE);
            for ax in x0..=x1 {
                for ay in y0..=y1 {
                    create_aggregate_chunks(world, ax, ay);
                }
            }
            // The ring just outside the view too, a few aggregates a frame,
            // so a row or column coming into view doesn't create (and then
            // draw) a dozen aggregates' chunks in one frame. A chunk's
            // contents depend only on the seed and its position, so making
            // it early changes nothing.
            let mut budget = AGGREGATES_AHEAD_PER_FRAME;
            for ax in x0 - 1..=x1 + 1 {
                for ay in y0 - 1..=y1 + 1 {
                    if budget == 0 {
                        break;
                    }
                    if !aggregate_chunks_exist(world, ax, ay) {
                        create_aggregate_chunks(world, ax, ay);
                        budget -= 1;
                    }
                }
            }
        }
    }

    /// Draws the world. `realtime` is real seconds since the game started
    /// (`time.realtimeNow()`), which drives the belt animation.
    pub fn draw(&self, canvas: &mut Canvas, world: &World, realtime: f64) {
        let view = WorldView::new(canvas, world);
        let hovered_path = self
            .mouse_tile
            .filter(|_| self.settings.simplified_belts)
            .and_then(|(x, y)| world.map.layer_content_xy(x, y, shapez_sim::Layer::Regular))
            .and_then(|id| world.entities.get(id))
            .and_then(|e| e.belt)
            .and_then(|b| b.assigned_path);
        let mut frame = Frame {
            canvas,
            world,
            visible: view.visible,
            drawn: HashSet::new(),
            settings: self.settings,
            hovered_path,
        };
        if self.overlay_alpha < 0.99 {
            frame.draw_background(realtime);
            frame.draw_belt_items();
            frame.draw_foreground();
            frame.draw_hubs();
            frame.draw_wires_overlay(self.wires_alpha);
            if world.current_layer == Layer::Wires {
                frame.draw_wires_foreground();
            }
        }
        if self.overlay_alpha > 0.01 {
            frame.draw_overlay(self.overlay_alpha);
        }
    }
}

impl Scene {
    /// `HUDScreenshotExporter.doExport`'s drawing: `drawBackground` and
    /// `drawForeground` only (no belt items, hub text or wires).
    pub fn draw_export(&self, canvas: &mut Canvas, world: &World, realtime: f64) {
        let view = WorldView::new(canvas, world);
        let mut frame = Frame {
            canvas,
            world,
            visible: view.visible,
            drawn: HashSet::new(),
            settings: self.settings,
            hovered_path: None,
        };
        frame.draw_background(realtime);
        frame.draw_foreground();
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
    settings: ViewSettings,
    /// With simplified belts, the path under the mouse.
    hovered_path: Option<shapez_sim::PathId>,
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
        self.draw_on_bounds_alpha(sm, region, extrude, 1.0);
    }

    /// [`Frame::draw_on_bounds`] at `globalAlpha = alpha`.
    fn draw_on_bounds_alpha(
        &mut self,
        sm: &StaticMapEntity,
        region: &Region,
        extrude: f32,
        alpha: f32,
    ) {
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
            self.canvas
                .sprite(Space::World, region, rect, Rgba::WHITE.with_alpha(alpha));
        } else {
            let pivot = (wx + HALF_TILE, wy + HALF_TILE);
            let angle = degrees as f32 * PI / 180.0;
            self.canvas.list.sprite_rotated(
                Space::World,
                region,
                rect,
                pivot,
                angle,
                Rgba::WHITE.with_alpha(alpha),
            );
        }
    }

    // ---- 1. Background ------------------------------------------------

    fn draw_background(&mut self, realtime: f64) {
        let v = self.visible;
        self.canvas
            .fill(Space::World, v, self.settings.theme.background);
        // A game mode without resources (the puzzles) always has the grid.
        let resources = self.world.mode.has_resources();
        if self.settings.tile_grid || !resources {
            self.draw_grid();
        }
        // `ZoneSystem.drawChunk` draws once per frame, in the first chunk.
        self.draw_zone();
        for (cx, cy) in self.chunks(1) {
            if resources {
                self.draw_map_resources(cx, cy);
            }
            self.draw_belt_underlays(cx, cy, realtime);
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
        let theme = self.settings.theme;
        let full = 2.0 * theme.grid_line_width;
        let (width, alpha) = if full * ppu >= 1.0 {
            (full, 1.0)
        } else {
            (1.0 / ppu, full * ppu)
        };
        let color = theme.grid_regular.with_alpha(alpha);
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
    /// half alpha (and the chunk border, when shown), then at half alpha
    /// each item unless a building covers it, or in low quality each
    /// patch's item.
    fn draw_map_resources(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let theme = self.settings.theme;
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
                if let Some(color) = theme.resource_background(&item) {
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
        if self.settings.chunk_borders {
            // A one-pixel line on the chunk's 16 px background, scaled up:
            // a tile wide, top and left.
            let (x, y) = (
                chunk.tile_x as f32 * TILE_SIZE,
                chunk.tile_y as f32 * TILE_SIZE,
            );
            let color = theme.chunk_borders.with_alpha(0.5);
            self.canvas
                .fill(Space::World, Rect::new(x, y, CHUNK_WORLD, TILE_SIZE), color);
            self.canvas.fill(
                Space::World,
                Rect::new(x, y + TILE_SIZE, TILE_SIZE, CHUNK_WORLD - TILE_SIZE),
                color,
            );
        }
        if self.settings.low_quality_map_resources {
            let diameter = (40.0 / self.canvas.camera.zoom).min(80.0);
            for patch in &chunk.patches {
                let Some((px, py)) = patch.pos else {
                    continue;
                };
                // Upstream draws at the patch tile's corner, not its center.
                let x = cx as f32 * CHUNK_WORLD + px as f32 * TILE_SIZE;
                let y = cy as f32 * CHUNK_WORLD + py as f32 * TILE_SIZE;
                let item = resource_item(&patch.item);
                let r = diameter / 2.0;
                if Rect::new(x - r, y - r, diameter, diameter).intersects(&self.visible) {
                    self.canvas.item(Space::World, &item, x, y, diameter, 0.5);
                }
            }
            return;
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

    /// `BeltUnderlaysSystem.drawChunk`: the belt running under a balancer
    /// or a reader, its half towards each connected side (the whole tile
    /// when both are). Every underlay tile faces up locally: both tiles of
    /// the 2x1 balancer, the one tile of the merger, splitter and reader.
    fn draw_belt_underlays(&mut self, cx: i32, cy: i32, realtime: f64) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let (tx0, ty0) = (chunk.tile_x, chunk.tile_y);
        // `computeBeltUnderlayType` is cached upstream until a neighbour
        // changes, so working it out each frame gives the same answer.
        let speed = self.world.improvements.belt_base_speed().min(10.0);
        let index = ((realtime * speed * BELT_ANIM_COUNT as f64 * 126.0 / 42.0)
            * ITEM_SPACING_ON_BELTS)
            .floor() as i64;
        let region = self.canvas.assets.sprite(&format!(
            "belt/forward_{}",
            index.rem_euclid(BELT_ANIM_COUNT as i64)
        ));
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            let sm = &entity.static_map;
            let meta = building_data(sm.code).meta;
            if !matches!(meta, MetaBuilding::Balancer | MetaBuilding::Reader) {
                continue;
            }
            for x in 0..sm.tile_size().x {
                let pos = sm.local_tile_to_world(shapez_sim::TileVec::new(x, 0));
                if pos.x < tx0
                    || pos.x >= tx0 + CHUNK_SIZE
                    || pos.y < ty0
                    || pos.y >= ty0 + CHUNK_SIZE
                {
                    continue;
                }
                let (dx, dy) = (pos.x as f32 * TILE_SIZE, pos.y as f32 * TILE_SIZE);
                if !Rect::new(dx, dy, TILE_SIZE, TILE_SIZE).intersects(&self.visible) {
                    continue;
                }
                let direction = sm.local_direction_to_world(Direction::Top);
                let Some(clip) = belt_underlay_clip(self.world, pos, direction) else {
                    continue;
                };
                draws.push((dx, dy, direction, clip));
            }
        }
        for (dx, dy, direction, (cy0, ch)) in draws {
            let [u0, v0, u1, v1] = region.uv;
            let mut part = region;
            part.uv = [u0, v0 + (v1 - v0) * cy0, u1, v0 + (v1 - v0) * (cy0 + ch)];
            let rect = Rect::new(dx, dy + TILE_SIZE * cy0, TILE_SIZE, TILE_SIZE * ch);
            let angle = direction.to_angle().degrees() as f32 * PI / 180.0;
            self.canvas.list.sprite_rotated(
                Space::World,
                &part,
                rect,
                (dx + HALF_TILE, dy + HALF_TILE),
                angle,
                Rgba::WHITE,
            );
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
        let animated = index.rem_euclid(BELT_ANIM_COUNT as i64);
        let ids = chunk.contained_regular.clone();
        for id in ids {
            let entity = live(self.world, id);
            let Some(belt) = entity.belt else {
                continue;
            };
            // Simplified belts only move under the mouse.
            let frame = if self.settings.simplified_belts
                && (self.hovered_path.is_none() || belt.assigned_path != self.hovered_path)
            {
                0
            } else {
                animated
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
        let mut draws_faded = Vec::new();
        // Only paths with a belt in or next to a chunk in view can have an
        // item there (upstream draws a chunk's paths, not all of them).
        // Placing every item of a big factory each frame cost milliseconds.
        let mut in_view: HashSet<shapez_sim::PathId> = HashSet::new();
        let (x0, y0, x1, y1) = visible_chunk_range(&self.canvas.camera, 1);
        for cx in x0 - 1..=x1 + 1 {
            for cy in y0 - 1..=y1 + 1 {
                let Some(chunk) = world.map.chunk(cx, cy) else {
                    continue;
                };
                in_view.extend(
                    chunk
                        .contained_regular
                        .iter()
                        .filter_map(|&id| world.entities.get(id)?.belt?.assigned_path),
                );
            }
        }
        for &path_id in world.belts.path_ids() {
            if !in_view.contains(&path_id) {
                continue;
            }
            let path = world.belts.get(path_id);
            if path.items.is_empty() {
                continue;
            }
            if self.settings.simplified_belts && self.hovered_path != Some(path_id) {
                self.draw_potato_path(path, &mut draws_faded);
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
        for (item, x, y) in draws_faded {
            self.canvas
                .item(Space::World, &item, x, y, DEFAULT_ITEM_DIAMETER, 0.5);
        }
    }

    /// `BeltPath.draw` in potato mode: the first item, faded, on the
    /// middle belt of a path longer than one belt.
    fn draw_potato_path(&self, path: &shapez_sim::BeltPath, out: &mut Vec<(Item, f32, f32)>) {
        if path.entity_path.len() <= 1 {
            return;
        }
        let Some(&(_, item)) = path.items.first() else {
            return;
        };
        let n = path.entity_path.len();
        let median = ((n as f64 / 2.0 - 1.0).round() as usize).min(n - 1);
        let entity = live(self.world, path.entity_path[median]);
        let belt = entity.belt.expect("belt path entity is a belt");
        let progress = if n.is_multiple_of(2) {
            belt.effective_length_tiles()
        } else {
            0.5
        };
        let local = belt.transform_belt_to_local_space(progress);
        let pos = entity.static_map.local_pos_to_world(local);
        let x = pos.x as f32 * TILE_SIZE + HALF_TILE;
        let y = pos.y as f32 * TILE_SIZE + HALF_TILE;
        out.push((item, x, y));
    }

    // ---- 3. Foreground ------------------------------------------------

    fn draw_foreground(&mut self) {
        let chunks = self.chunks(1);
        for &(cx, cy) in &chunks {
            // Simplified belts skip the ejector's floating items.
            if !self.settings.simplified_belts {
                self.draw_ejected_items(cx, cy);
                self.draw_acceptor_animations(cx, cy);
            }
            self.draw_miners(cx, cy);
        }
        for &(cx, cy) in &chunks {
            self.draw_static_entities(cx, cy);
            self.draw_levers(cx, cy);
            self.draw_displays(cx, cy);
            self.draw_storage(cx, cy);
            self.draw_constant_producers(cx, cy);
            self.draw_goal_acceptors(cx, cy);
            self.draw_processor_overlays(cx, cy);
        }
    }

    /// `ZoneSystem.drawChunk`: a 2px outline around the buildable zone and
    /// a veil 40 tiles wide around it.
    fn draw_zone(&mut self) {
        let Some(zone) = self.world.mode.buildable_zone() else {
            return;
        };
        let theme = self.settings.theme;
        let (x, y) = (zone.x as f32 * TILE_SIZE, zone.y as f32 * TILE_SIZE);
        let (w, h) = (zone.w as f32 * TILE_SIZE, zone.h as f32 * TILE_SIZE);
        // `rect(x - 1, y - 1, w + 2, h + 2)` stroked 2 wide.
        let b = theme.zone_border;
        let (ox, oy, ow, oh) = (x - 2.0, y - 2.0, w + 4.0, h + 4.0);
        self.canvas
            .fill(Space::World, Rect::new(ox, oy, ow, 2.0), b);
        self.canvas
            .fill(Space::World, Rect::new(ox, y + h, ow, 2.0), b);
        self.canvas
            .fill(Space::World, Rect::new(ox, oy, 2.0, oh), b);
        self.canvas
            .fill(Space::World, Rect::new(x + w, oy, 2.0, oh), b);
        let pad = 40.0 * TILE_SIZE;
        let c = theme.zone_outer;
        let wide = 2.0 * pad + w + 2.0 * TILE_SIZE;
        for rect in [
            Rect::new(x + w, y, pad, h),
            Rect::new(x - pad, y, pad, h),
            Rect::new(x - pad - TILE_SIZE, y - pad, wide, pad),
            Rect::new(x - pad - TILE_SIZE, y + h, wide, pad),
        ] {
            self.canvas.fill(Space::World, rect, c);
        }
    }

    /// `ConstantProducerSystem.drawChunk`: the produced item, a tile
    /// toward the back.
    fn draw_constant_producers(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            if !entity.item_producer {
                continue;
            }
            let Some(Some(item)) = entity.constant_signal else {
                continue;
            };
            let (x, y) = entity_center(entity);
            let (dx, dy) = rotate_offset(0.0, 1.0, entity.static_map.rotation);
            draws.push((item, x + dx, y + dy));
        }
        for (item, x, y) in draws {
            self.canvas
                .item(Space::World, &item, x, y, TILE_SIZE * 0.65, 1.0);
        }
    }

    /// `GoalAcceptorSystem.drawChunk`: the wanted item at the back, the
    /// progress arc and the LED (green once enough items came).
    fn draw_goal_acceptors(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            let Some(goal) = &entity.goal_acceptor else {
                continue;
            };
            draws.push((
                goal.item,
                goal.is_satisfied(),
                goal.display_percentage,
                entity_center(entity),
                entity.static_map.rotation,
            ));
        }
        let scale = (self.canvas.pixels_per_unit(Space::World).ceil() as u32).clamp(1, 8);
        for (item, valid, percentage, (x, y), rotation) in draws {
            if let Some(item) = item {
                let (dx, dy) = rotate_offset(0.0, -1.8, rotation);
                self.canvas
                    .item(Space::World, &item, x + dx, y + dy, TILE_SIZE * 0.65, 1.0);
            }
            let angle = rotation.degrees() as f32 * PI / 180.0;
            // The arc's picture covers its circle around (0.25, -1.5).
            let q = (percentage.clamp(0.0, 1.0) * 512.0).round() as u32;
            let key = format!("goal_arc/{q}/{scale}");
            let region = self
                .canvas
                .assets
                .cached(&key, || goal_arc_image(q as f32 / 512.0, scale));
            let half = GOAL_ARC_HALF;
            self.canvas.list.sprite_rotated(
                Space::World,
                &region,
                Rect::new(x + 0.25 - half, y - 1.5 - half, 2.0 * half, 2.0 * half),
                (x, y),
                angle,
                Rgba::WHITE,
            );
            let key = format!("goal_led/{valid}/{scale}");
            let region = self
                .canvas
                .assets
                .cached(&key, || goal_led_image(valid, scale));
            let half = GOAL_LED_HALF;
            self.canvas.list.sprite_rotated(
                Space::World,
                &region,
                Rect::new(x + 10.0 - half, y + 11.8 - half, 2.0 * half, 2.0 * half),
                (x, y),
                angle,
                Rgba::WHITE,
            );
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

    /// `ItemAcceptorSystem.drawChunk`: items handed to a building sliding
    /// the last half tile into it.
    fn draw_acceptor_animations(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let (tx0, ty0) = (chunk.tile_x, chunk.tile_y);
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            let Some(acceptor) = &entity.item_acceptor else {
                continue;
            };
            let Some(anims) = self.world.acceptor_animations.by_entity.get(&id) else {
                continue;
            };
            let sm = &entity.static_map;
            for anim in anims {
                let slot = &acceptor.slots[anim.slot_index];
                let real = sm.local_tile_to_world(slot.pos);
                if real.x < tx0
                    || real.x >= tx0 + CHUNK_SIZE
                    || real.y < ty0
                    || real.y >= ty0 + CHUNK_SIZE
                {
                    continue;
                }
                let fade = sm.local_direction_to_world(anim.direction).to_vector();
                let shift = anim.anim_progress / 2.0 - 0.5;
                let x = (real.x as f64 - fade.x as f64 * shift + 0.5) as f32 * TILE_SIZE;
                let y = (real.y as f64 - fade.y as f64 * shift + 0.5) as f32 * TILE_SIZE;
                draws.push((anim.item, x, y));
            }
        }
        for (item, x, y) in draws {
            // `drawItemCenteredClipped`.
            if self.visible_circle(x, y, DEFAULT_ITEM_DIAMETER / 2.0) {
                self.canvas
                    .item(Space::World, &item, x, y, DEFAULT_ITEM_DIAMETER, 1.0);
            }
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
            if let Some(color) = self.settings.theme.resource_background(&item) {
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
            let Some(name) = static_sprite(entity) else {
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
                GAME_CANVAS_BOLD,
                Rgba::hex(0x64666e).with_alpha(alpha),
                Align::Center,
            );
        }
    }

    /// `LeverSystem.drawChunk`: the lever, up or down.
    fn draw_levers(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let ids = chunk.contained_regular.clone();
        for id in ids {
            let entity = live(self.world, id);
            let Some(toggled) = entity.lever else {
                continue;
            };
            let key = if toggled {
                "wires/lever_on"
            } else {
                "buildings/lever"
            };
            let region = self.canvas.assets.sprite(key);
            let sm = entity.static_map;
            self.draw_on_bounds(&sm, &region, 0.0);
        }
    }

    /// `DisplaySystem.drawChunk`: what a display's network carries, as a
    /// colored square or a shape (`getDisplayItem`).
    fn draw_displays(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            if !entity.display {
                continue;
            }
            let Some(pins) = &entity.wired_pins else {
                continue;
            };
            let Some(network) = self.world.wires.slot_network(pins, 0) else {
                continue;
            };
            if !network.has_value() {
                continue;
            }
            let shown = match network.current_value {
                Some(Item::Boolean(true)) => Some(Item::Color(Color::White)),
                Some(Item::Color(Color::Uncolored)) | Some(Item::Boolean(false)) => None,
                other => other,
            };
            if let Some(item) = shown {
                draws.push((entity.static_map.origin, item));
            }
        }
        for (origin, item) in draws {
            let x = (origin.x as f32 + 0.5) * TILE_SIZE;
            let y = (origin.y as f32 + 0.5) * TILE_SIZE;
            match item {
                Item::Color(color) => {
                    let key = format!("wires/display/{}", color.name());
                    self.canvas
                        .named_centered(Space::World, &key, x, y, TILE_SIZE, 1.0);
                }
                Item::Shape(shape) => {
                    if self.visible_circle(x, y, 15.0) {
                        self.canvas.shape(Space::World, &shape, x, y, 30.0, 1.0);
                    }
                }
                Item::Boolean(_) => {}
            }
        }
    }

    /// `visibleRect.containsCircle(x, y, radius)`.
    fn visible_circle(&self, x: f32, y: f32, radius: f32) -> bool {
        let v = self.visible;
        x + radius >= v.x && x - radius <= v.x + v.w && y + radius >= v.y && y - radius <= v.y + v.h
    }

    /// `ItemProcessorOverlaysSystem.drawChunk`: the quad painter's and the
    /// filter's pulsing "disconnected" or "disabled" icon, and the belt
    /// reader's plate with its throughput.
    fn draw_processor_overlays(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        enum Overlay {
            Requirement { connected: bool },
            Reader(f64),
        }
        let mut draws = Vec::new();
        for &id in &chunk.contained_regular {
            let entity = live(self.world, id);
            let quad = entity.item_processor.as_ref().is_some_and(|p| {
                p.processing_requirement == Some(ProcessingRequirement::PainterQuad)
            });
            let reader = entity.belt_reader.as_ref();
            let filter = entity.item_processor.is_none() && entity.filter.is_some();
            if !quad && reader.is_none() && !filter {
                continue;
            }
            if !self.drawn.insert((2, id.0)) {
                continue;
            }
            let origin = entity.static_map.origin;
            if quad || filter {
                // `drawConnectedSlotRequirement`, `drawIfFalse` for the
                // painter only.
                let mut connected = false;
                let mut hidden = false;
                if let Some(pins) = &entity.wired_pins {
                    for i in 0..pins.slots.len() {
                        let Some(network) = self.world.wires.slot_network(pins, i) else {
                            continue;
                        };
                        if network.has_value() {
                            connected = true;
                            if is_truthy_item(network.current_value.as_ref()) || filter {
                                hidden = true;
                                break;
                            }
                        }
                    }
                }
                if !hidden {
                    draws.push((origin, Overlay::Requirement { connected }));
                }
            }
            if let Some(reader) = reader {
                draws.push((origin, Overlay::Reader(reader.last_throughput)));
            }
        }
        let pulse = smooth_pulse(self.world.time.now()) as f32;
        for (origin, overlay) in draws {
            let x = (origin.x as f32 + 0.5) * TILE_SIZE;
            let y = (origin.y as f32 + 0.5) * TILE_SIZE;
            match overlay {
                Overlay::Requirement { connected } => {
                    let key = if connected {
                        "misc/processor_disabled"
                    } else {
                        "misc/processor_disconnected"
                    };
                    self.canvas.named_centered(
                        Space::World,
                        key,
                        x,
                        y,
                        TILE_SIZE * (0.7 + 0.2 * pulse),
                        0.6 + 0.4 * pulse,
                    );
                }
                Overlay::Reader(throughput) => {
                    self.canvas.named_centered(
                        Space::World,
                        "misc/reader_overlay",
                        x,
                        y,
                        TILE_SIZE,
                        1.0,
                    );
                    let text = format!("{}", crate::format::round1_digit(throughput))
                        .replace('.', &crate::translations::t("global.decimalSeparator"));
                    self.canvas.text(
                        Space::World,
                        &text,
                        x,
                        (origin.y as f32 + 0.62) * TILE_SIZE,
                        10.0,
                        GAME_CANVAS_BOLD,
                        Rgba::hex(0x333439),
                        Align::Center,
                    );
                }
            }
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
            let s = strings::hub_end_of_demo().to_uppercase();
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
                strings::shapes_per_second().replace("<shapes>", &format_big_number(goal.required));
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
            &strings::hub_level_shortcut(),
            27.0,
            22.0,
            6.0,
            true,
            white,
            Align::Center,
        );

        let deliver = strings::hub_deliver().to_uppercase();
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
        let unlock = strings::hub_to_unlock().to_uppercase();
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

    // ---- 5. Wires ------------------------------------------------------

    /// `HUDWiresOverlay.draw`: an `"overlay"` composite of a teal over the
    /// whole view, then the overlay tile repeated once per tile (or a flat
    /// teal without the tile grid), all at the fade's alpha.
    fn draw_wires_overlay(&mut self, alpha: f32) {
        if alpha < 0.02 {
            return;
        }
        let [vw, vh] = self.canvas.camera.viewport;
        self.canvas.list.backdrop_overlay(
            Rect::new(0.0, 0.0, vw, vh),
            Rgba::from_rgba(50, 200, 150, alpha),
        );
        let v = self.visible;
        if !self.settings.tile_grid {
            self.canvas
                .fill(Space::World, v, Rgba::from_rgba(78, 137, 125, 0.75 * alpha));
            return;
        }
        let region = self.canvas.assets.sprite("wires/overlay_tile");
        let x0 = (v.x / TILE_SIZE).floor() as i32;
        let y0 = (v.y / TILE_SIZE).floor() as i32;
        let x1 = ((v.x + v.w) / TILE_SIZE).ceil() as i32;
        let y1 = ((v.y + v.h) / TILE_SIZE).ceil() as i32;
        let tint = Rgba::WHITE.with_alpha(alpha);
        for ty in y0..y1 {
            for tx in x0..x1 {
                let rect = Rect::new(
                    tx as f32 * TILE_SIZE,
                    ty as f32 * TILE_SIZE,
                    TILE_SIZE,
                    TILE_SIZE,
                );
                self.canvas.sprite(Space::World, &region, rect, tint);
            }
        }
    }

    /// `MapChunkView.drawWiresForegroundLayer` for every visible chunk.
    fn draw_wires_foreground(&mut self) {
        for (cx, cy) in self.chunks(1) {
            let Some(chunk) = self.world.map.chunk(cx, cy) else {
                continue;
            };
            let (tx0, ty0) = (chunk.tile_x, chunk.tile_y);
            let mut grid = Vec::new();
            for y in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    if let Some(id) = chunk.layer_content(tx0 + x, ty0 + y, Layer::Wires) {
                        grid.push(id);
                    }
                }
            }
            // `WireSystem.drawChunk`.
            for &id in &grid {
                let entity = live(self.world, id);
                let Some((key, opacity)) = wire_sprite_and_opacity(self.world, entity) else {
                    continue;
                };
                let region = self.canvas.assets.sprite(&key);
                let sm = entity.static_map;
                self.draw_on_bounds_alpha(&sm, &region, 0.0, opacity);
            }
            // `StaticMapEntitySystem.drawWiresChunk`.
            let mut drawn = HashSet::new();
            for &id in &grid {
                if !drawn.insert(id) {
                    continue;
                }
                let entity = live(self.world, id);
                let Some(name) = static_sprite(entity) else {
                    continue;
                };
                let region = self.canvas.assets.sprite(&format!("buildings/{name}"));
                let sm = entity.static_map;
                self.draw_on_bounds(&sm, &region, 2.0);
            }
            self.draw_pins(cx, cy);
        }
    }

    /// `WiredPinsSystem.drawChunk`: each pin in this chunk and the value it
    /// carries.
    fn draw_pins(&mut self, cx: i32, cy: i32) {
        let Some(chunk) = self.world.map.chunk(cx, cy) else {
            return;
        };
        let (tx0, ty0) = (chunk.tile_x, chunk.tile_y);
        let mut draws = Vec::new();
        for &id in &chunk.contained_entities {
            let entity = live(self.world, id);
            let Some(pins) = &entity.wired_pins else {
                continue;
            };
            let sm = &entity.static_map;
            // `getRenderPins`.
            let render_pins = !matches!(
                building_data(sm.code).meta,
                MetaBuilding::ConstantSignal
                    | MetaBuilding::LogicGate
                    | MetaBuilding::VirtualProcessor
                    | MetaBuilding::Transistor
                    | MetaBuilding::Analyzer
                    | MetaBuilding::Comparator
            );
            for slot in &pins.slots {
                let tile = sm.local_tile_to_world(slot.pos);
                if tile.x < tx0
                    || tile.x >= tx0 + CHUNK_SIZE
                    || tile.y < ty0
                    || tile.y >= ty0 + CHUNK_SIZE
                {
                    continue;
                }
                let x = (tile.x as f32 + 0.5) * TILE_SIZE;
                let y = (tile.y as f32 + 0.5) * TILE_SIZE;
                if !self.visible_circle(x, y, HALF_TILE) {
                    continue;
                }
                let degrees = sm.rotation.degrees() + slot.direction.to_angle().degrees();
                draws.push((
                    x,
                    y,
                    degrees as f32 * PI / 180.0,
                    render_pins.then_some(slot.kind),
                    slot.value,
                ));
            }
        }
        for (x, y, angle, kind, value) in draws {
            if let Some(kind) = kind {
                let key = match kind {
                    PinType::Ejector => "wires/logical_ejector",
                    PinType::Acceptor => "wires/logical_acceptor",
                };
                let region = self.canvas.assets.sprite(key);
                let size = TILE_SIZE + 2.0;
                self.canvas.list.sprite_rotated(
                    Space::World,
                    &region,
                    Rect::new(x - size / 2.0, y - size / 2.0, size, size),
                    (x, y),
                    angle,
                    Rgba::WHITE,
                );
            }
            let Some(value) = value else {
                continue;
            };
            // `new Vector(0, -9.1).rotated(effectiveRotation)`.
            let (ox, oy) = (9.1 * angle.sin(), -9.1 * angle.cos());
            let size = match value {
                Item::Color(_) => 14.0,
                _ => 9.0,
            };
            let (ix, iy) = (x + ox, y + oy);
            // `drawItemCenteredClipped`.
            if self.visible_circle(ix, iy, size / 2.0) {
                self.canvas.item(Space::World, &value, ix, iy, size, 1.0);
            }
        }
    }

    // ---- Overview -----------------------------------------------------

    /// `MapChunkAggregate.drawOverlay` for every visible aggregate: a
    /// 3 px per tile silhouette map, drawn without smoothing, then one item
    /// per shape patch.
    fn draw_overlay(&mut self, alpha: f32) {
        let world = self.world;
        let settings = self.settings;
        let dims = CHUNK_WORLD * CHUNK_AGGREGATE_SIZE as f32;
        let zoom = self.canvas.camera.zoom;
        let wires = world.current_layer == Layer::Wires;
        let key_of = |ax: i32, ay: i32| {
            format!(
                "agg/{ax}/{ay}/{:x}/{}{}{}",
                aggregate_hash(world, ax, ay),
                settings.chunk_borders as u8,
                (settings.theme == Theme::DARK) as u8,
                wires as u8
            )
        };
        self.canvas.assets.next_pool_frame();
        // The ring of aggregates just outside the view, made a few a frame
        // ahead of need: otherwise a whole row or column comes into view at
        // once while panning or zooming out, and making and uploading a
        // dozen (about 0.5 ms and 220 KB each) stalls that frame. Only once
        // the overview is fully in: before that, drawing creates chunks,
        // which would change what these show.
        if alpha >= 0.99 {
            let (x0, y0, x1, y1) = visible_chunk_range(&self.canvas.camera, CHUNK_AGGREGATE_SIZE);
            let mut budget = AGGREGATES_AHEAD_PER_FRAME;
            for ax in x0 - 1..=x1 + 1 {
                for ay in y0 - 1..=y1 + 1 {
                    if (x0..=x1).contains(&ax) && (y0..=y1).contains(&ay) {
                        continue;
                    }
                    // Until `prepare` has made its chunks it would show
                    // something else once it is in view.
                    if !aggregate_chunks_exist(world, ax, ay) {
                        continue;
                    }
                    let key = key_of(ax, ay);
                    if self.canvas.assets.pooled_touch(&key) || budget == 0 {
                        continue;
                    }
                    budget -= 1;
                    self.canvas
                        .assets
                        .pooled(&key, || aggregate_overlay(world, ax, ay, &settings, wires));
                }
            }
        }
        for (ax, ay) in self.chunks(CHUNK_AGGREGATE_SIZE) {
            let key = key_of(ax, ay);
            let region = self
                .canvas
                .assets
                .pooled(&key, || aggregate_overlay(world, ax, ay, &settings, wires));
            let rect = Rect::new(ax as f32 * dims, ay as f32 * dims, dims, dims);
            self.canvas.list.sprite_crisp(
                Space::World,
                &region,
                rect,
                Rgba::WHITE.with_alpha(alpha),
            );

            let scale = settings.map_resources_scale;
            if !wires && scale > 0.05 && zoom > 0.1 {
                let diameter = (70.0 / zoom.powf(0.35)) * (0.2 + 2.0 * scale);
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

/// How many aggregates outside the view [`Frame::draw_overlay`] makes in
/// a frame, ahead of need.
const AGGREGATES_AHEAD_PER_FRAME: usize = 2;

/// Creates the chunks of aggregate `(ax, ay)` (upstream's
/// `MapChunkAggregate` asks for each with `getChunk(x, y, true)`).
fn create_aggregate_chunks(world: &mut World, ax: i32, ay: i32) {
    for dx in 0..CHUNK_AGGREGATE_SIZE {
        for dy in 0..CHUNK_AGGREGATE_SIZE {
            world.map.chunk_or_create(
                ax * CHUNK_AGGREGATE_SIZE + dx,
                ay * CHUNK_AGGREGATE_SIZE + dy,
            );
        }
    }
}

/// Whether every chunk of aggregate `(ax, ay)` exists.
fn aggregate_chunks_exist(world: &World, ax: i32, ay: i32) -> bool {
    (0..CHUNK_AGGREGATE_SIZE).all(|dx| {
        (0..CHUNK_AGGREGATE_SIZE).all(|dy| {
            world
                .map
                .chunk(
                    ax * CHUNK_AGGREGATE_SIZE + dx,
                    ay * CHUNK_AGGREGATE_SIZE + dy,
                )
                .is_some()
        })
    })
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
            for &id in &chunk.contained_entities {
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
fn aggregate_overlay(
    world: &World,
    ax: i32,
    ay: i32,
    settings: &ViewSettings,
    wires: bool,
) -> Image {
    let theme = &settings.theme;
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
                theme.overview_empty
            } else {
                theme.overview_filled
            };
            fill(&mut image, xoffs, yoffs, chunk_px, chunk_px, base);
            if settings.chunk_borders {
                let [r, g, b, a] = theme.chunk_borders.0;
                let mut blend = |x: u32, y: u32| {
                    let i = ((y * size + x) * 4) as usize;
                    for (c, v) in [r, g, b].into_iter().enumerate() {
                        let dst = image.data[i + c] as f32 / 255.0;
                        image.data[i + c] = ((v * a + dst * (1.0 - a)) * 255.0).round() as u8;
                    }
                };
                for x in 0..chunk_px {
                    blend(xoffs + x, yoffs);
                }
                for y in 1..chunk_px {
                    blend(xoffs, yoffs + y);
                }
            }
            for x in 0..CHUNK_SIZE {
                for y in 0..CHUNK_SIZE {
                    let (tx, ty) = (chunk.tile_x + x, chunk.tile_y + y);
                    let (px, py) = (xoffs + x as u32 * res, yoffs + y as u32 * res);
                    let lower = chunk
                        .lower_layer_at(tx, ty)
                        .map(resource_item)
                        .and_then(|i| theme.resource_background(&i));
                    if let Some(id) = chunk.layer_content(tx, ty, Layer::Regular) {
                        let entity = world.entities.get(id).expect("live entity");
                        let data = building_data(entity.static_map.code);
                        let color =
                            silhouette_color(theme, data.meta, data.variant, data.rotation_variant);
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
            if wires {
                // The wires tint, then every wires-layer tile on it.
                let [r, g, b, a] = theme.wires_overlay.0;
                for y in yoffs..yoffs + chunk_px {
                    for x in xoffs..xoffs + chunk_px {
                        let i = ((y * size + x) * 4) as usize;
                        for (c, v) in [r, g, b].into_iter().enumerate() {
                            let dst = image.data[i + c] as f32 / 255.0;
                            image.data[i + c] = ((v * a + dst * (1.0 - a)) * 255.0).round() as u8;
                        }
                    }
                }
                for x in 0..CHUNK_SIZE {
                    for y in 0..CHUNK_SIZE {
                        let (tx, ty) = (chunk.tile_x + x, chunk.tile_y + y);
                        let Some(id) = chunk.layer_content(tx, ty, Layer::Wires) else {
                            continue;
                        };
                        let entity = world.entities.get(id).expect("live entity");
                        let (px, py) = (xoffs + x as u32 * res, yoffs + y as u32 * res);
                        let data = building_data(entity.static_map.code);
                        let color =
                            silhouette_color(theme, data.meta, data.variant, data.rotation_variant);
                        match overlay_matrix(entity) {
                            Some(matrix) => {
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
                    }
                }
            }
        }
    }
    image
}

/// The center of an entity's tile bounds in world pixels.
fn entity_center(entity: &Entity) -> (f32, f32) {
    let b = entity.static_map.tile_space_bounds();
    (
        (b.x as f32 + b.w as f32 / 2.0) * TILE_SIZE,
        (b.y as f32 + b.h as f32 / 2.0) * TILE_SIZE,
    )
}

/// `new Vector(x, y).rotateFastMultipleOf90(rotation)`: the puzzle
/// systems' `localOffset`, which they add to the center in world pixels.
fn rotate_offset(x: f32, y: f32, rotation: Rotation) -> (f32, f32) {
    match rotation.degrees() {
        90 => (-y, x),
        180 => (-x, -y),
        270 => (y, -x),
        _ => (x, y),
    }
}

/// Half the side of the goal acceptor's arc picture, in world pixels: the
/// outer radius, half the stroke and a pixel to spare.
const GOAL_ARC_HALF: f32 = 17.0;
/// Half the side of its LED picture.
const GOAL_LED_HALF: f32 = 6.5;

/// A path's points along a canvas `arc(cx, cy, r, from, to)` (angles from
/// +x toward +y, the way `to` lies), every two degrees or so.
fn arc_points(
    pb: &mut tiny_skia::PathBuilder,
    c: (f32, f32),
    r: f32,
    from: f32,
    to: f32,
    first: bool,
) {
    let steps = (((to - from).abs() / (PI / 90.0)).ceil() as usize).max(1);
    for i in 0..=steps {
        let a = from + (to - from) * i as f32 / steps as f32;
        let (px, py) = (c.0 + r * a.cos(), c.1 + r * a.sin());
        if first && i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
}

/// The goal acceptor's progress arc at `percentage` (its
/// `displayPercentage`): a ring piece from 0.595 pi over up to 1.82 pi
/// between radii 11.6 and 15.5, filled #8de255 and stroked #64666e, drawn
/// `scale` pixels per world pixel around the arc's center.
fn goal_arc_image(percentage: f32, scale: u32) -> Image {
    let side = (2.0 * GOAL_ARC_HALF * scale as f32) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(side, side).expect("arc pixmap");
    let start = PI * 0.595;
    let end = start + percentage * PI * 1.82;
    let mut pb = tiny_skia::PathBuilder::new();
    let c = (GOAL_ARC_HALF, GOAL_ARC_HALF);
    arc_points(&mut pb, c, 11.6, start, end, true);
    arc_points(&mut pb, c, 15.5, end, start, false);
    pb.close();
    let path = pb.finish().expect("arc path");
    let t = tiny_skia::Transform::from_scale(scale as f32, scale as f32);
    let mut paint = tiny_skia::Paint {
        anti_alias: true,
        ..Default::default()
    };
    paint.set_color_rgba8(0x8d, 0xe2, 0x55, 255);
    pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, t, None);
    paint.set_color_rgba8(0x64, 0x66, 0x6e, 255);
    let stroke = tiny_skia::Stroke {
        width: 1.0,
        line_cap: tiny_skia::LineCap::Round,
        ..Default::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, t, None);
    Image {
        width: side,
        height: side,
        data: pixmap.take(),
    }
}

/// The goal acceptor's LED: a circle of radius 5, #8de255 when satisfied
/// and #ff666a otherwise, stroked 1.2 wide in #64666e.
fn goal_led_image(valid: bool, scale: u32) -> Image {
    let side = (2.0 * GOAL_LED_HALF * scale as f32) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(side, side).expect("led pixmap");
    let path =
        tiny_skia::PathBuilder::from_circle(GOAL_LED_HALF, GOAL_LED_HALF, 5.0).expect("led path");
    let t = tiny_skia::Transform::from_scale(scale as f32, scale as f32);
    let mut paint = tiny_skia::Paint {
        anti_alias: true,
        ..Default::default()
    };
    if valid {
        paint.set_color_rgba8(0x8d, 0xe2, 0x55, 255);
    } else {
        paint.set_color_rgba8(0xff, 0x66, 0x6a, 255);
    }
    pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, t, None);
    paint.set_color_rgba8(0x64, 0x66, 0x6e, 255);
    let stroke = tiny_skia::Stroke {
        width: 1.2,
        ..Default::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, t, None);
    Image {
        width: side,
        height: side,
        data: pixmap.take(),
    }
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
