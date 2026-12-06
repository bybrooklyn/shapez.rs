//! `HUDBlueprintPlacer`: holds the blueprint made by a copy or cut, draws
//! it under the mouse, pastes it on a left click and shows what a paste
//! costs.
//!
//! Upstream: `src/js/game/hud/parts/blueprint_placer.js` and the drawing
//! half of `src/js/game/blueprint.ts`.

use std::f32::consts::PI;

use shapez_render::camera::{Camera, TILE_SIZE};
use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba, Space};
use shapez_render::strings;
use shapez_render::text::Align;
use shapez_sim::World;
use shapez_sim::blueprint::{BLUEPRINT_SHAPE_KEY, Blueprint};
use shapez_sim::building::building_data;
use shapez_sim::entity::EntityId;
use shapez_sim::geometry::TileVec;
use shapez_sim::shape::Shape;

use crate::hud::{DOM_BOLD, Ui, text_line};
use crate::input::MouseButton;
use crate::placer::blueprint_sprite;

/// What the placer did, for sounds and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlueprintEvents {
    /// Pastes that placed something (`SOUNDS.placeBuilding`).
    pub placed: u32,
    /// Clicks that couldn't be paid for, and pastes with nothing to paste
    /// (`playUiError`).
    pub errors: u32,
}

/// What the HUD shows of the blueprint (`ingame_HUD_BlueprintPlacer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostDisplay {
    pub cost: i64,
    /// The `canAfford` class.
    pub can_afford: bool,
}

#[derive(Debug, Default)]
pub struct BlueprintPlacer {
    /// `lastBlueprintUsed`. Upstream's `currentBlueprint` is the same
    /// object while one is held, so rotating it rotates the last one too.
    last: Option<Blueprint>,
    /// Whether `currentBlueprint` holds `last`.
    active: bool,
    /// The building placer's building as last seen, to catch
    /// `selectedPlacementBuildingChanged`.
    seen_building: Option<shapez_sim::MetaBuilding>,
    pub events: BlueprintEvents,
}

impl BlueprintPlacer {
    /// `currentBlueprint.get()`.
    pub fn current(&self) -> Option<&Blueprint> {
        self.last.as_ref().filter(|_| self.active)
    }

    /// Whether `pasteBlueprint` would take the last blueprint into hand.
    pub fn can_paste(&self, layer: shapez_sim::Layer) -> bool {
        self.last.as_ref().is_some_and(|b| b.layer() == layer)
    }

    /// `lastBlueprintAvailable`.
    pub fn last_available(&self) -> bool {
        self.last.is_some()
    }

    /// `createBlueprintFromBuildings(uids, isCut)`, before a cut deletes
    /// the buildings.
    pub fn create_from_buildings(&mut self, world: &World, uids: &[EntityId], cut: bool) {
        if let Some(mut blueprint) = Blueprint::from_uids(world, uids) {
            blueprint.is_next_paste_free = cut;
            self.last = Some(blueprint);
            self.active = true;
        }
    }

    /// `abortPlacement`: drops the blueprint in hand. Returns whether there
    /// was one, which stops the key there.
    pub fn abort_placement(&mut self) -> bool {
        std::mem::replace(&mut self.active, false)
    }

    /// `selectedPlacementBuildingChanged`, polled: any change of the
    /// building placer's building drops the blueprint.
    pub fn on_building_selected(&mut self, building: Option<shapez_sim::MetaBuilding>) {
        if building != self.seen_building {
            self.seen_building = building;
            self.abort_placement();
        }
    }

    /// `onEditModeChanged`: a blueprint of the other layer leaves the hand.
    pub fn on_edit_mode_changed(&mut self, layer: shapez_sim::Layer) {
        if self.current().is_some_and(|b| b.layer() != layer) {
            self.active = false;
        }
    }

    /// `rotateBlueprint` (R; counter-clockwise with the inverse modifier).
    pub fn rotate(&mut self, inverse: bool) {
        if !self.active {
            return;
        }
        if let Some(b) = &mut self.last {
            if inverse {
                b.rotate_ccw();
            } else {
                b.rotate_cw();
            }
        }
    }

    /// `pasteBlueprint` (V). Returns whether `pasteBlueprintRequested` went
    /// out: the caller then aborts the building placement and clears the
    /// selection, and passes the building placer's building of after that
    /// as `building_after`, since that change was handled before the
    /// blueprint came back into hand.
    pub fn paste(
        &mut self,
        layer: shapez_sim::Layer,
        building_after: Option<shapez_sim::MetaBuilding>,
    ) -> bool {
        // A blueprint pastes only on its own layer.
        if self.last.as_ref().is_none_or(|b| b.layer() != layer) {
            self.events.errors += 1;
            crate::audio::play_ui(crate::audio::Sound::UiError);
            return false;
        }
        self.seen_building = building_after;
        self.active = true;
        true
    }

