//! The simulation world: the subset of upstream `GameRoot` needed so far
//! (map, entity manager, belt system, belt speed, tick length) plus the
//! placement logic of `logic.js` (`GameLogic`).
//!
//! Upstream wires systems together with signals. Their effect on the systems
//! ported so far is reproduced here as direct calls in upstream's listener
//! order:
//!
//! - `entityAdded`: `BeltSystem.onEntityAdded`, then
//!   `BeltSystem.updateSurroundingBeltPlacement`.
//! - `entityDestroyed`: `BeltSystem.onEntityDestroyed`, then
//!   `BeltSystem.updateSurroundingBeltPlacement`.
//!
//! Listeners that belong to systems not ported yet (wired pins' placement
//! checks, wires, miners, the map view cache) have no effect on belts and will
//! be added with their systems.

use crate::belt::{BELT_SPEED_ITEMS_PER_SECOND, BeltSystem};
use crate::building::{MetaBuilding, Variant, building_data};
use crate::entity::{Entity, EntityId, EntityManager};
use crate::geometry::{Rotation, TileVec};
use crate::map::BaseMap;

/// The simulation world.
#[derive(Debug, Clone)]
pub struct World {
    pub map: BaseMap,
    pub entities: EntityManager,
    pub belts: BeltSystem,
    /// `hubGoals.getBeltBaseSpeed()`: `beltSpeedItemsPerSecond *
    /// upgradeImprovements.belt` (items per second).
    pub belt_base_speed: f64,
    /// `dynamicTickrate.deltaSeconds`: simulated seconds per tick.
    pub delta_seconds: f64,
    /// `root.gameInitialized`: systems ignore entity signals while loading.
    pub game_initialized: bool,
    /// `root.immutableOperationRunning`.
    pub immutable_operation_running: bool,
}

impl World {
    /// A fresh, initialized world with the base belt speed and the given tick
    /// length.
    pub fn new(seed: i64, delta_seconds: f64) -> World {
        World {
            map: BaseMap::new(seed),
            entities: EntityManager::new(),
            belts: BeltSystem::new(),
            belt_base_speed: BELT_SPEED_ITEMS_PER_SECOND,
            delta_seconds,
            game_initialized: true,
            immutable_operation_running: false,
        }
    }

    /// `GameLogic.checkCanPlaceEntity(entity, { allowReplaceBuildings: true })`.
    pub fn check_can_place_entity(&self, entity: &Entity, allow_replace_buildings: bool) -> bool {
        let rect = entity.static_map.tile_space_bounds();
        for x in rect.x..rect.right() {
            for y in rect.y..rect.bottom() {
                if let Some(other) = self.map.layer_content_xy(x, y, entity.layer) {
                    let other = self
                        .entities
                        .get(other)
                        .expect("map references unregistered entity");
                    let data = building_data(other.static_map.code);
                    if !allow_replace_buildings
                        || !data
                            .meta
                            .is_replaceable(data.variant, data.rotation_variant)
                    {
                        return false;
                    }
                }
            }
        }
        // Upstream also consults the puzzle editor's locked buildings and the
        // prePlacementCheck signal (wired pins vs. wires, puzzle zones); none
        // of those can veto anything in a world without wires or puzzles.
        true
    }

    /// `GameLogic.tryPlaceBuilding(...)`: returns the new entity's uid.
    pub fn try_place_building(
        &mut self,
        building: MetaBuilding,
        origin: TileVec,
        rotation: Rotation,
        rotation_variant: u8,
        original_rotation: Rotation,
        variant: Variant,
    ) -> Option<EntityId> {
        let entity = building.create_entity(
            origin,
            rotation,
            original_rotation,
            rotation_variant,
            variant,
        );
        if !self.check_can_place_entity(&entity, true) {
            return None;
        }
        self.free_entity_area_before_build(&entity);
        let uid = self.entities.generate_uid();
        let bounds = entity.static_map.tile_space_bounds();
        self.map.place_static_entity(uid, bounds, entity.layer);
        self.register_entity(entity, uid);
        Some(uid)
    }

    /// What the building placer does on a click
    /// (`HUDBuildingPlacerLogic.tryPlaceCurrentBuildingAt`): orient the
    /// building for the tile, then try to place it.
    pub fn place_building_like_player(
        &mut self,
        building: MetaBuilding,
        tile: TileVec,
        base_rotation: Rotation,
        variant: Variant,
    ) -> Option<EntityId> {
        let (rotation, rotation_variant) = building
            .compute_optimal_direction_and_rotation_variant_at_tile(
                &self.map,
                &self.entities,
                tile,
                base_rotation,
                variant,
            );
        self.try_place_building(
            building,
            tile,
            rotation,
            rotation_variant,
            base_rotation,
            variant,
        )
    }

    /// `GameLogic.freeEntityAreaBeforeBuild(entity)`.
    fn free_entity_area_before_build(&mut self, entity: &Entity) {
        let rect = entity.static_map.tile_space_bounds();
        for x in rect.x..rect.right() {
            for y in rect.y..rect.bottom() {
                if let Some(contents) = self.map.layer_content_xy(x, y, entity.layer) {
                    let other = self
                        .entities
                        .get(contents)
                        .expect("map references unregistered entity");
                    let data = building_data(other.static_map.code);
                    assert!(
                        data.meta
                            .is_replaceable(data.variant, data.rotation_variant),
                        "Tried to replace non-repleaceable entity"
                    );
                    assert!(
                        self.try_delete_building(contents),
                        "Tried to replace non-repleaceable entity #2"
                    );
                }
            }
        }
    }

    /// `GameLogic.canDeleteBuilding(building)`.
    pub fn can_delete_building(&self, building: EntityId) -> bool {
        self.entities
            .get(building)
            .is_some_and(|e| building_data(e.static_map.code).meta.is_removable())
    }

    /// `GameLogic.tryDeleteBuilding(building)`: removes it from the map,
    /// destroys it immediately and notifies systems.
    pub fn try_delete_building(&mut self, building: EntityId) -> bool {
        if !self.can_delete_building(building) {
            return false;
        }
        let (bounds, layer) = {
            let e = self.entities.get(building).expect("checked above");
            (e.static_map.tile_space_bounds(), e.layer)
        };
        self.map.remove_static_entity(bounds, layer);
        // destroyEntity + processDestroyList
        let entity = self.entities.unregister(building).expect("checked above");
        self.on_entity_destroyed(&entity);
        true
    }

    /// Deletes whatever building occupies the tile on the regular layer.
    pub fn delete_building_at(&mut self, tile: TileVec) -> bool {
        match self
            .map
            .layer_content_xy(tile.x, tile.y, crate::map::Layer::Regular)
        {
            Some(id) => self.try_delete_building(id),
            None => false,
        }
    }

    /// `EntityManager.registerEntity` + the `entityAdded` signal.
    fn register_entity(&mut self, entity: Entity, uid: EntityId) {
        self.entities.register(entity, uid);
        self.belt_on_entity_added(uid);
        let bounds = self
            .entities
            .get(uid)
            .expect("just registered")
            .static_map
            .tile_space_bounds();
        self.belt_update_surrounding_placement(bounds);
    }

    /// The `entityDestroyed` signal.
    fn on_entity_destroyed(&mut self, entity: &Entity) {
        self.belt_on_entity_destroyed(entity);
        self.belt_update_surrounding_placement(entity.static_map.tile_space_bounds());
    }

    /// Advances the simulation by one tick (systems ported so far: belts).
    pub fn tick(&mut self) {
        self.belt_update();
    }
}
