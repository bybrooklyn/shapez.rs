//! The shape tooltip (`hud/parts/shape_tooltip.js`): while Alt is held, or
//! always with `shapeTooltipAlwaysOn`, the items a processing building last
//! ejected are drawn over its output tiles.

use shapez_render::camera::{Camera, TILE_SIZE};
use shapez_render::canvas::Canvas;
use shapez_render::draw::Space;
use shapez_sim::map::Layer;
use shapez_sim::{EntityId, World};

/// `drawItemCenteredClipped(..., 25)`.
const DIAMETER: f32 = 25.0;

/// The building whose outputs show: one with an item processor and an
/// ejector under the tile.
pub fn entity_at(world: &World, tile: (i32, i32), layer: Layer) -> Option<EntityId> {
    let id = world.map.layer_content_xy(tile.0, tile.1, layer)?;
    let e = world.entities.get(id)?;
    (e.item_processor.is_some() && e.item_ejector.is_some()).then_some(id)
}

/// `draw`: each slot's `lastItem` at the center of its tile; a one-tile
/// building shows its first only.
pub fn draw(canvas: &mut Canvas, world: &World, camera: &Camera, entity: EntityId) {
    let Some(e) = world.entities.get(entity) else {
        return;
    };
    let Some(ejector) = e.item_ejector.as_ref() else {
        return;
    };
    let size = e.static_map.tile_size();
    let max_slots = if size.x * size.y < 2 { 1 } else { usize::MAX };
    let [vx, vy, vw, vh] = camera.visible_world();
    let mut drawn = 0;
    for slot in &ejector.slots {
        let Some(item) = slot.last_item else {
            continue;
        };
        drawn += 1;
        if drawn > max_slots {
            continue;
        }
        let tile = e.static_map.local_tile_to_world(slot.pos);
        let x = (tile.x as f32 + 0.5) * TILE_SIZE;
        let y = (tile.y as f32 + 0.5) * TILE_SIZE;
        let r = DIAMETER / 2.0;
        // `visibleRect.containsCircle`.
        if x + r >= vx && x - r <= vx + vw && y + r >= vy && y - r <= vy + vh {
            canvas.item(Space::World, &item, x, y, DIAMETER, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shapez_render::assets::Assets;
    use shapez_render::draw::DrawList;
    use shapez_sim::geometry::{Rotation, TileVec};
    use shapez_sim::{Color, Improvements, Item, MetaBuilding, Variant};

    fn place(world: &mut World, b: MetaBuilding, x: i32, y: i32) -> EntityId {
        world
            .try_place_building(
                b,
                TileVec::new(x, y),
                Rotation::R0,
                0,
                Rotation::R0,
                Variant::Default,
            )
            .expect("placed")
    }

    #[test]
    fn processors_show_what_they_last_ejected() {
        let mut world = World::new_game(1234, 60.0, Improvements::default());
        let cutter = place(&mut world, MetaBuilding::Cutter, 10, 10);
        let rotator = place(&mut world, MetaBuilding::Rotator, 14, 10);
        place(&mut world, MetaBuilding::Belt, 16, 10);
        assert_eq!(entity_at(&world, (11, 10), Layer::Regular), Some(cutter));
        assert_eq!(entity_at(&world, (14, 10), Layer::Regular), Some(rotator));
        assert_eq!(entity_at(&world, (16, 10), Layer::Regular), None);
        let red = Item::Color(Color::Red);
        for id in [cutter, rotator] {
            let ej = world
                .entities
                .get_mut(id)
                .unwrap()
                .item_ejector
                .as_mut()
                .unwrap();
            for slot in &mut ej.slots {
                slot.last_item = Some(red);
            }
        }
        let mut assets = Assets::load_default().expect("assets");
        let mut camera = Camera::new([1280.0, 720.0]);
        camera.center = [12.0 * TILE_SIZE, 10.0 * TILE_SIZE];
        let mut list = DrawList::default();
        let mut canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
        // The cutter (two tiles) shows both halves.
        draw(&mut canvas, &world, &camera, cutter);
        assert_eq!(canvas.list.len(), 2);
        // A one-tile building shows one slot at most.
        draw(&mut canvas, &world, &camera, rotator);
        assert_eq!(canvas.list.len(), 3);
    }
}
