//! Placing and deleting buildings with the mouse: `HUDBuildingPlacerLogic`
//! (`building_placer_logic.js`) and the drawing half of `HUDBuildingPlacer`
//! (`building_placer.js`).

use std::collections::HashMap;
use std::f32::consts::PI;

use shapez_render::camera::{Camera, TILE_SIZE};
use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba, Space};
use shapez_render::scene::building_sprite;
use shapez_sim::building::{MetaBuilding, Variant, building_data};
use shapez_sim::entity::{Building, Entity, EntityId, SlotPos, UndergroundMode};
use shapez_sim::map::Layer;
use shapez_sim::{Direction, Rotation, TileVec, World};

use crate::audio::{self, Sound};
use crate::input::MouseButton;

/// `globalConfig.mapChunkOverviewMinZoom`: below this zoom the map shows
/// its overview and nothing can be placed.
pub const MAP_OVERVIEW_MIN_ZOOM: f32 = 0.9;

/// The settings the placer reads, at upstream's defaults.
#[derive(Debug, Clone, Copy)]
pub struct PlacerSettings {
    pub always_multiplace: bool,
    pub rotation_by_building: bool,
    pub clear_cursor_on_delete_while_placing: bool,
    pub pick_miner_on_patch: bool,
}

impl Default for PlacerSettings {
    fn default() -> Self {
        PlacerSettings {
            always_multiplace: false,
            rotation_by_building: true,
            clear_cursor_on_delete_while_placing: true,
            pick_miner_on_patch: true,
        }
    }
}

/// Which placement modifiers are held, each by its own (rebindable) key:
/// by default Shift is `lockBeltDirection`, `placeMultiple` and
/// `rotateInverseModifier`, Ctrl `placementDisableAutoOrientation` and Alt
/// `placeInverse`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    /// `lockBeltDirection`.
    pub lock_belt_direction: bool,
    /// `placeMultiple`.
    pub place_multiple: bool,
    /// `rotateInverseModifier`.
    pub rotate_inverse: bool,
    /// `placementDisableAutoOrientation`.
    pub disable_auto_orientation: bool,
    /// `placeInverse`.
    pub place_inverse: bool,
}

/// What the placer did, for sounds and tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlacerEvents {
    pub placed: u32,
    pub deleted: u32,
    /// `entityManuallyPlaced`: the buildings placed by hand, for the
    /// game to follow up (a constant signal asks for its value).
    pub manually_placed: Vec<EntityId>,
}

/// `Math.round`: halves round towards positive infinity.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `(Math.round(Math.degrees(delta.angle()) / 90) * 90 + 360) % 360`, where
/// `Vector.angle()` is `atan2(y, x) + PI / 2` (so up is 0).
fn rotation_of_delta(dx: f64, dy: f64) -> Rotation {
    let degrees = (dy.atan2(dx) + std::f64::consts::FRAC_PI_2).to_degrees();
    let r = (js_round(degrees / 90.0) * 90.0 + 360.0).rem_euclid(360.0);
    Rotation::from_degrees(r as i32).expect("a multiple of 90")
}

/// One step of a direction-locked belt line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathStep {
    pub tile: TileVec,
    pub rotation: Rotation,
}

#[derive(Debug, Clone)]
pub struct Placer {
    pub settings: PlacerSettings,
    /// `currentMetaBuilding`.
    current: Option<MetaBuilding>,
    /// `currentVariant`.
    pub variant: Variant,
    current_base_rotation_general: Rotation,
    preferred_base_rotations: HashMap<MetaBuilding, Rotation>,
    preferred_variants: HashMap<MetaBuilding, Variant>,
    pub currently_dragging: bool,
    pub currently_deleting: bool,
    pub last_drag_tile: Option<TileVec>,
    direction_lock_side: u8,
    direction_lock_side_indeterminate: bool,
    /// Events since the caller last took them.
    pub events: PlacerEvents,
}

/// `getPlacementSound()`: belts and wires have their own.
fn placement_sound(meta: MetaBuilding) -> Sound {
    match meta {
        MetaBuilding::Belt | MetaBuilding::Wire => Sound::PlaceBelt,
        _ => Sound::PlaceBuilding,
    }
}

impl Default for Placer {
    fn default() -> Self {
        Placer::new()
    }
}

impl Placer {
    pub fn new() -> Placer {
        Placer {
            settings: PlacerSettings::default(),
            current: None,
            variant: Variant::Default,
            current_base_rotation_general: Rotation::R0,
            preferred_base_rotations: HashMap::new(),
            preferred_variants: HashMap::new(),
            currently_dragging: false,
            currently_deleting: false,
            last_drag_tile: None,
            direction_lock_side: 0,
            direction_lock_side_indeterminate: true,
            events: PlacerEvents::default(),
        }
    }

