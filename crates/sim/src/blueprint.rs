//! `game/blueprint.ts`: a copy of some buildings that can be pasted
//! elsewhere for a cost in blueprint shapes.

use crate::building::building_data;
use crate::entity::{Building, Entity, EntityId};
use crate::geometry::{Rotation, TileVec};
use crate::levels::find_nice_integer_value;
use crate::map::Layer;
use crate::world::World;

/// `getBlueprintShapeKey()` of the regular game mode.
pub const BLUEPRINT_SHAPE_KEY: &str = "CbCbCbRb:CwCwCwCw";

/// `Blueprint`: unregistered copies of the buildings, their origins
/// relative to the blueprint's.
#[derive(Debug, Clone, PartialEq)]
pub struct Blueprint {
    pub entities: Vec<Building>,
    /// `isNextPasteFree`: set for a cut, cleared by a paste that placed
    /// anything.
    pub is_next_paste_free: bool,
}

/// `entity.clone()`: a fresh entity of the same building, origin and
/// rotation. `copyAdditionalStateTo` keeps only a constant signal's value
/// and a lever's position.
fn fresh_copy(entity: &Entity, origin: TileVec) -> Building {
    let data = building_data(entity.static_map.code);
    let mut copy = data.meta.create_entity(
        origin,
        entity.static_map.rotation,
        entity.static_map.original_rotation,
        data.rotation_variant,
        data.variant,
    );
    if let (Some(dst), Some(src)) = (copy.constant_signal.as_mut(), &entity.constant_signal) {
        *dst = *src;
    }
    if let (Some(dst), Some(src)) = (copy.lever.as_mut(), entity.lever) {
        *dst = src;
    }
    copy
}

impl Blueprint {
    /// `Blueprint.fromUids(root, uids)`: `None` when `uids` is empty
    /// (`createBlueprintFromBuildings` does nothing then).
    pub fn from_uids(world: &World, uids: &[EntityId]) -> Option<Blueprint> {
        if uids.is_empty() {
            return None;
        }
        let mut entities = Vec::with_capacity(uids.len());
        let (mut sx, mut sy) = (0.0f64, 0.0f64);
        for &uid in uids {
            let entity = world
                .entities
                .get(uid)
                .expect("entity for blueprint not found");
            entities.push(fresh_copy(entity, entity.static_map.origin));
            // `getTileSpaceBounds().getCenter()`.
            let r = entity.static_map.tile_space_bounds();
            sx += r.x as f64 + r.w as f64 / 2.0;
            sy += r.y as f64 + r.h as f64 / 2.0;
        }
        let n = uids.len() as f64;
        let origin = TileVec::new((sx / n - 0.5).floor() as i32, (sy / n - 0.5).floor() as i32);
        for e in &mut entities {
            e.static_map.origin = e.static_map.origin - origin;
        }
        Some(Blueprint {
            entities,
            is_next_paste_free: false,
        })
    }

    /// `layer`.
    pub fn layer(&self) -> Layer {
        self.entities.first().map_or(Layer::Regular, |e| e.layer)
    }

    /// `getCost()`.
    pub fn cost(&self) -> i64 {
        find_nice_integer_value(4.0 * (self.entities.len() as f64).powf(1.1)) as i64
    }

    /// `getIsEffectivelyFree(root)` (the regular mode has no free paste).
    pub fn is_effectively_free(&self) -> bool {
        self.is_next_paste_free || self.cost() == 0
    }

    /// `canAfford(root)`.
    pub fn can_afford(&self, world: &World) -> bool {
        self.is_effectively_free()
            || world.hub_goals.stored_shapes.get(BLUEPRINT_SHAPE_KEY) >= self.cost()
    }

    /// `rotateCw()`.
    pub fn rotate_cw(&mut self) {
        for e in &mut self.entities {
            let s = &mut e.static_map;
            s.rotation = s.rotation.plus(Rotation::R90);
            s.original_rotation = s.original_rotation.plus(Rotation::R90);
            s.origin = s.origin.rotated(Rotation::R90);
        }
    }

    /// `rotateCcw()`: three clockwise turns.
    pub fn rotate_ccw(&mut self) {
        for _ in 0..3 {
            self.rotate_cw();
        }
    }

    /// The building `index` placed at `tile`.
    pub fn entity_at(&self, index: usize, tile: TileVec) -> Building {
        let e = &self.entities[index];
        fresh_copy(e, e.static_map.origin + tile)
    }

    /// `checkCanPlaceEntity(entity, { offset: tile })` for building `index`.
    pub fn can_place_entity(&self, world: &World, index: usize, tile: TileVec) -> bool {
        world.check_can_place_entity(&self.entity_at(index, tile), true)
    }

    /// `canPlace(root, tile)`: whether any of it fits.
    pub fn can_place(&self, world: &World, tile: TileVec) -> bool {
        (0..self.entities.len()).any(|i| self.can_place_entity(world, i, tile))
    }

    /// `tryPlace(root, tile)`: places what fits (a bulk, immutable
    /// operation: belts keep their copied directions) and pays for it if
    /// anything was placed. Returns whether anything was.
    pub fn try_place(&mut self, world: &mut World, tile: TileVec) -> bool {
        let was_immutable = world.immutable_operation_running;
        world.immutable_operation_running = true;
        let mut count = 0;
        for i in 0..self.entities.len() {
            let entity = self.entity_at(i, tile);
            if !world.check_can_place_entity(&entity, true) {
                continue;
            }
            world.place_entity(entity);
            count += 1;
        }
        world.immutable_operation_running = was_immutable;
        let consumed = count != 0;
        if consumed {
            if !self.is_effectively_free() {
                // `takeShapeByKey`.
                let cost = self.cost();
                world
                    .hub_goals
                    .stored_shapes
                    .add(BLUEPRINT_SHAPE_KEY, -cost);
            }
            self.is_next_paste_free = false;
        }
        consumed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::{MetaBuilding, Variant};

    #[test]
    fn cost_follows_upstreams_formula() {
        let costs: Vec<i64> = [1usize, 2, 5, 10, 50, 100]
            .iter()
            .map(|&n| {
                let b = Blueprint {
                    entities: vec![
                        MetaBuilding::Trash.create_entity(
                            TileVec::new(0, 0),
                            Rotation::R0,
                            Rotation::R0,
                            0,
                            Variant::Default
                        );
                        n
                    ],
                    is_next_paste_free: false,
                };
                b.cost()
            })
            .collect();
        // findNiceIntegerValue(4 * n^1.1)
        assert_eq!(costs, vec![4, 8, 20, 50, 280, 620]);
    }
}
