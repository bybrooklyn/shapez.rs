//! `HUDMassSelector`: Ctrl + drag selects an area of buildings, which can
//! then be deleted (Delete), cleared of items (B), cut (X) or copied (C).
//!
//! Upstream: `src/js/game/hud/parts/mass_selector.js`.

use std::collections::BTreeSet;

use indexmap::IndexSet;

use shapez_render::camera::Camera;
use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba, Space};
use shapez_sim::entity::EntityId;
use shapez_sim::geometry::TileRect;
use shapez_sim::levels::Reward;
use shapez_sim::{MetaBuilding, World};

use crate::audio::{self, Sound};
use crate::blueprint_placer::BlueprintPlacer;
use crate::input::MouseButton;

/// `globalConfig.tileSize`.
const TILE: f32 = 32.0;

/// `THEME.map.selectionBackground` (the light theme, the default).
const SELECTION_BACKGROUND: Rgba = Rgba::from_rgba(74, 163, 223, 0.2);
/// `THEME.map.selectionOutline`.
const SELECTION_OUTLINE: Rgba = Rgba::from_rgba(74, 163, 223, 0.5);
/// `THEME.map.selectionOverlay`.
const SELECTION_OVERLAY: Rgba = Rgba::from_rgba(74, 163, 223, 0.7);

/// More selected buildings than this ask before a delete or cut
/// (`confirmDelete`, `confirmCut`).
pub const CONFIRM_ABOVE: usize = 100;

/// What a key on the selection asks the game to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MassAction {
    None,
    /// `showBlueprintsNotUnlocked`: an info dialog.
    BlueprintsNotUnlocked,
    /// More than [`CONFIRM_ABOVE`] buildings: a warning dialog first
    /// (`massDeleteConfirm`), then [`MassSelector::do_delete`].
    ConfirmDelete(usize),
    /// The same for a cut (`massCutConfirm`), then [`MassSelector::do_cut`].
    ConfirmCut(usize),
    /// `buildingsSelectedForBlueprint` went out: the blueprint placer holds
    /// the new blueprint, and the building placer aborts its placement.
    Blueprint {
        cut: bool,
    },
}

#[derive(Debug, Default)]
pub struct MassSelector {
    /// `currentSelectionStartWorld`, in world pixels.
    start_world: Option<[f32; 2]>,
    /// `currentSelectionEnd`, in screen pixels (turned into world space
    /// with the camera of the moment, so panning while dragging counts).
    end_screen: [f32; 2],
    /// `selectedUids`: a `Set`, in insertion order (a blueprint's buildings
    /// keep it).
    pub selected: IndexSet<EntityId>,
    /// The building last selected for placement.
    building: Option<MetaBuilding>,
}

/// The removable building on a tile, as the selector counts it.
fn removable_at(world: &World, x: i32, y: i32) -> Option<EntityId> {
    world
        .map
        .layer_content_xy(x, y, world.current_layer)
        .filter(|&id| world.can_delete_building(id))
}

impl MassSelector {
    pub fn is_dragging(&self) -> bool {
        self.start_world.is_some()
    }