    /// The selected building.
    pub fn current(&self) -> Option<MetaBuilding> {
        self.current
    }

    /// `currentBaseRotation` (getter).
    pub fn base_rotation(&self) -> Rotation {
        if !self.settings.rotation_by_building {
            return self.current_base_rotation_general;
        }
        self.current
            .and_then(|m| self.preferred_base_rotations.get(&m).copied())
            .unwrap_or(self.current_base_rotation_general)
    }

    /// `currentBaseRotation` (setter).
    pub fn set_base_rotation(&mut self, rotation: Rotation) {
        if !self.settings.rotation_by_building {
            self.current_base_rotation_general = rotation;
        } else if let Some(m) = self.current {
            self.preferred_base_rotations.insert(m, rotation);
        } else {
            self.current_base_rotation_general = rotation;
        }
    }

    /// `currentMetaBuilding.set(building)`, which runs
    /// `onSelectedMetaBuildingChanged` only when the value changes.
    pub fn set_current(&mut self, building: Option<MetaBuilding>, world: &World) {
        if self.current == building {
            return;
        }
        self.current = building;
        self.abort_dragging();
        if let Some(meta) = building {
            let available = meta.available_variants(&world.hub_goals);
            self.variant = match self.preferred_variants.get(&meta) {
                Some(v) if available.contains(v) => *v,
                _ => available[0],
            };
        }
    }

    /// `isDirectionLockActive`.
    pub fn is_direction_lock_active(&self, mods: Mods) -> bool {
        self.current.is_some_and(|m| m.has_direction_lock()) && mods.lock_belt_direction
    }

    /// `currentDirectionLockCorner`.
    pub fn direction_lock_corner(&mut self, mouse_tile: TileVec) -> Option<TileVec> {
        let last = self.last_drag_tile?;
        let dx = (last.x - mouse_tile.x).abs();
        let dy = (last.y - mouse_tile.y).abs();
        if dx == 0 && dy == 0 {
            self.direction_lock_side_indeterminate = true;
        } else if self.direction_lock_side_indeterminate {
            self.direction_lock_side_indeterminate = false;
            self.direction_lock_side = if dx <= dy { 0 } else { 1 };
        }
        Some(if self.direction_lock_side == 0 {
            TileVec::new(last.x, mouse_tile.y)
        } else {
            TileVec::new(mouse_tile.x, last.y)
        })
    }

    /// `abortPlacement()`: returns whether something was deselected (the
    /// key was used).
    pub fn abort_placement(&mut self, world: &World) -> bool {
        if self.current.is_some() {
            self.set_current(None, world);
            return true;
        }
        false
    }

    /// `abortDragging()`. Upstream sets `currentlyDragging` to true here;
    /// kept as is.
    pub fn abort_dragging(&mut self) {
        self.currently_dragging = true;
        self.currently_deleting = false;
        self.last_drag_tile = None;
    }

    /// `update()`: called every frame.
    pub fn update(
        &mut self,
        world: &mut World,
        camera: &Camera,
        mouse: Option<[f32; 2]>,
        mods: Mods,
        camera_animating: bool,
        blocking_overlay_open: bool,
    ) {
        if blocking_overlay_open {
            self.abort_placement(world);
            return;
        }
        if let Some(pos) = mouse {
            self.mouse_move(world, camera, pos, mods, camera_animating);
        }
        if camera.zoom < MAP_OVERVIEW_MIN_ZOOM && self.current.is_some() {
            self.set_current(None, world);
        }
    }

    /// `tryRotate()`.
    pub fn try_rotate(&mut self, mods: Mods) {
        if self.current.is_some() {
            let step = if mods.rotate_inverse {
                Rotation::R270
            } else {
                Rotation::R90
            };
            self.set_base_rotation(self.base_rotation().plus(step));
        }
    }

    /// `trySetRotate()` (the arrow keys).
    pub fn try_set_rotate(&mut self, rotation: Rotation) {
        if self.current.is_some() {
            self.set_base_rotation(rotation);
        }
    }

    /// `cycleVariants()`.
    pub fn cycle_variants(&mut self, world: &World, mods: Mods) {
        let Some(meta) = self.current else {
            self.variant = Variant::Default;
            return;
        };
        let available = meta.available_variants(&world.hub_goals);
        let index = available
            .iter()
            .position(|&v| v == self.variant)
            .unwrap_or(0) as i64;
        let dir = if mods.rotate_inverse { -1 } else { 1 };
        let new = available[(index + dir).rem_euclid(available.len() as i64) as usize];
        self.set_variant(new);
    }

    /// `setVariant(variant)`.
    pub fn set_variant(&mut self, variant: Variant) {
        self.variant = variant;
        if let Some(m) = self.current {
            self.preferred_variants.insert(m, variant);
        }
    }

    /// `switchDirectionLockSide()`.
    pub fn switch_direction_lock_side(&mut self) {
        self.direction_lock_side = 1 - self.direction_lock_side;
    }

