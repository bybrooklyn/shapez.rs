//! The color blind helper (`hud/parts/color_blind_helper.js`), shown when
//! the `enableColorBlindHelper` setting is on: the name of the color under
//! the pointer at the top of the screen, and an outline on its tile.

use shapez_render::camera::TILE_SIZE;
use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::text::Align;
use shapez_sim::map::Layer;
use shapez_sim::{Color, Item, World};

use crate::hud::{S, Ui, text_line};
use crate::mass_select::stroke_rect;

/// `T.ingame.colors`.
pub fn color_name(color: Color) -> &'static str {
    match color {
        Color::Red => "Red",
        Color::Green => "Green",
        Color::Blue => "Blue",
        Color::Yellow => "Yellow",
        Color::Purple => "Magenta",
        Color::Cyan => "Cyan",
        Color::White => "White",
        Color::Uncolored => "Gray",
    }
}

/// `computeColorBelowTile`: a building's ejected color, or the color
/// deposit under the tile when there is no building (or a miner) there.
/// Belts report nothing: upstream's `BeltPath.findItemAtTile` returns null.
pub fn color_below(world: &World, tile: (i32, i32), layer: Layer) -> Option<Color> {
    if layer != Layer::Regular {
        return None;
    }
    let (x, y) = tile;
    let contents = world
        .map
        .layer_content_xy(x, y, layer)
        .and_then(|id| world.entities.get(id));
    match contents {
        Some(entity) if entity.miner.is_none() => entity
            .item_ejector
            .as_ref()?
            .slots
            .iter()
            .find_map(|slot| match slot.item {
                Some(Item::Color(c)) => Some(c),
                _ => None,
            }),
        _ => match world.map.chunk_at_tile(x, y)?.lower_layer_at(x, y)? {
            shapez_sim::worldgen::MapResource::Color(c) => Some(*c),
            _ => None,
        },
    }
}

/// `THEME.map.colorBlindPickerTile`.
fn picker_tile(dark: bool) -> Rgba {
    if dark {
        Rgba::from_rgba(255, 255, 255, 0.5)
    } else {
        Rgba::from_rgba(50, 50, 50, 0.4)
    }
}

/// `draw`: the outline on the tile, in world space.
pub fn draw_tile(canvas: &mut Canvas, tile: (i32, i32), dark: bool) {
    let rect = Rect::new(
        tile.0 as f32 * TILE_SIZE,
        tile.1 as f32 * TILE_SIZE,
        TILE_SIZE,
        TILE_SIZE,
    );
    stroke_rect(canvas, rect, 1.0, picker_tile(dark));
}

/// `#ingame_HUD_ColorBlindBelowTileHelper`: the color's name, uppercase,
/// 2rem from the top, on `$ingameHudBg` (inverted in the dark theme).
pub fn draw_label(canvas: &mut Canvas, color: Color, dark: bool) {
    let ui = Ui::new(canvas.camera.viewport);
    let r = |v: f32| ui.r(v);
    let text = color_name(color).to_uppercase();
    let size = r(1.0);
    let w = canvas.measure(S, &text, size, false) + r(1.0);
    let h = r(1.3) + r(1.0);
    let rect = Rect::new((ui.w - w) / 2.0, r(2.0), w, h);
    let start = canvas.list.len();
    canvas.fill(S, rect, Rgba::from_rgba(0x33, 0x34, 0x3b, 0.9));
    text_line(
        canvas,
        &text,
        rect.x + r(0.5),
        rect.y + r(0.5),
        r(1.3),
        size,
        false,
        Rgba::WHITE,
        Align::Left,
    );
    if dark {
        canvas.list.invert_from(start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shapez_sim::geometry::{Rotation, TileVec};
    use shapez_sim::worldgen::MapResource;
    use shapez_sim::{Improvements, MetaBuilding, Variant};

    /// A tile with a color deposit near the hub, and where it is.
    fn color_patch(world: &mut World) -> ((i32, i32), Color) {
        for y in -40..40 {
            for x in -40..40 {
                if let Some(MapResource::Color(c)) = world.map.lower_layer_content_xy(x, y)
                    && world.map.layer_content_xy(x, y, Layer::Regular).is_none()
                {
                    return ((x, y), c);
                }
            }
        }
        panic!("no color deposit near the hub");
    }

    #[test]
    fn deposits_show_and_belts_hide_them() {
        let mut world = World::new_game(1234, 60.0, Improvements::default());
        let (tile, color) = color_patch(&mut world);
        assert_eq!(color_below(&world, tile, Layer::Regular), Some(color));
        assert_eq!(color_below(&world, tile, Layer::Wires), None);
        // A miner on it still shows the deposit.
        let at = TileVec::new(tile.0, tile.1);
        assert!(
            world
                .try_place_building(
                    MetaBuilding::Miner,
                    at,
                    Rotation::R0,
                    0,
                    Rotation::R0,
                    Variant::Default
                )
                .is_some()
        );
        assert_eq!(color_below(&world, tile, Layer::Regular), Some(color));
        // A belt hides it: `findItemAtTile` returns null upstream.
        let id = world
            .map
            .layer_content_xy(tile.0, tile.1, Layer::Regular)
            .unwrap();
        assert!(world.try_delete_building(id));
        assert!(
            world
                .try_place_building(
                    MetaBuilding::Belt,
                    at,
                    Rotation::R0,
                    0,
                    Rotation::R0,
                    Variant::Default
                )
                .is_some()
        );
        assert_eq!(color_below(&world, tile, Layer::Regular), None);
    }
}
