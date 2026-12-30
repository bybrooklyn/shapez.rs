//! The simulation world: the subset of upstream `GameRoot` needed so far
//! (map, entity manager, clock, upgrade levels, the ported systems' state)
//! plus the placement logic of `logic.js` (`GameLogic`) and the game loop
//! of `core.js` (`GameCore.updateLogic`).
//!
//! # Game loop
//!
//! [`World::advance`] is `GameTime.performTicks(frameMs, updateLogic)`: the
//! frame time goes into a budget and every whole tick that fits runs
//! [`World::update_logic`], which updates the systems in upstream's order
//! (`GameSystemManager.systemUpdateOrder`). The systems ported so far, in
//! that order: belt, underground belt, miner, storage, item processor,
//! filter, item producer, item ejector, hub, constant signal, lever, wire,
//! logic gate, belt reader, constant producer, goal acceptor (the last two
//! and the zone's placement check are puzzle mode's; see `puzzle.rs`).
//! After the ticks of a frame, production statistics may start a new slice.
//! Upstream's other systems are render-only (item acceptor animations, map
//! resources, static map entities, wired pins, belt underlays, display,
//! processor overlays); see PARITY.md.
//!
//! # Signals
//!
//! Upstream wires systems together with signals. Their effect is reproduced
//! as direct calls:
//!
//! - `entityAdded`: belt system (`onEntityAdded`, then
//!   `updateSurroundingBeltPlacement`), the item ejector and underground belt
//!   stale-area checkers, the miner system's chain recompute flag, the wire
//!   system's stale area and recompute flag.
//! - `entityDestroyed`: the same listeners.
//! - `entityChanged` (sent by the belt and wire systems when they re-orient
//!   a belt or wire): the stale-area checkers, the miner flag and the wire
//!   system's recompute flag.
//! - `entityManuallyPlaced`: tunnel smart placement.
//!
//! The stale-area checkers and the miner flag only grow a rectangle or set a
//! flag, so their order relative to each other doesn't matter.

use crate::analytics::ProductionAnalytics;
use crate::belt::BeltSystem;
use crate::building::{MetaBuilding, Variant, building_data};
use crate::ejector::StaleArea;
use crate::entity::{Building, Entity, EntityId, EntityManager};
use crate::geometry::{Rotation, TileVec};
use crate::hub_goals::{HubGoals, Improvements};
use crate::levels::UpgradeId;
use crate::map::{BaseMap, Layer};
use crate::time::{DynamicTickrate, GameTime};
use crate::wires::WireSystem;

/// The simulation world.
#[derive(Debug, Clone)]
pub struct World {
    pub map: BaseMap,
    pub entities: EntityManager,
    pub belts: BeltSystem,
    /// `root.time`.
    pub time: GameTime,
    /// `root.dynamicTickrate`.
    pub tickrate: DynamicTickrate,
    /// `hubGoals.upgradeImprovements`.
    pub improvements: Improvements,
    /// The item ejector system's `staleAreaDetector`.
    pub ejector_stale_area: StaleArea,
    /// The underground belt system's `staleAreaWatcher`.
    pub underground_stale_area: StaleArea,
    /// `MinerSystem.needsRecompute`: forget cached miner chains next update.
    pub miner_needs_recompute: bool,
    /// The setting `enableTunnelSmartplace` (default on).
    pub enable_tunnel_smartplace: bool,
    /// `root.gameInitialized`: systems ignore entity signals while loading.
    pub game_initialized: bool,
    /// `root.immutableOperationRunning`.
    pub immutable_operation_running: bool,
    /// `root.hubGoals`: level, rewards, stored shapes, upgrade levels.
    pub hub_goals: HubGoals,
    /// `root.productionAnalytics`.
    pub analytics: ProductionAnalytics,
    /// The wire system: networks and the wires waiting for a new shape.
    pub wires: WireSystem,
    /// `root.currentLayer`: the layer the player edits (not saved).
    pub current_layer: Layer,
    /// The acceptors' consumption animations (render state, not saved).
    pub acceptor_animations: crate::acceptor_anim::AcceptorAnimations,
    /// The machines and storages their steps pass by.
    pub processor_sleep: crate::item_processor::Sleepers,
    pub storage_sleep: crate::item_processor::Sleepers,
    /// The setting `simplifiedBelts`: no consumption animations.
    pub simplified_belts: bool,
    /// `camera.getIsMapOverlayActive()`, set by the app each frame: the
    /// acceptor animations hold their ticks while it is.
    pub map_overview_active: bool,
    /// `root.gameMode`.
    pub mode: crate::puzzle::GameMode,
    /// `GoalAcceptorSystem.puzzleCompleted`.
    pub puzzle_completed: bool,
    /// The `puzzleComplete` signal, waiting to be taken by the app.
    pub puzzle_complete_signal: bool,
}