    /// `checkForDirectionLockSwitch`: releasing `lockBeltDirection` aborts
    /// any drag.
    pub fn on_direction_lock_released(&mut self) {
        self.abort_dragging();
    }

    /// `deleteBelowCursor()`.
    fn delete_below_cursor(&mut self, world: &mut World, tile: TileVec) -> bool {
        if let Some(contents) = world
            .map
            .layer_content_xy(tile.x, tile.y, world.current_layer)
            && world.try_delete_building(contents)
        {
            self.events.deleted += 1;
            audio::play_ui(Sound::DestroyBuilding);
            return true;
        }
        false
    }

    /// `startPipette()`.
    pub fn pipette(&mut self, world: &mut World, camera: &Camera, mouse: Option<[f32; 2]>) {
        if camera.zoom < MAP_OVERVIEW_MIN_ZOOM {
            return;
        }
        let Some(m) = mouse else { return };
        let (tx, ty) = camera.screen_to_tile(m[0], m[1]);
        let Some(contents) = world.map.layer_content_xy(tx, ty, world.current_layer) else {
            let below = world.map.lower_layer_content_xy(tx, ty);
            if below.is_some()
                && self.settings.pick_miner_on_patch
                && world.current_layer == Layer::Regular
            {
                self.set_current(Some(MetaBuilding::Miner), world);
                if world
                    .hub_goals
                    .is_reward_unlocked(shapez_sim::Reward::MinerChainable)
                {
                    self.variant = Variant::Chainable;
                }
            } else {
                self.set_current(None, world);
            }
            return;
        };
        let entity = world.entities.get(contents).expect("map entity");
        let data = building_data(entity.static_map.code);
        let rotation = entity.static_map.rotation;
        if data.meta == MetaBuilding::Hub {
            self.set_current(None, world);
            return;
        }
        // Excluded buildings (the puzzle modes' hidden ones) can't be picked.
        if world.mode.is_building_excluded(data.meta) {
            self.set_current(None, world);
            return;
        }
        if self.current == Some(data.meta) && data.variant == self.variant {
            self.set_current(None, world);
            return;
        }
        self.set_current(Some(data.meta), world);
        self.variant = data.variant;
        self.set_base_rotation(rotation);
    }

    /// `tryPlaceCurrentBuildingAt(tile)`.
    pub fn try_place_at(
        &mut self,
        world: &mut World,
        camera: &Camera,
        tile: TileVec,
        mods: Mods,
    ) -> bool {
        if camera.zoom < MAP_OVERVIEW_MIN_ZOOM {
            return false;
        }
        let Some(meta) = self.current else {
            return false;
        };
        let Some(uid) =
            world.place_building_like_player(meta, tile, self.base_rotation(), self.variant)
        else {
            return false;
        };
        self.events.placed += 1;
        self.events.manually_placed.push(uid);
        // getFlipOrientationAfterPlacement: only tunnels.
        if meta == MetaBuilding::UndergroundBelt && !mods.disable_auto_orientation {
            self.set_base_rotation(self.base_rotation().plus(Rotation::R180));
        }
        if !meta.stays_in_placement_mode()
            && !mods.place_multiple
            && !self.settings.always_multiplace
        {
            self.set_current(None, world);
        }
        true
    }

    /// `executeDirectionLockedPlacement()`.
    fn execute_direction_locked_placement(
        &mut self,
        world: &mut World,
        camera: &Camera,
        mouse: Option<[f32; 2]>,
        mods: Mods,
    ) {
        let Some(meta) = self.current else {
            return;
        };
        let path = self.direction_lock_path(camera, mouse, mods);
        let mut anything_placed = false;
        for step in path {
            self.set_base_rotation(step.rotation);
            anything_placed |= self.try_place_at(world, camera, step.tile, mods);
        }
        if anything_placed {
            audio::play_ui(placement_sound(meta));
        }
    }