    /// `onMouseDown`, a down pre-handler. Returns whether it stopped the
    /// event.
    pub fn mouse_down(
        &mut self,
        world: &mut World,
        camera: &Camera,
        pos: [f32; 2],
        button: MouseButton,
    ) -> bool {
        if !self.active {
            return false;
        }
        match button {
            MouseButton::Right => {
                self.abort_placement();
                true
            }
            MouseButton::Left => {
                let blueprint = self.last.as_mut().expect("active");
                if !blueprint.can_afford(world) {
                    self.events.errors += 1;
                    crate::audio::play_ui(crate::audio::Sound::UiError);
                    return false;
                }
                let (tx, ty) = camera.screen_to_tile(pos[0], pos[1]);
                if blueprint.try_place(world, TileVec::new(tx, ty)) {
                    self.events.placed += 1;
                    crate::audio::play_ui(crate::audio::Sound::PlaceBuilding);
                }
                true
            }
            _ => false,
        }
    }

    /// `onMouseMove`, a move pre-handler: the map doesn't move while a
    /// blueprint is held.
    pub fn mouse_move(&self) -> bool {
        self.active
    }

    /// `update`: the cost display, while a blueprint that costs something
    /// is held.
    pub fn cost_display(&self, world: &World) -> Option<CostDisplay> {
        let b = self.current()?;
        (!b.is_effectively_free()).then(|| CostDisplay {
            cost: b.cost(),
            can_afford: b.can_afford(world),
        })
    }

    /// `draw`: every building's blueprint sprite at the tile under the
    /// mouse, faint where it doesn't fit.
    pub fn draw(&self, canvas: &mut Canvas, world: &World, mouse: Option<[f32; 2]>) {
        let (Some(blueprint), Some(mouse)) = (self.current(), mouse) else {
            return;
        };
        let (tx, ty) = canvas.camera.screen_to_tile(mouse[0], mouse[1]);
        let tile = TileVec::new(tx, ty);
        for (i, e) in blueprint.entities.iter().enumerate() {
            let alpha = if blueprint.can_place_entity(world, i, tile) {
                1.0
            } else {
                0.3
            };
            let sm = &e.static_map;
            let rotation_variant = building_data(sm.code).rotation_variant;
            let region = canvas.assets.sprite(&blueprint_sprite(e, rotation_variant));
            // `drawSpriteOnBoundsClipped(parameters, sprite, 0, newPos, true)`.
            let origin = sm.origin + tile;
            let size = sm.tile_size();
            let (wx, wy) = (origin.x as f32 * TILE_SIZE, origin.y as f32 * TILE_SIZE);
            let rect = Rect::new(wx, wy, size.x as f32 * TILE_SIZE, size.y as f32 * TILE_SIZE);
            let pivot = (wx + TILE_SIZE / 2.0, wy + TILE_SIZE / 2.0);
            canvas.list.sprite_rotated(
                Space::World,
                &region,
                rect,
                pivot,
                sm.rotation.degrees() as f32 * PI / 180.0,
                Rgba::WHITE.with_alpha(alpha),
            );
        }
    }
}

/// `#ingame_HUD_BlueprintPlacer`: a 12rem box (content-box, 0.5rem padding)
/// centered 7rem from the top: "COST" over the cost and the blueprint
/// shape, red while it can't be paid for.
pub(crate) fn draw_cost(canvas: &mut Canvas, ui: &Ui, display: CostDisplay) {
    let pad = ui.r(0.5);
    let w = ui.r(12.0) + 2.0 * pad;
    let label_h = ui.r(1.7);
    let row_h = ui.r(3.0);
    let h = 2.0 * pad + label_h + row_h;
    let x = (ui.w - w) / 2.0;
    let y = ui.r(7.0);
    let (background, color) = if display.can_afford {
        (Rgba::from_rgba(51, 52, 59, 0.9), Rgba::WHITE)
    } else {
        (
            Rgba::from_rgba(98, 27, 41, 0.8),
            Rgba::from_rgba(255, 97, 128, 1.0),
        )
    };
    canvas.rounded_rect(Space::Screen, Rect::new(x, y, w, h), ui.r(0.6), background);
    let cx = x + w / 2.0;
    text_line(
        canvas,
        &strings::blueprint_placer::COST.to_uppercase(),
        cx,
        y + pad,
        label_h,
        ui.r(1.3),
        DOM_BOLD,
        color,
        Align::Center,
    );
    // `.costContainer`: the text (Heading) and a 3rem shape canvas 0.5rem
    // after it, centered on the row.
    let text = display.cost.to_string();
    let size = ui.r(1.9);
    let text_w = canvas.measure(Space::Screen, &text, size, DOM_BOLD);
    let icon = ui.r(3.0);
    let row_w = text_w + ui.r(0.5) + icon;
    let row_x = cx - row_w / 2.0;
    let row_y = y + pad + label_h;
    text_line(
        canvas,
        &text,
        row_x,
        row_y + (row_h - ui.r(2.1)) / 2.0,
        ui.r(2.1),
        size,
        DOM_BOLD,
        color,
        Align::Left,
    );
    if let Ok(shape) = Shape::parse(BLUEPRINT_SHAPE_KEY) {
        canvas.shape(
            Space::Screen,
            &shape,
            row_x + text_w + ui.r(0.5) + icon / 2.0,
            row_y + row_h / 2.0,
            icon,
            1.0,
        );
    }
}