/// What the entity-signal listeners need of a building's table components.
#[derive(Clone, Copy)]
struct TableParts {
    ejector: bool,
    underground: bool,
    chainable_miner: bool,
}

impl World {
    /// A fresh, initialized world at the given tick rate (the setting
    /// `refreshRate`, default 60) and upgrade levels.
    pub fn new(seed: i64, tick_rate: f64, improvements: Improvements) -> World {
        let hub_goals = HubGoals::new(seed);
        let analytics = ProductionAnalytics::new(&hub_goals.stored_shapes);
        World {
            map: BaseMap::new(seed),
            entities: EntityManager::new(),
            belts: BeltSystem::new(),
            time: GameTime::default(),
            tickrate: DynamicTickrate::new(tick_rate),
            improvements,
            ejector_stale_area: StaleArea::default(),
            underground_stale_area: StaleArea::default(),
            miner_needs_recompute: true,
            enable_tunnel_smartplace: true,
            game_initialized: true,
            immutable_operation_running: false,
            hub_goals,
            analytics,
            wires: WireSystem::default(),
            current_layer: Layer::Regular,
            acceptor_animations: Default::default(),
            processor_sleep: Default::default(),
            storage_sleep: Default::default(),
            simplified_belts: false,
            map_overview_active: false,
            mode: crate::puzzle::GameMode::regular(),
            puzzle_completed: false,
            puzzle_complete_signal: false,
        }
    }

    /// A new regular game (`GameCore.initNewGame`): a fresh world with the
    /// hub placed at (-2, -2), before the game counts as initialized (so no
    /// system reacts to it being added).
    pub fn new_game(seed: i64, tick_rate: f64, improvements: Improvements) -> World {
        let mut world = World::new(seed, tick_rate, improvements);
        world.game_initialized = false;
        let hub = MetaBuilding::Hub.create_entity(
            TileVec::new(-2, -2),
            Rotation::R0,
            Rotation::R0,
            0,
            Variant::Default,
        );
        let uid = world.entities.generate_uid();
        world
            .map
            .place_static_entity(uid, hub.static_map.tile_space_bounds(), hub.layer);
        world.register_entity(hub, uid);
        world.game_initialized = true;
        world
    }

    /// `HubGoals.tryUnlockUpgrade(upgradeId)`: buys the next tier of an
    /// upgrade if the hub has stored enough shapes.
    pub fn try_unlock_upgrade(&mut self, id: UpgradeId) -> bool {
        self.hub_goals
            .try_unlock_upgrade(id, &mut self.improvements)
    }

    /// A fresh world with upstream's defaults: 60 ticks per second, no
    /// upgrades.
    pub fn with_defaults(seed: i64) -> World {
        World::new(seed, 60.0, Improvements::default())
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
        // The puzzle editor's locked buildings.
        if self
            .mode
            .is_locked(building_data(entity.static_map.code).meta)
        {
            return false;
        }
        // The prePlacementCheck signal: wired pins, then the puzzle zone.
        !self.pins_block_placement(entity) && !self.zone_blocks_placement(&rect)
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
        Some(self.place_entity(entity))
    }

    /// `freeEntityAreaBeforeBuild`, `map.placeStaticEntity` and
    /// `entityMgr.registerEntity` for an entity that fits
    /// ([`World::check_can_place_entity`]): returns its new uid.
    pub fn place_entity(&mut self, entity: Building) -> EntityId {
        self.free_entity_area_before_build(&entity);
        let uid = self.entities.generate_uid();
        let bounds = entity.static_map.tile_space_bounds();
        self.map.place_static_entity(uid, bounds, entity.layer);
        self.register_entity(entity, uid);
        uid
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
        let uid = self.try_place_building(
            building,
            tile,
            rotation,
            rotation_variant,
            base_rotation,
            variant,
        )?;
        // signals.entityManuallyPlaced
        self.underground_on_entity_manually_placed(uid);
        Some(uid)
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
        // signals.freeEntityAreaBeforeBuild: wires under the new pins go.
        self.pins_free_area_before_build(entity);
    }