    /// `computeDirectionLockPath()`.
    pub fn direction_lock_path(
        &mut self,
        camera: &Camera,
        mouse: Option<[f32; 2]>,
        mods: Mods,
    ) -> Vec<PathStep> {
        let Some(m) = mouse else {
            return Vec::new();
        };
        let (tx, ty) = camera.screen_to_tile(m[0], m[1]);
        let mouse_tile = TileVec::new(tx, ty);
        let Some(mut start) = self.last_drag_tile else {
            return Vec::new();
        };
        let mut end = mouse_tile;
        if mods.place_inverse {
            std::mem::swap(&mut start, &mut end);
        }
        let corner = self
            .direction_lock_corner(mouse_tile)
            .expect("dragging, so there is a corner");
        let mut result = Vec::new();

        // normalize().round() of an axis-aligned vector, and its length.
        let unit = |dx: i32, dy: i32| -> (f64, f64, i32) {
            let (dx, dy) = (dx as f64, dy as f64);
            let len = dx.hypot(dy);
            let n = len.max(1e-5);
            (js_round(dx / n), js_round(dy / n), js_round(len) as i32)
        };

        let (ux, uy, length_to_corner) = unit(corner.x - start.x, corner.y - start.y);
        let mut rotation = rotation_of_delta(ux, uy);
        let mut pos = start;
        for _ in 0..length_to_corner.max(0) {
            result.push(PathStep {
                tile: pos,
                rotation,
            });
            pos = TileVec::new(pos.x + ux as i32, pos.y + uy as i32);
        }
        let (vx, vy, length_from_corner) = unit(end.x - corner.x, end.y - corner.y);
        if length_from_corner > 0 {
            rotation = rotation_of_delta(vx, vy);
            for _ in 0..length_from_corner + 1 {
                result.push(PathStep {
                    tile: pos,
                    rotation,
                });
                pos = TileVec::new(pos.x + vx as i32, pos.y + vy as i32);
            }
        } else {
            result.push(PathStep {
                tile: pos,
                rotation,
            });
        }
        result
    }

    /// `onMouseDown(pos, button)` (the camera's `downPreHandler`): returns
    /// true when the press was taken (`STOP_PROPAGATION`).
    pub fn mouse_down(
        &mut self,
        world: &mut World,
        camera: &Camera,
        pos: [f32; 2],
        button: MouseButton,
        mods: Mods,
    ) -> bool {
        if camera.zoom < MAP_OVERVIEW_MIN_ZOOM {
            return false;
        }
        let (tx, ty) = camera.screen_to_tile(pos[0], pos[1]);
        let tile = TileVec::new(tx, ty);
        if let (MouseButton::Left, Some(meta)) = (button, self.current) {
            self.currently_dragging = true;
            self.currently_deleting = false;
            self.last_drag_tile = Some(tile);
            if !self.is_direction_lock_active(mods) && self.try_place_at(world, camera, tile, mods)
            {
                audio::play_ui(placement_sound(meta));
            }
            return true;
        }
        if button == MouseButton::Right
            && (self.current.is_none() || !self.settings.clear_cursor_on_delete_while_placing)
        {
            self.currently_dragging = true;
            self.currently_deleting = true;
            self.last_drag_tile = Some(tile);
            if self.delete_below_cursor(world, tile) {
                return true;
            }
        }
        if button == MouseButton::Right && self.current.is_some() {
            self.set_current(None, world);
        }
        false
    }

    /// `onMouseMove(pos)` (the camera's `movePreHandler`, also called each
    /// frame from `update`): returns true when the move was taken.
    pub fn mouse_move(
        &mut self,
        world: &mut World,
        camera: &Camera,
        pos: [f32; 2],
        mods: Mods,
        camera_animating: bool,
    ) -> bool {
        if camera.zoom < MAP_OVERVIEW_MIN_ZOOM {
            return false;
        }
        if self.is_direction_lock_active(mods) {
            return false;
        }
        let Some(old) = self.last_drag_tile else {
            return false;
        };
        if self.current.is_none() && !self.currently_deleting {
            return false;
        }
        let (tx, ty) = camera.screen_to_tile(pos[0], pos[1]);
        let new = TileVec::new(tx, ty);
        if camera_animating {
            self.last_drag_tile = Some(new);
            return false;
        }
        if old != new {
            let meta = self.current;
            if let Some(meta) = meta
                && meta.rotates_automatically_while_placing()
                && !mods.disable_auto_orientation
            {
                let mut r = rotation_of_delta((new.x - old.x) as f64, (new.y - old.y) as f64);
                if mods.place_inverse {
                    r = r.plus(Rotation::R180);
                }
                self.set_base_rotation(r);
            }
            // Bresenham
            let (mut x0, mut y0, x1, y1) = (old.x, old.y, new.x, new.y);
            let dx = (x1 - x0).abs();
            let dy = (y1 - y0).abs();
            let sx = if x0 < x1 { 1 } else { -1 };
            let sy = if y0 < y1 { 1 } else { -1 };
            let mut err = dx - dy;
            let mut anything_placed = false;
            let mut anything_deleted = false;
            while self.currently_deleting || self.current.is_some() {
                if self.currently_deleting {
                    if let Some(contents) = world.map.layer_content_xy(x0, y0, world.current_layer)
                        && world.try_delete_building(contents)
                    {
                        self.events.deleted += 1;
                        anything_deleted = true;
                    }
                } else {
                    anything_placed |= self.try_place_at(world, camera, TileVec::new(x0, y0), mods);
                }
                if x0 == x1 && y0 == y1 {
                    break;
                }
                let e2 = 2 * err;
                if e2 > -dy {
                    err -= dy;
                    x0 += sx;
                }
                if e2 < dx {
                    err += dx;
                    y0 += sy;
                }
            }
            if let (true, Some(meta)) = (anything_placed, meta) {
                audio::play_ui(placement_sound(meta));
            }
            if anything_deleted {
                audio::play_ui(Sound::DestroyBuilding);
            }
        }
        self.last_drag_tile = Some(new);
        true
    }

