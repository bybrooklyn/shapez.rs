//! `HUDWireInfo` (`hud/parts/wire_info.js`): on the wires layer, the
//! networks of the wire, tunnel or pin under the mouse drawn in the
//! highlight color, and the value of a single network beside the pointer.

use shapez_render::camera::{Camera, TILE_SIZE};
use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Space};
use shapez_render::scene::{CHUNK_OVERLAY_RES, Theme, overlay_matrix, wires_overview_tile};
use shapez_sim::map::Layer;
use shapez_sim::wires::NetId;
use shapez_sim::{Entity, World};

/// `getIsEntityIntersectedWithMatrix(entity, worldPos)`.
fn intersects(entity: &Entity, world_x: f32, world_y: f32) -> bool {
    let tile = (
        (world_x / TILE_SIZE).floor() as i32,
        (world_y / TILE_SIZE).floor() as i32,
    );
    if !entity
        .static_map
        .tile_space_bounds()
        .contains_point(tile.0, tile.1)
    {
        return false;
    }
    let Some(matrix) = overlay_matrix(entity) else {
        return true;
    };
    // `.divideScalar(tileSize).modScalar(1).multiplyScalar(3).floor()`
    // (`safeModulo`, so always 0..1).
    let local =
        |v: f32| ((v / TILE_SIZE).rem_euclid(1.0) * CHUNK_OVERLAY_RES as f32).floor() as usize;
    let (lx, ly) = (local(world_x).min(2), local(world_y).min(2));
    matrix[lx + ly * 3] != 0
}

/// `getEntityWireNetworks(entity, tile)`: `None` when the entity can never
/// connect there, else its networks in insertion order (a `Set`).
fn entity_networks(entity: &Entity, tile: (i32, i32)) -> Option<Vec<NetId>> {
    let mut can_connect = false;
    let mut networks: Vec<NetId> = Vec::new();
    let mut add = |id: NetId| {
        if !networks.contains(&id) {
            networks.push(id);
        }
    };
    if let Some(wire) = entity.wire() {
        can_connect = true;
        if let Some(n) = wire.linked_network {
            add(n);
        }
    }
    if let Some(tunnel) = entity.wire_tunnel() {
        can_connect = true;
        for &n in &tunnel.linked_networks {
            add(n);
        }
    }
    if let Some(pins) = entity.wired_pins() {
        for slot in &pins.slots {
            let pos = entity.static_map.local_tile_to_world(slot.pos);
            if (pos.x, pos.y) == tile {
                can_connect = true;
                if let Some(n) = slot.linked_network {
                    add(n);
                }
            }
        }
    }
    can_connect.then_some(networks)
}

/// `drawOverlays`: `mouse` in screen pixels, `overview` whether the map
/// overview is showing.
pub fn draw(
    canvas: &mut Canvas,
    world: &World,
    camera: &Camera,
    theme: &Theme,
    mouse: Option<[f32; 2]>,
    overview: bool,
) {
    if world.current_layer != Layer::Wires {
        return;
    }
    let Some([mx, my]) = mouse else {
        return;
    };
    let (wx, wy) = camera.screen_to_world(mx, my);
    let tile = (
        (wx / TILE_SIZE).floor() as i32,
        (wy / TILE_SIZE).floor() as i32,
    );
    let Some(entity) = world
        .map
        .layer_content_xy(tile.0, tile.1, Layer::Wires)
        .and_then(|id| world.entities.get(id))
    else {
        return;
    };
    if !overview && !intersects(entity, wx, wy) {
        return;
    }
    let Some(networks) = entity_networks(entity, tile) else {
        return;
    };
    if networks.is_empty() {
        return;
    }
    // `drawHighlightedNetwork`: every wire and tunnel at `globalAlpha` 0.5.
    let color = theme.wires_highlight;
    let color = color.with_alpha(color.0[3] * 0.5);
    for &id in &networks {
        let network = world.wires.network(id);
        for &e in network.wires.iter().chain(&network.tunnels) {
            let Some(e) = world.entities.get(e) else {
                continue;
            };
            let (rects, _) = wires_overview_tile(theme, e);
            let ox = e.static_map.origin.x as f32 * TILE_SIZE;
            let oy = e.static_map.origin.y as f32 * TILE_SIZE;
            for [x, y, w, h] in rects {
                let rect = Rect::new(
                    ox + x * TILE_SIZE,
                    oy + y * TILE_SIZE,
                    w * TILE_SIZE,
                    h * TILE_SIZE,
                );
                canvas.fill(Space::World, rect, color);
            }
        }
    }
    if let [id] = networks[..] {
        let network = world.wires.network(id);
        let sprite = Rect::new(mx + 15.0, my - 10.0, 60.0, 60.0);
        if network.value_conflict {
            canvas.named(
                Space::Screen,
                "wires/network_conflict",
                sprite,
                shapez_render::draw::Rgba::WHITE,
            );
        } else if let Some(value) = &network.current_value {
            canvas.item(Space::Screen, value, mx + 40.0, my + 10.0, 60.0, 1.0);
        } else {
            canvas.named(
                Space::Screen,
                "wires/network_empty",
                sprite,
                shapez_render::draw::Rgba::WHITE,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shapez_sim::geometry::{Rotation, TileVec};
    use shapez_sim::{Improvements, MetaBuilding, Variant};

    #[test]
    fn a_wire_reports_its_network_and_a_pin_only_on_its_tile() {
        let mut world = World::new_game(1234, 60.0, Improvements::default());
        let wire = world
            .try_place_building(
                MetaBuilding::Wire,
                TileVec::new(0, 0),
                Rotation::R0,
                0,
                Rotation::R0,
                Variant::Default,
            )
            .expect("placed");
        let e = world.entities.get(wire).unwrap().clone();
        let e = &e;
        // A wire can always connect.
        assert!(entity_networks(e, (0, 0)).is_some());
        // A straight wire: only the middle column of the matrix.
        assert!(intersects(e, 16.0, 16.0));
        assert!(!intersects(e, 2.0, 16.0));
        // Negative positions wrap (`safeModulo`).
        let above = world
            .try_place_building(
                MetaBuilding::Wire,
                TileVec::new(5, -1),
                Rotation::R0,
                0,
                Rotation::R0,
                Variant::Default,
            )
            .expect("placed");
        let above = world.entities.get(above).unwrap();
        assert!(intersects(above, 5.5 * 32.0, -16.0));
        assert!(!intersects(above, 5.05 * 32.0, -16.0));
        // Off the entity entirely.
        assert!(!intersects(e, 40.0, 16.0));
    }
}