    /// `GameLogic.canDeleteBuilding(building)`.
    pub fn can_delete_building(&self, building: EntityId) -> bool {
        self.entities.get(building).is_some_and(|e| {
            building_data(e.static_map.code)
                .meta
                .is_removable(self.mode.is_editor())
        })
    }

    /// `GameLogic.tryDeleteBuilding(building)`: removes it from the map,
    /// destroys it immediately and notifies systems.
    pub fn try_delete_building(&mut self, building: EntityId) -> bool {
        if !self.can_delete_building(building) {
            return false;
        }
        self.destroy_building(building);
        true
    }

    /// `map.removeStaticEntity` + `destroyEntity` + `processDestroyList`,
    /// without the removability check.
    pub fn destroy_building(&mut self, building: EntityId) {
        let Some((bounds, layer)) = self
            .entities
            .get(building)
            .map(|e| (e.static_map.tile_space_bounds(), e.layer))
        else {
            return;
        };
        self.map.remove_static_entity(bounds, layer);
        let entity = self.entities.unregister(building).expect("checked above");
        self.acceptor_animations.remove(building);
        self.on_entity_destroyed(&entity);
    }

    /// Calls `clear()` on every component of the building, as the mass
    /// selector's "clear" (`massSelectClear`, B) does: belts drop the items
    /// on their whole path, ejectors, processors, underground belts and
    /// miners drop what they hold. Storage keeps its contents (it has no
    /// `clear`).
    pub fn clear_building_contents(&mut self, building: EntityId) {
        let Some(crate::entity::PartsMut {
            entity: e,
            item_ejector,
            item_processor,
            underground_belt,
            miner,
            ..
        }) = self.entities.parts_mut(building)
        else {
            return;
        };
        let path = e.belt.as_ref().and_then(|b| b.assigned_path);
        self.processor_sleep.clear();
        self.storage_sleep.clear();
        if let Some(ej) = item_ejector {
            for slot in &mut ej.slots {
                slot.item = None;
                slot.last_item = None;
                slot.progress = 0.0;
            }
        }
        if let Some(p) = item_processor {
            p.next_output_slot = 0;
            p.clear_inputs(|id| self.belts.wake(id));
            p.clear_charges();
            p.bonus_time = 0.0;
            p.queued_ejects.clear();
        }
        if let Some(u) = underground_belt {
            u.pending_items.clear();
        }
        if let Some(m) = miner {
            m.item_chain_buffer.clear();
        }
        if let Some(f) = e.filter_mut() {
            f.pending_items_to_leave_through.clear();
            f.pending_items_to_reject.clear();
        }
        if let Some(g) = e.goal_acceptor_mut() {
            g.clear();
        }
        if let Some(r) = e.belt_reader_mut() {
            r.last_item_times.clear();
            r.last_item = None;
            r.last_throughput = 0.0;
            r.last_throughput_computation = 0.0;
        }
        if let Some(id) = path {
            self.belts.get_mut(id).clear_all_items();
        }
    }

    /// Deletes whatever building occupies the tile on the regular layer.
    pub fn delete_building_at(&mut self, tile: TileVec) -> bool {
        self.delete_building_at_layer(tile, crate::map::Layer::Regular)
    }

    /// Deletes whatever building occupies the tile on `layer`.
    pub fn delete_building_at_layer(&mut self, tile: TileVec, layer: crate::map::Layer) -> bool {
        match self.map.layer_content_xy(tile.x, tile.y, layer) {
            Some(id) => self.try_delete_building(id),
            None => false,
        }
    }

    /// `EntityManager.registerEntity` + the `entityAdded` signal.
    pub(crate) fn register_entity(&mut self, entity: Building, uid: EntityId) {
        self.entities.register(entity, uid);
        if !self.game_initialized {
            // Nothing below listens while a game is loading.
            return;
        }
        self.belt_on_entity_added(uid);
        let bounds = self
            .entities
            .get(uid)
            .expect("just registered")
            .static_map
            .tile_space_bounds();
        self.belt_update_surrounding_placement(bounds);
        let entity = self.entities.get(uid).expect("just registered").clone();
        let parts = self.table_parts_of(uid);
        self.notify_entity_watchers(&entity, parts, true);
    }

    /// The `entityDestroyed` signal.
    fn on_entity_destroyed(&mut self, building: &Building) {
        let entity = &building.entity;
        self.belt_on_entity_destroyed(entity);
        self.belt_update_surrounding_placement(entity.static_map.tile_space_bounds());
        let parts = TableParts {
            ejector: building.item_ejector.is_some(),
            underground: building.underground_belt.is_some(),
            chainable_miner: building.miner.as_ref().is_some_and(|m| m.chainable),
        };
        self.notify_entity_watchers(entity, parts, true);
    }