    /// `clearSelection`.
    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }

    /// `selectedPlacementBuildingChanged`: a new building for placement
    /// clears the selection.
    pub fn on_building_selected(&mut self, building: Option<MetaBuilding>) {
        if building != self.building {
            self.building = building;
            self.selected.clear();
        }
    }

    /// `onEntityDestroyed`: drops buildings that no longer exist.
    pub fn prune(&mut self, world: &World) {
        self.selected.retain(|&id| world.entities.get(id).is_some());
    }

    /// `onMouseDown` (a down pre-handler): starts a selection when
    /// `massSelectStart` (Ctrl) is held, adding to the last one while
    /// `massSelectSelectMultiple` (Shift) is. Returns whether it took the
    /// click.
    pub fn mouse_down(
        &mut self,
        camera: &Camera,
        pos: [f32; 2],
        button: MouseButton,
        start: bool,
        select_multiple: bool,
    ) -> bool {
        if !start || button != MouseButton::Left {
            return false;
        }
        if !select_multiple {
            // `massSelectSelectMultiple` not held: a new selection.
            self.selected.clear();
        }
        let (wx, wy) = camera.screen_to_world(pos[0], pos[1]);
        self.start_world = Some([wx, wy]);
        self.end_screen = pos;
        true
    }

    /// `onMouseMove`: never stops the event.
    pub fn mouse_move(&mut self, pos: [f32; 2]) {
        if self.start_world.is_some() {
            self.end_screen = pos;
        }
    }

    /// The selection rectangle in tiles, corners included.
    fn tile_range(&self, camera: &Camera) -> Option<([i32; 2], [i32; 2])> {
        let start = self.start_world?;
        let (ex, ey) = camera.screen_to_world(self.end_screen[0], self.end_screen[1]);
        let tile = |v: f32| (v / TILE).floor() as i32;
        let (sx, sy, ex, ey) = (tile(start[0]), tile(start[1]), tile(ex), tile(ey));
        Some(([sx.min(ex), sy.min(ey)], [sx.max(ex), sy.max(ey)]))
    }

    /// `onMouseUp` (an up post-handler): selects every removable building
    /// in the rectangle.
    pub fn mouse_up(&mut self, world: &World, camera: &Camera) {
        let Some((lo, hi)) = self.tile_range(camera) else {
            return;
        };
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                if let Some(id) = removable_at(world, x, y) {
                    self.selected.insert(id);
                }
            }
        }
        self.start_world = None;
    }

    /// `onBack` (Escape, first in line): clears a selection. Returns
    /// whether it did, which stops Escape there.
    pub fn back(&mut self) -> bool {
        if self.selected.is_empty() {
            return false;
        }
        self.selected.clear();
        true
    }

    /// `confirmDelete` (Delete).
    pub fn confirm_delete(&mut self, world: &mut World, disable_warnings: bool) -> MassAction {
        if !disable_warnings && self.selected.len() > CONFIRM_ABOVE {
            MassAction::ConfirmDelete(self.selected.len())
        } else {
            self.do_delete(world);
            MassAction::None
        }
    }

    /// `doDelete`.
    pub fn do_delete(&mut self, world: &mut World) {
        for id in std::mem::take(&mut self.selected) {
            if world.entities.get(id).is_some() {
                world.try_delete_building(id);
            }
        }
    }

    /// `startCopy` (C).
    pub fn start_copy(&mut self, world: &World, blueprints: &mut BlueprintPlacer) -> MassAction {
        if self.selected.is_empty() {
            audio::play_ui(Sound::UiError);
            return MassAction::None;
        }
        if !world.hub_goals.is_reward_unlocked(Reward::Blueprints) {
            return MassAction::BlueprintsNotUnlocked;
        }
        let uids: Vec<EntityId> = self.selected.iter().copied().collect();
        blueprints.create_from_buildings(world, &uids, false);
        self.selected.clear();
        audio::play_ui(Sound::UiClick);
        MassAction::Blueprint { cut: false }
    }

    /// `confirmCut` (X).
    pub fn confirm_cut(
        &mut self,
        world: &mut World,
        disable_warnings: bool,
        blueprints: &mut BlueprintPlacer,
    ) -> MassAction {
        if !world.hub_goals.is_reward_unlocked(Reward::Blueprints) {
            MassAction::BlueprintsNotUnlocked
        } else if !disable_warnings && self.selected.len() > CONFIRM_ABOVE {
            MassAction::ConfirmCut(self.selected.len())
        } else {
            self.do_cut(world, blueprints)
        }
    }

    /// `doCut`: the blueprint is taken before the buildings go. Upstream
    /// keeps the uids in the set after a cut (they no longer exist, and
    /// `onEntityDestroyed` skips bulk operations only); they are pruned.
    pub fn do_cut(&mut self, world: &mut World, blueprints: &mut BlueprintPlacer) -> MassAction {
        if self.selected.is_empty() {
            audio::play_ui(Sound::UiError);
            return MassAction::None;
        }
        let uids: Vec<EntityId> = self.selected.iter().copied().collect();
        blueprints.create_from_buildings(world, &uids, true);
        for id in uids {
            if !world.try_delete_building(id) {
                self.selected.shift_remove(&id);
            }
        }
        self.prune(world);
        audio::play_ui(Sound::UiClick);
        MassAction::Blueprint { cut: true }
    }

    /// `clearBelts` (B): every selected building drops the items it holds.
    pub fn clear_belts(&mut self, world: &mut World) {
        for id in std::mem::take(&mut self.selected) {
            world.clear_building_contents(id);
        }
    }

    /// `draw`, in world space before the building placer.
    pub fn draw(&self, canvas: &mut Canvas, world: &World, camera: &Camera) {
        let mut overlays: Vec<TileRect> = Vec::new();
        if let (Some(start), Some((lo, hi))) = (self.start_world, self.tile_range(camera)) {
            let (ex, ey) = camera.screen_to_world(self.end_screen[0], self.end_screen[1]);
            let (x0, y0) = (start[0].min(ex), start[1].min(ey));
            let (x1, y1) = (start[0].max(ex), start[1].max(ey));
            let rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
            canvas.fill(Space::World, rect, SELECTION_BACKGROUND);
            stroke_rect(canvas, rect, 1.0, SELECTION_OUTLINE);
            let mut seen = BTreeSet::new();
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    if let Some(id) = removable_at(world, x, y)
                        && seen.insert(id)
                    {
                        overlays.push(
                            world
                                .entities
                                .get(id)
                                .unwrap()
                                .static_map
                                .tile_space_bounds(),
                        );
                    }
                }
            }
            for b in overlays.drain(..) {
                fill_bounds(canvas, b);
            }
        }
        for &id in &self.selected {
            if let Some(e) = world.entities.get(id) {
                fill_bounds(canvas, e.static_map.tile_space_bounds());
            }
        }
    }
}

/// A building's bounds, 2 px in from each edge (`boundsBorder`).
fn fill_bounds(canvas: &mut Canvas, b: TileRect) {
    const BORDER: f32 = 2.0;
    canvas.fill(
        Space::World,
        Rect::new(
            b.x as f32 * TILE + BORDER,
            b.y as f32 * TILE + BORDER,
            b.w as f32 * TILE - 2.0 * BORDER,
            b.h as f32 * TILE - 2.0 * BORDER,
        ),
        SELECTION_OVERLAY,
    );
}