    /// `onMouseUp()` (the camera's `upPostHandler`).
    pub fn mouse_up(
        &mut self,
        world: &mut World,
        camera: &Camera,
        mouse: Option<[f32; 2]>,
        mods: Mods,
    ) {
        if camera.zoom < MAP_OVERVIEW_MIN_ZOOM {
            return;
        }
        if self.last_drag_tile.is_some()
            && self.currently_dragging
            && self.is_direction_lock_active(mods)
        {
            self.execute_direction_locked_placement(world, camera, mouse, mods);
        }
        self.abort_dragging();
    }

    // ---- drawing (`HUDBuildingPlacer.draw`) -----------------------------

    /// The placement preview: the direction lock, or the building under
    /// the cursor with its slot arrows.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        world: &World,
        mouse: Option<[f32; 2]>,
        mods: Mods,
        realtime: f64,
    ) {
        if canvas.camera.zoom < MAP_OVERVIEW_MIN_ZOOM || self.current.is_none() {
            return;
        }
        let Some(m) = mouse else { return };
        if self.is_direction_lock_active(mods) {
            self.draw_direction_lock(canvas, world, m, mods, realtime);
        } else {
            self.draw_regular_placement(canvas, world, m);
        }
    }

    /// A fake entity of the current building at `tile` (the placer's
    /// `fakeEntity` after syncing rotation and variant).
    fn fake_entity(&self, world: &World, tile: TileVec) -> (Building, u8) {
        let meta = self.current.expect("a building is selected");
        let (rotation, rotation_variant) = meta
            .compute_optimal_direction_and_rotation_variant_at_tile(
                &world.map,
                &world.entities,
                tile,
                self.base_rotation(),
                self.variant,
            );
        (
            meta.create_entity(
                tile,
                rotation,
                self.base_rotation(),
                rotation_variant,
                self.variant,
            ),
            rotation_variant,
        )
    }

    fn draw_regular_placement(&self, canvas: &mut Canvas, world: &World, mouse: [f32; 2]) {
        let (wx, wy) = canvas.camera.screen_to_world(mouse[0], mouse[1]);
        let tile = TileVec::new(
            (wx / TILE_SIZE).floor() as i32,
            (wy / TILE_SIZE).floor() as i32,
        );
        let (entity, rotation_variant) = self.fake_entity(world, tile);
        // `connectedEntities`: a green line to the underground belt this one
        // would pair with.
        if let Some(other) = self.connected_underground(world, tile) {
            let b = other.static_map.tile_space_bounds();
            let (ex, ey) = (
                (b.x as f32 + b.w as f32 / 2.0) * TILE_SIZE,
                (b.y as f32 + b.h as f32 / 2.0) * TILE_SIZE,
            );
            let (sx, sy) = (
                (tile.x as f32 + 0.5) * TILE_SIZE,
                (tile.y as f32 + 0.5) * TILE_SIZE,
            );
            let len = ((ex - sx).powi(2) + (ey - sy).powi(2)).sqrt();
            if len > 0.0 {
                let (ox, oy) = (
                    (ex - sx) / len * TILE_SIZE * 0.3,
                    (ey - sy) / len * TILE_SIZE * 0.3,
                );
                stroke_polyline(
                    canvas,
                    &[(sx + ox, sy + oy), (ex - ox, ey - oy)],
                    10.0,
                    Rgba::from_rgba(119, 255, 119, 0.6),
                );
            }
        }
        let can_build = world.check_can_place_entity(&entity, true);

        // The bounds: a 1px rounded rectangle, 3px inside the tiles.
        let b = entity.static_map.tile_space_bounds();
        let stroke = if can_build {
            Rgba::from_rgba(56, 235, 111, 0.5)
        } else {
            Rgba::from_rgba(255, 0, 0, 0.2)
        };
        stroke_rounded_rect(
            canvas,
            Rect::new(
                b.x as f32 * TILE_SIZE + 3.0,
                b.y as f32 * TILE_SIZE + 3.0,
                b.w as f32 * TILE_SIZE - 6.0,
                b.h as f32 * TILE_SIZE - 6.0,
            ),
            4.0,
            1.0,
            stroke,
        );

        // The blueprint sprite follows the mouse smoothly.
        let key = blueprint_sprite(&entity, rotation_variant);
        let region = canvas.assets.sprite(&key);
        let size = entity.static_map.tile_size();
        let ox = wx - TILE_SIZE / 2.0;
        let oy = wy - TILE_SIZE / 2.0;
        let rect = Rect::new(ox, oy, size.x as f32 * TILE_SIZE, size.y as f32 * TILE_SIZE);
        let degrees = entity.static_map.rotation.degrees();
        let pivot = (ox + TILE_SIZE / 2.0, oy + TILE_SIZE / 2.0);
        canvas.list.sprite_rotated(
            Space::World,
            &region,
            rect,
            pivot,
            degrees as f32 * PI / 180.0,
            Rgba::WHITE,
        );

        if can_build {
            draw_matching_acceptors_and_ejectors(canvas, world, &entity);
        }
    }

    /// The entity `computeOptimalDirectionAndRotationVariantAtTile` returns
    /// as `connectedEntities` for an underground belt at `tile`.
    fn connected_underground<'w>(&self, world: &'w World, tile: TileVec) -> Option<&'w Entity> {
        if self.current != Some(MetaBuilding::UndergroundBelt) {
            return None;
        }
        let rotation = self.base_rotation();
        let tier = if self.variant == Variant::Tier2 { 1 } else { 0 };
        let step = rotation.to_direction().to_vector();
        let target_receiver = rotation.plus(Rotation::R180);
        let mut t = tile;
        for _ in 1..=shapez_sim::entity::UNDERGROUND_BELT_MAX_TILES_BY_TIER[tier as usize] {
            t = TileVec::new(t.x + step.x, t.y + step.y);
            let Some(id) = world.map.layer_content_xy(t.x, t.y, Layer::Regular) else {
                continue;
            };
            let entity = world.entities.get(id).expect("map entity");
            let Some(ub) = world.entities.underground(id) else {
                continue;
            };
            if ub.tier != tier {
                continue;
            }
            let r = entity.static_map.rotation;
            if r == target_receiver {
                return (ub.mode == UndergroundMode::Sender).then_some(entity);
            } else if r == rotation {
                return (ub.mode == UndergroundMode::Receiver).then_some(entity);
            }
        }
        None
    }

    fn draw_direction_lock(
        &mut self,
        canvas: &mut Canvas,
        world: &World,
        mouse: [f32; 2],
        mods: Mods,
        realtime: f64,
    ) {
        const REGULAR: (Rgba, Rgba) = (
            Rgba::from_rgba(74, 237, 134, 1.0),
            Rgba::from_rgba(74, 237, 134, 0.2),
        );
        const ERROR: (Rgba, Rgba) = (
            Rgba::from_rgba(255, 137, 137, 1.0),
            Rgba::from_rgba(255, 137, 137, 0.2),
        );
        let camera = canvas.camera;
        let (wx, wy) = camera.screen_to_world(mouse[0], mouse[1]);
        let Some(last) = self.last_drag_tile else {
            circle(canvas, wx, wy, 4.0, REGULAR.0);
            return;
        };
        let mouse_tile = TileVec::new(
            (wx / TILE_SIZE).floor() as i32,
            (wy / TILE_SIZE).floor() as i32,
        );
        let corner = self.direction_lock_corner(mouse_tile).expect("dragging");
        let center = |t: TileVec| {
            (
                (t.x as f32 + 0.5) * TILE_SIZE,
                (t.y as f32 + 0.5) * TILE_SIZE,
            )
        };
        let start = center(last);
        let end = center(mouse_tile);
        let mid = center(corner);
        let ignore = [last, mouse_tile];
        let obstacle = self.check_for_obstacles(world, last, corner, &ignore)
            || self.check_for_obstacles(world, corner, mouse_tile, &ignore);
        let (color, background) = if obstacle { ERROR } else { REGULAR };

        circle(canvas, wx, wy, 4.0, color);
        circle(canvas, start.0, start.1, 8.0, color);
        stroke_polyline(canvas, &[start, mid, end], 10.0, background);
        circle(canvas, end.0, end.1, 5.0, color);

        let region = canvas.assets.sprite("ui/lock_arrow");
        let path = self.direction_lock_path(&camera, Some(mouse), mods);
        let phase = ((realtime * 1.5) % 1.0).clamp(0.0, 1.0) as f32;
        for step in path.iter().take(path.len().saturating_sub(1)) {
            let (cx, cy) = center(step.tile);
            // drawImage(arrow, -6, -16 - phase * 32 + 16 - 6, 12, 12)
            let rect = Rect::new(cx - 6.0, cy - phase * TILE_SIZE - 6.0, 12.0, 12.0);
            let angle = step.rotation.degrees() as f32 * PI / 180.0;
            canvas
                .list
                .sprite_rotated(Space::World, &region, rect, (cx, cy), angle, color);
        }
    }

    /// `checkForObstales(from, to, ignorePositions)`: whether a 1x1 building
    /// of the current kind can't go somewhere on the straight line.
    fn check_for_obstacles(
        &self,
        world: &World,
        from: TileVec,
        to: TileVec,
        ignore: &[TileVec],
    ) -> bool {
        let meta = self.current.expect("a building is selected");
        let along_y = from.x == to.x;
        let (start, end) = if along_y {
            (from.y.min(to.y), from.y.max(to.y))
        } else {
            (from.x.min(to.x), from.x.max(to.x))
        };
        for i in start..=end {
            let tile = if along_y {
                TileVec::new(from.x, i)
            } else {
                TileVec::new(i, from.y)
            };
            if ignore.contains(&tile) {
                continue;
            }
            let entity = meta.create_entity(tile, Rotation::R0, Rotation::R0, 0, self.variant);
            if !world.check_can_place_entity(&entity, false) {
                return true;
            }
        }
        false
    }
}