    /// The `entityChanged` signal.
    pub(crate) fn on_entity_changed(&mut self, id: EntityId) {
        let entity = self.entities.get(id).expect("changed entity").clone();
        let parts = self.table_parts_of(id);
        self.notify_entity_watchers(&entity, parts, false);
    }

    /// Which of the entity-signal listeners' table components the
    /// registered building has.
    fn table_parts_of(&self, uid: EntityId) -> TableParts {
        TableParts {
            ejector: self.entities.ejectors.row(uid).is_some(),
            underground: self.entities.undergrounds.row(uid).is_some(),
            chainable_miner: self.entities.miner(uid).is_some_and(|m| m.chainable),
        }
    }

    /// The listeners that only record that something changed: the stale-area
    /// checkers of the item ejector system (ejector, acceptor or belt; one
    /// tile around) and of the underground belt system (nine tiles around),
    /// the miner system's chain flag and the wire system's stale area and
    /// recompute flag. `added_or_destroyed` is false for `entityChanged`.
    fn notify_entity_watchers(
        &mut self,
        entity: &Entity,
        parts: TableParts,
        added_or_destroyed: bool,
    ) {
        let has_ejector = parts.ejector;
        if !self.game_initialized {
            return;
        }
        self.ejector_stale_area.on_entity_signal(
            entity,
            has_ejector || entity.item_acceptor.is_some() || entity.belt.is_some(),
            1,
        );
        self.underground_on_entity_signal(entity, parts.underground);
        if parts.chainable_miner {
            // MinerSystem.onEntityChanged
            self.miner_needs_recompute = true;
        }
        self.wires_on_entity_signal(entity, added_or_destroyed);
    }

    /// `GameCore.updateLogic()`: one logic tick, all systems in upstream's
    /// update order. Does not advance the clock; see [`World::advance`].
    pub fn update_logic(&mut self) {
        // entityMgr.update(): processDestroyList. Buildings are destroyed
        // immediately by try_delete_building, so the list is always empty.
        // The acceptors before the belts, which start their animations.
        self.acceptor_update();
        self.belt_update();
        self.underground_update();
        self.miner_update();
        self.storage_update();
        self.item_processor_update();
        self.filter_update();
        self.item_producer_update();
        self.ejector_update();
        // (mapResources only draws.)
        self.hub_update();
        // (staticMapEntities, wiredPins and beltUnderlays only draw.)
        self.constant_signal_update();
        self.lever_update();
        self.wire_update();
        self.logic_gate_update();
        self.belt_reader_update();
        // (display and itemProcessorOverlays only draw.)
        self.constant_producer_update();
        self.goal_acceptor_update();
        // (zone only checks placements and draws.)
    }

    /// `HubSystem.update()`: feeds the current goal to each hub's wire output.
    fn hub_update(&mut self) {
        let goal = crate::Item::Shape(self.hub_goals.current_goal.definition);
        for entity in self.entities.iter_mut_with(crate::entity::Component::Hub) {
            if entity.hub {
                entity.wired_pins_mut().expect("hub has wired pins").slots[0].value = Some(goal);
            }
        }
    }

    /// `GameTime.performTicks(deltaMs, updateLogic)`: adds a frame of
    /// `delta_ms` milliseconds to the time budget and runs every whole tick
    /// that fits. Returns the number of ticks run.
    pub fn advance(&mut self, delta_ms: f64) -> u64 {
        self.advance_with(delta_ms, World::update_logic)
    }

    /// [`World::advance`] with `tick` run for each logic tick in place of
    /// `update_logic` (which it must call), to time the ticks.
    pub fn advance_with(&mut self, delta_ms: f64, mut tick: impl FnMut(&mut World)) -> u64 {
        self.time
            .add_delta_to_budget(delta_ms, false, &self.tickrate);
        let mut ticks = 0;
        while self.time.take_tick(&self.tickrate) {
            ticks += 1;
            tick(self);
            self.time.advance_clock(&self.tickrate);
        }
        // GameCore.tick: productionAnalytics.update() after the ticks.
        self.analytics
            .update(self.time.now(), &self.hub_goals.stored_shapes);
        ticks
    }

    /// One frame of exactly one tick's length (`advance(deltaMs)`): runs one
    /// tick unless frames of other lengths left time in the budget.
    pub fn tick(&mut self) -> u64 {
        self.advance(self.tickrate.delta_ms)
    }
}