/// `context.stroke()` of a rectangle: a line `width` wide centred on each
/// edge, the corners covered once.
pub(crate) fn stroke_rect(canvas: &mut Canvas, r: Rect, width: f32, color: Rgba) {
    let h = width / 2.0;
    let (x0, y0, x1, y1) = (r.x - h, r.y - h, r.x + r.w + h, r.y + r.h + h);
    canvas.fill(Space::World, Rect::new(x0, y0, x1 - x0, width), color);
    canvas.fill(
        Space::World,
        Rect::new(x0, y1 - width, x1 - x0, width),
        color,
    );
    let inner = (y1 - width) - (y0 + width);
    if inner > 0.0 {
        canvas.fill(Space::World, Rect::new(x0, y0 + width, width, inner), color);
        canvas.fill(
            Space::World,
            Rect::new(x1 - width, y0 + width, width, inner),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shapez_sim::geometry::{Rotation, TileVec};
    use shapez_sim::{Improvements, MetaBuilding, Variant};

    fn world_with_belts() -> World {
        let mut world = World::new_game(1234, 60.0, Improvements::default());
        for x in 3..8 {
            world.place_building_like_player(
                MetaBuilding::Belt,
                TileVec::new(x, 5),
                Rotation::R90,
                Variant::Default,
            );
        }
        world
    }

    fn camera() -> Camera {
        let mut c = Camera::new([1280.0, 720.0]);
        c.center = [0.0, 0.0];
        c.zoom = 1.0;
        c
    }

    fn screen_of_tile(c: &Camera, x: i32, y: i32) -> [f32; 2] {
        let wx = x as f32 * TILE + TILE / 2.0;
        let wy = y as f32 * TILE + TILE / 2.0;
        [
            (wx - c.center[0]) * c.zoom + c.viewport[0] / 2.0,
            (wy - c.center[1]) * c.zoom + c.viewport[1] / 2.0,
        ]
    }

    #[test]
    fn ctrl_drag_selects_removable_buildings_and_delete_removes_them() {
        let mut world = world_with_belts();
        let cam = camera();
        let mut m = MassSelector::default();
        // Without Ctrl nothing starts.
        assert!(!m.mouse_down(
            &cam,
            screen_of_tile(&cam, 4, 4),
            MouseButton::Left,
            false,
            false
        ));
        assert!(m.mouse_down(
            &cam,
            screen_of_tile(&cam, 4, 4),
            MouseButton::Left,
            true,
            false
        ));
        m.mouse_move(screen_of_tile(&cam, 6, 6));
        m.mouse_up(&world, &cam);
        assert_eq!(m.selected.len(), 3);
        // The hub (at the origin) is never selected.
        let mut all = MassSelector::default();
        all.mouse_down(
            &cam,
            screen_of_tile(&cam, -5, -5),
            MouseButton::Left,
            true,
            false,
        );
        all.mouse_move(screen_of_tile(&cam, 10, 10));
        all.mouse_up(&world, &cam);
        assert_eq!(all.selected.len(), 5);
        assert_eq!(m.confirm_delete(&mut world, false), MassAction::None);
        assert!(m.selected.is_empty());
        let left: Vec<i32> = world
            .entities
            .iter()
            .filter(|e| e.static_map.code.0 != 26)
            .map(|e| e.static_map.origin.x)
            .collect();
        assert_eq!(left, vec![3, 7]);
    }

    #[test]
    fn shift_adds_to_the_selection_and_escape_clears_it() {
        let world = world_with_belts();
        let cam = camera();
        let mut m = MassSelector::default();
        m.mouse_down(
            &cam,
            screen_of_tile(&cam, 3, 5),
            MouseButton::Left,
            true,
            false,
        );
        m.mouse_up(&world, &cam);
        m.mouse_down(
            &cam,
            screen_of_tile(&cam, 7, 5),
            MouseButton::Left,
            true,
            true,
        );
        m.mouse_up(&world, &cam);
        assert_eq!(m.selected.len(), 2);
        assert!(m.back());
        assert!(!m.back());
    }

    #[test]
    fn copy_and_cut_need_blueprints() {
        let mut world = world_with_belts();
        let cam = camera();
        let mut m = MassSelector::default();
        let mut bp = BlueprintPlacer::default();
        assert_eq!(m.start_copy(&world, &mut bp), MassAction::None);
        m.mouse_down(
            &cam,
            screen_of_tile(&cam, 3, 5),
            MouseButton::Left,
            true,
            false,
        );
        m.mouse_up(&world, &cam);
        assert_eq!(
            m.start_copy(&world, &mut bp),
            MassAction::BlueprintsNotUnlocked
        );
        assert_eq!(
            m.confirm_cut(&mut world, false, &mut bp),
            MassAction::BlueprintsNotUnlocked
        );
        assert!(bp.current().is_none());
        assert_eq!(m.selected.len(), 1);
    }
}