/// `getBlueprintSprite(rotationVariant, variant)`.
pub fn blueprint_sprite(entity: &Entity, rotation_variant: u8) -> String {
    if let Some(wire) = entity.wire() {
        // Wires show their regular sprite.
        return shapez_render::scene::wire_sprite(wire.variant.name(), wire.wire_type);
    }
    match building_sprite(entity) {
        Some(name) => format!("blueprints/{name}"),
        None => {
            let side = match rotation_variant {
                1 => "left",
                2 => "right",
                _ => "top",
            };
            format!("blueprints/belt_{side}")
        }
    }
}

/// `drawMatchingAcceptorsAndEjectors`: an arrow at every slot of the
/// preview, red where something blocks it, faint where nothing is there.
fn draw_matching_acceptors_and_ejectors(canvas: &mut Canvas, world: &World, fake: &Building) {
    let sm = fake.static_map;
    let mut acceptors: Vec<SlotPos> = fake
        .item_acceptor
        .as_ref()
        .map(|a| {
            a.slots
                .iter()
                .map(|s| SlotPos {
                    pos: s.pos,
                    direction: s.direction,
                })
                .collect()
        })
        .unwrap_or_default();
    let mut ejectors: Vec<SlotPos> = fake
        .item_ejector
        .as_ref()
        .map(|e| e.layout())
        .unwrap_or_default();
    if let Some(belt) = &fake.belt {
        ejectors.push(belt.fake_ejector_slot());
        acceptors.push(belt.fake_acceptor_slot());
    }
    let offset_shift = 10.0;
    let center = |t: TileVec| {
        (
            (t.x as f32 + 0.5) * TILE_SIZE,
            (t.y as f32 + 0.5) * TILE_SIZE,
        )
    };

    for slot in acceptors {
        let ws_tile = sm.local_tile_to_world(slot.pos);
        let world_dir = sm.local_direction_to_world(slot.direction);
        let v = world_dir.to_vector();
        let source = TileVec::new(ws_tile.x + v.x, ws_tile.y + v.y);
        let (mut blocked, mut connected) = (false, false);
        if let Some(id) = world.map.layer_content_xy(source.x, source.y, fake.layer) {
            let src = world.entities.get(id).expect("map entity");
            let local = src.static_map.world_to_local_tile(ws_tile);
            let ejects_there = world.entities.ejector(id).is_some_and(|e| {
                e.slots.iter().any(|s| {
                    let d = s.direction.to_vector();
                    TileVec::new(s.pos.x + d.x, s.pos.y + d.y) == local
                })
            });
            // Upstream's if / else-if chain, folded.
            connected = ejects_there
                || src.belt.as_ref().is_some_and(|b| {
                    src.static_map.local_direction_to_world(b.direction) == world_dir.inverted()
                });
            blocked = !connected;
        }
        let (x, y) = center(ws_tile);
        slot_arrow(
            canvas,
            blocked,
            connected,
            x,
            y,
            world_dir.inverted(),
            offset_shift + 13.0,
        );
    }

    let fake_miner_chainable = fake.miner.as_ref().is_some_and(|m| m.chainable);
    for slot in ejectors {
        let d = slot.direction.to_vector();
        let ws_tile = sm.local_tile_to_world(TileVec::new(slot.pos.x + d.x, slot.pos.y + d.y));
        let ws_dir = sm.local_direction_to_world(slot.direction);
        let (mut blocked, mut connected) = (false, false);
        if let Some(id) = world.map.layer_content_xy(ws_tile.x, ws_tile.y, fake.layer) {
            let dest = world.entities.get(id).expect("map entity");
            let local_tile = dest.static_map.world_to_local_tile(ws_tile);
            let local_dir = dest.static_map.world_direction_to_local(ws_dir);
            connected = dest
                .item_acceptor
                .as_ref()
                .is_some_and(|a| a.find_matching_slot(local_tile, local_dir).is_some())
                || (dest.belt.is_some() && local_dir == Direction::Top)
                || (fake_miner_chainable && world.entities.miner(id).is_some_and(|m| m.chainable));
            blocked = !connected;
        }
        let (x, y) = center(ws_tile);
        slot_arrow(canvas, blocked, connected, x, y, ws_dir, offset_shift);
    }
}

/// `drawRotatedSprite({ sprite, x, y, angle, size: 13, offsetY })`.
fn slot_arrow(
    canvas: &mut Canvas,
    blocked: bool,
    connected: bool,
    x: f32,
    y: f32,
    direction: Direction,
    offset_y: f32,
) {
    let alpha = if connected || blocked { 1.0 } else { 0.3 };
    let key = if blocked {
        "misc/slot_bad_arrow"
    } else {
        "misc/slot_good_arrow"
    };
    let region = canvas.assets.sprite(key);
    let size = 13.0;
    let rect = Rect::new(x - size / 2.0, y + offset_y - size / 2.0, size, size);
    let angle = direction.to_angle().degrees() as f32 * PI / 180.0;
    canvas.list.sprite_rotated(
        Space::World,
        &region,
        rect,
        (x, y),
        angle,
        Rgba::WHITE.with_alpha(alpha),
    );
}

/// A filled circle (`beginCircle` + `fill`) in world space.
pub(crate) fn circle(canvas: &mut Canvas, x: f32, y: f32, r: f32, color: Rgba) {
    canvas.named(
        Space::World,
        "ui/dot",
        Rect::new(x - r, y - r, 2.0 * r, 2.0 * r),
        color,
    );
}

/// A line of `width` from `a` to `b` with butt ends, in world space.
pub(crate) fn line(canvas: &mut Canvas, a: (f32, f32), b: (f32, f32), width: f32, color: Rgba) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len <= 0.0 {
        return;
    }
    let white = canvas.assets.white();
    let (cx, cy) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let rect = Rect::new(cx - len / 2.0, cy - width / 2.0, len, width);
    canvas
        .list
        .sprite_rotated(Space::World, &white, rect, (cx, cy), dy.atan2(dx), color);
}

/// `stroke()` of a polyline with canvas's default miter joins. Segments
/// meet at right angles here (direction lock lines), so each segment but
/// the last runs half a line width past its end to fill the corner, and
/// the next starts there, so translucent strokes don't overlap.
pub(crate) fn stroke_polyline(canvas: &mut Canvas, points: &[(f32, f32)], width: f32, color: Rgba) {
    let segments: Vec<((f32, f32), (f32, f32))> = points
        .windows(2)
        .map(|w| (w[0], w[1]))
        .filter(|(a, b)| a != b)
        .collect();
    let n = segments.len();
    for (i, (a, b)) in segments.into_iter().enumerate() {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        let (ux, uy) = (dx / len, dy / len);
        let h = width / 2.0;
        let start = if i > 0 {
            (a.0 + ux * h, a.1 + uy * h)
        } else {
            a
        };
        let end = if i + 1 < n {
            (b.0 + ux * h, b.1 + uy * h)
        } else {
            b
        };
        line(canvas, start, end, width, color);
    }
}

/// `roundRect(...)` + `stroke()`: the outline of a rounded rectangle, with
/// each corner arc drawn as short segments.
pub(crate) fn stroke_rounded_rect(
    canvas: &mut Canvas,
    rect: Rect,
    radius: f32,
    width: f32,
    color: Rgba,
) {
    let r = radius.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0);
    let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
    let mut points = Vec::new();
    let corners = [
        (x1 - r, y0 + r, -90.0f32),
        (x1 - r, y1 - r, 0.0),
        (x0 + r, y1 - r, 90.0),
        (x0 + r, y0 + r, 180.0),
    ];
    for (cx, cy, from) in corners {
        for k in 0..=3 {
            let a = (from + 30.0 * k as f32).to_radians();
            points.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    points.push(points[0]);
    for w in points.windows(2) {
        line(canvas, w[0], w[1], width, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_of_delta_matches_upstream() {
        assert_eq!(rotation_of_delta(1.0, 0.0), Rotation::R90);
        assert_eq!(rotation_of_delta(0.0, 1.0), Rotation::R180);
        assert_eq!(rotation_of_delta(-1.0, 0.0), Rotation::R270);
        assert_eq!(rotation_of_delta(0.0, -1.0), Rotation::R0);
        // Diagonals: Math.round rounds halves up.
        assert_eq!(rotation_of_delta(1.0, 1.0), Rotation::R180); // 135 -> 1.5 -> 2
        assert_eq!(rotation_of_delta(-1.0, -1.0), Rotation::R0); // -45 -> -0.5 -> 0
        assert_eq!(rotation_of_delta(1.0, -1.0), Rotation::R90); // 45 -> 0.5 -> 1
        // A zero vector: atan2(0, 0) = 0, so 90.
        assert_eq!(rotation_of_delta(0.0, 0.0), Rotation::R90);
    }
}
