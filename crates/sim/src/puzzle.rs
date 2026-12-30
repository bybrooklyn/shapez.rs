//! Puzzle mode (upstream `game/modes/puzzle*.js`, the goal acceptor and
//! constant producer systems, `systems/zone.js` and
//! `savegame/puzzle_serializer.js`).
//!
//! A [`GameMode`] says which rules a [`World`] plays by. The regular game
//! is the default; the two puzzle modes (the editor and play) have a
//! buildable zone, no hub, no resources, no wires, a fixed tick rate of 300
//! and the throughput-independent speeds of `hubGoals.get*BaseSpeed`.

use crate::building::{MetaBuilding, Variant, building_data};
use crate::color::Color;
use crate::entity::EntityId;
use crate::geometry::{Rotation, TileRect, TileVec};
use crate::hub_goals::{BELT_SPEED_ITEMS_PER_SECOND, Improvements};
use crate::item::Item;
use crate::save::value::{Object, Value};
use crate::shape::Shape;
use crate::world::World;

/// `globalConfig.goalAcceptorItemsRequired`.
pub const GOAL_ACCEPTOR_ITEMS_REQUIRED: u32 = 12;
/// `globalConfig.goalAcceptorsPerProducer`.
pub const GOAL_ACCEPTORS_PER_PRODUCER: f64 = 5.0;
/// `globalConfig.puzzleModeSpeed`.
pub const PUZZLE_MODE_SPEED: f64 = 3.0;
/// `globalConfig.puzzleMinBoundsSize`.
pub const PUZZLE_MIN_BOUNDS_SIZE: i32 = 2;
/// `globalConfig.puzzleMaxBoundsSize`.
pub const PUZZLE_MAX_BOUNDS_SIZE: i32 = 20;
/// `globalConfig.puzzleValidationDurationSeconds`.
pub const PUZZLE_VALIDATION_DURATION_SECONDS: f64 = 30.0;
/// `PuzzleGameMode.getFixedTickrate()`.
pub const PUZZLE_TICK_RATE: f64 = 300.0;

/// `enumGameModeIds`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameModeId {
    Regular,
    PuzzleEdit,
    PuzzlePlay,
}

impl GameModeId {
    /// The id as upstream names it (`regular`, `puzzleEditMode`,
    /// `puzzlePlayMode`).
    pub fn name(self) -> &'static str {
        match self {
            GameModeId::Regular => "regular",
            GameModeId::PuzzleEdit => "puzzleEditMode",
            GameModeId::PuzzlePlay => "puzzlePlayMode",
        }
    }
}

/// The buildings no puzzle shows: `PuzzleEditGameMode.hiddenBuildings`.
pub const PUZZLE_EDIT_HIDDEN: &[MetaBuilding] = &[
    MetaBuilding::Storage,
    MetaBuilding::Reader,
    MetaBuilding::Filter,
    MetaBuilding::Display,
    MetaBuilding::Lever,
    MetaBuilding::ItemProducer,
    MetaBuilding::Miner,
    MetaBuilding::Wire,
    MetaBuilding::WireTunnel,
    MetaBuilding::ConstantSignal,
    MetaBuilding::LogicGate,
    MetaBuilding::VirtualProcessor,
    MetaBuilding::Analyzer,
    MetaBuilding::Comparator,
    MetaBuilding::Transistor,
];

/// `RegularGameMode.hiddenBuildings` (outside the sandbox).
pub const REGULAR_HIDDEN: &[MetaBuilding] = &[
    MetaBuilding::ConstantProducer,
    MetaBuilding::GoalAcceptor,
    MetaBuilding::Block,
    MetaBuilding::ItemProducer,
];

/// The rules of the game being played (`root.gameMode`).
#[derive(Debug, Clone, PartialEq)]
pub struct GameMode {
    pub id: GameModeId,
    /// `zoneWidth` / `zoneHeight` (puzzles only; 8x6 by default).
    pub zone_width: i32,
    pub zone_height: i32,
    /// `hiddenBuildings`: what the toolbar leaves out and the pipette won't
    /// pick.
    pub hidden_buildings: Vec<MetaBuilding>,
    /// The editor toolbar's `puzzleLocked` buildings: the puzzle hides them
    /// from the player, and the editor can't place them meanwhile.
    pub locked_buildings: Vec<MetaBuilding>,
}

impl Default for GameMode {
    fn default() -> Self {
        GameMode::regular()
    }
}

impl GameMode {
    /// `RegularGameMode`.
    pub fn regular() -> GameMode {
        GameMode {
            id: GameModeId::Regular,
            zone_width: 0,
            zone_height: 0,
            hidden_buildings: REGULAR_HIDDEN.to_vec(),
            locked_buildings: Vec::new(),
        }
    }

    /// `PuzzleEditGameMode` with the default 8x6 zone.
    pub fn puzzle_edit() -> GameMode {
        GameMode {
            id: GameModeId::PuzzleEdit,
            zone_width: 8,
            zone_height: 6,
            hidden_buildings: PUZZLE_EDIT_HIDDEN.to_vec(),
            locked_buildings: Vec::new(),
        }
    }

    /// `PuzzlePlayGameMode`: the editor's hidden buildings, the three puzzle
    /// buildings and whatever the puzzle excludes.
    pub fn puzzle_play(excluded: &[MetaBuilding]) -> GameMode {
        let mut hidden = vec![
            MetaBuilding::ConstantProducer,
            MetaBuilding::GoalAcceptor,
            MetaBuilding::Block,
        ];
        hidden.extend_from_slice(PUZZLE_EDIT_HIDDEN);
        hidden.extend_from_slice(excluded);
        GameMode {
            id: GameModeId::PuzzlePlay,
            zone_width: 8,
            zone_height: 6,
            hidden_buildings: hidden,
            locked_buildings: Vec::new(),
        }
    }

    pub fn is_puzzle(&self) -> bool {
        self.id != GameModeId::Regular
    }

    /// `getIsEditor()`.
    pub fn is_editor(&self) -> bool {
        self.id == GameModeId::PuzzleEdit
    }

    /// `hasHub()`.
    pub fn has_hub(&self) -> bool {
        !self.is_puzzle()
    }

    /// `hasResources()`: whether the map shows its resource patches.
    pub fn has_resources(&self) -> bool {
        !self.is_puzzle()
    }

    /// `getSupportsWires()`.
    pub fn supports_wires(&self) -> bool {
        !self.is_puzzle()
    }

    /// `getIsDeterministic()`.
    pub fn is_deterministic(&self) -> bool {
        self.is_puzzle()
    }

    /// `throughputDoesNotMatter()`.
    pub fn throughput_does_not_matter(&self) -> bool {
        self.is_puzzle()
    }

    /// `getHasFreeCopyPaste()`.
    pub fn has_free_copy_paste(&self) -> bool {
        self.is_puzzle()
    }

    /// `getIsSaveable()`.
    pub fn is_saveable(&self) -> bool {
        !self.is_puzzle()
    }

    /// `getFixedTickrate()`.
    pub fn fixed_tickrate(&self) -> Option<f64> {
        self.is_puzzle().then_some(PUZZLE_TICK_RATE)
    }

    /// `getMinimumZoom()`.
    pub fn minimum_zoom(&self) -> f64 {
        if self.is_puzzle() { 1.0 } else { 0.06 }
    }

    /// `getMaximumZoom()`.
    pub fn maximum_zoom(&self) -> f64 {
        if self.is_puzzle() { 4.0 } else { 3.5 }
    }

    /// `getCameraBounds()` (in tiles).
    pub fn camera_bounds(&self) -> Option<TileRect> {
        self.is_puzzle()
            .then(|| centered(self.zone_width + 20, self.zone_height + 20))
    }

    /// `getBuildableZones()[0]` (in tiles).
    pub fn buildable_zone(&self) -> Option<TileRect> {
        self.is_puzzle()
            .then(|| centered(self.zone_width, self.zone_height))
    }

    /// `isBuildingExcluded(building)`.
    pub fn is_building_excluded(&self, building: MetaBuilding) -> bool {
        self.hidden_buildings.contains(&building)
    }

    /// Whether the editor toolbar has `building` locked.
    pub fn is_locked(&self, building: MetaBuilding) -> bool {
        self.is_editor() && self.locked_buildings.contains(&building)
    }
}

/// `Rectangle.centered(width, height)`.
pub fn centered(width: i32, height: i32) -> TileRect {
    TileRect::new(-ceil_half(width), -ceil_half(height), width, height)
}

fn ceil_half(v: i32) -> i32 {
    (v + 1).div_euclid(2)
}

/// `Rectangle.intersectsFully(rect)`: `rect` lies entirely inside `zone`.
pub fn intersects_fully(zone: &TileRect, rect: &TileRect) -> bool {
    zone.x <= rect.x
        && zone.y <= rect.y
        && zone.right() >= rect.right()
        && zone.bottom() >= rect.bottom()
}

/// `GoalAcceptorComponent`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GoalAcceptor {
    /// The shape it wants (the editor sets it from the first delivery).
    pub item: Option<Item>,
    /// `lastDelivery`: the last item and when it came.
    pub last_delivery: Option<(Item, f64)>,
    /// `currentDeliveredItems`.
    pub current_delivered_items: u32,
    /// `displayPercentage`: the progress arc, eased by the renderer.
    pub display_percentage: f64,
}

impl GoalAcceptor {
    /// `clear()`.
    pub fn clear(&mut self) {
        self.last_delivery = None;
        self.current_delivered_items = 0;
        self.display_percentage = 0.0;
    }

    /// `clearItems()`: forgets the deliveries but keeps the arc where it is.
    pub fn clear_items(&mut self) {
        self.last_delivery = None;
        self.current_delivered_items = 0;
    }

    /// `getRequiredSecondsPerItem()`.
    pub fn required_seconds_per_item() -> f64 {
        GOAL_ACCEPTORS_PER_PRODUCER / (PUZZLE_MODE_SPEED * BELT_SPEED_ITEMS_PER_SECOND)
    }

    /// Whether it has had all the items it needs.
    pub fn is_satisfied(&self) -> bool {
        self.item.is_some() && self.current_delivered_items >= GOAL_ACCEPTOR_ITEMS_REQUIRED
    }

    /// `process_GOAL`: what the item processor does with a delivered item.
    pub fn deliver(&mut self, item: Item, now: f64, editor: bool) {
        match self.item {
            Some(wanted) if !item.equals(&wanted) => self.clear_items(),
            _ => {
                self.current_delivered_items =
                    (self.current_delivered_items + 1).min(GOAL_ACCEPTOR_ITEMS_REQUIRED);
            }
        }
        if editor {
            // While playing in the editor, the goal takes what it gets.
            self.item = Some(item);
        }
        self.last_delivery = Some((item, now));
    }
}

impl World {
    /// A new puzzle world (`GameCore.initNewGame` in a puzzle mode): no hub,
    /// a fixed tick rate of 300, every reward unlocked and the puzzle speeds.
    pub fn new_puzzle(seed: i64, mode: GameMode) -> World {
        assert!(mode.is_puzzle(), "new_puzzle needs a puzzle mode");
        let improvements = Improvements {
            puzzle: true,
            ..Improvements::default()
        };
        let mut world = World::new(seed, PUZZLE_TICK_RATE, improvements);
        world.hub_goals.no_story = true;
        world.mode = mode;
        world
    }

    /// The zone system's `prePlacementCheck`: in a puzzle, a building must lie
    /// entirely inside the zone.
    pub(crate) fn zone_blocks_placement(&self, bounds: &TileRect) -> bool {
        match self.mode.buildable_zone() {
            Some(zone) => !intersects_fully(&zone, bounds),
            None => false,
        }
    }

    /// `ItemProducerSystem.update()`: sandbox item producers emit whatever
    /// their wire input carries.
    pub(crate) fn item_producer_update(&mut self) {
        let ids: Vec<EntityId> = self
            .entities
            .with(crate::entity::Component::ItemProducer)
            .iter()
            .copied()
            .filter(|&id| {
                self.entities
                    .get(id)
                    .is_some_and(|e| e.wired_pins().is_some())
            })
            .collect();
        for id in ids {
            let value = {
                let e = self.entities.get(id).expect("listed above");
                let pins = e.wired_pins().as_ref().expect("listed above");
                self.wires
                    .slot_network(pins, 0)
                    .filter(|n| n.has_value())
                    .and_then(|n| n.current_value)
            };
            let Some(item) = value else { continue };
            if let Some(ejector) = self.entities.ejector_mut(id) {
                ejector.try_eject(0, item);
            }
        }
    }

    /// `ConstantProducerSystem.update()`: every tick, each constant producer
    /// puts its signal on its ejector (`tryEject(0, signal)`, which with no
    /// signal just clears the free slot's last item).
    pub(crate) fn constant_producer_update(&mut self) {
        for i in 0..self
            .entities
            .with(crate::entity::Component::ItemProducer)
            .len()
        {
            let id = self.entities.with(crate::entity::Component::ItemProducer)[i];
            let Some(crate::entity::PartsMut {
                entity: e,
                item_ejector,
                ..
            }) = self.entities.parts_mut(id)
            else {
                continue;
            };
            if !e.item_producer {
                continue;
            }
            let Some(signal) = e.constant_signal() else {
                continue;
            };
            let Some(ejector) = item_ejector else {
                continue;
            };
            match signal {
                Some(item) => {
                    ejector.try_eject(0, item);
                }
                None => {
                    if ejector.can_eject_on_slot(0) {
                        let slot = &mut ejector.slots[0];
                        slot.last_item = None;
                        slot.progress = 0.0;
                    }
                }
            }
        }
    }

    /// `GoalAcceptorSystem.update()`: goals that waited too long for the next
    /// item start over, and once every goal is satisfied (outside the editor)
    /// the puzzle is complete (`signals.puzzleComplete`, once).
    pub(crate) fn goal_acceptor_update(&mut self) {
        let now = self.time.now();
        let mut all_accepted = true;
        for e in self
            .entities
            .iter_mut_with(crate::entity::Component::GoalAcceptor)
        {
            let Some(goal) = e.goal_acceptor_mut() else {
                continue;
            };
            let Some((_, time)) = goal.last_delivery else {
                all_accepted = false;
                continue;
            };
            if now - time > GoalAcceptor::required_seconds_per_item() {
                goal.clear_items();
            }
            if goal.current_delivered_items < GOAL_ACCEPTOR_ITEMS_REQUIRED {
                all_accepted = false;
            }
        }
        if !self.puzzle_completed && self.game_initialized && all_accepted && !self.mode.is_editor()
        {
            self.puzzle_completed = true;
            self.puzzle_complete_signal = true;
        }
    }

    /// Takes the `puzzleComplete` signal: true once, the tick the last goal
    /// is satisfied.
    pub fn take_puzzle_complete(&mut self) -> bool {
        std::mem::take(&mut self.puzzle_complete_signal)
    }

    /// `HUDPuzzleEditorReview.validatePuzzle()`: the first problem, as a
    /// `puzzleMenu.validation` translation key, or `None` when the puzzle
    /// can be submitted.
    pub fn validate_puzzle(&self) -> Option<&'static str> {
        if !self.entities.iter().any(|e| e.constant_signal().is_some()) {
            return Some("noProducers");
        }
        let mut acceptors = self
            .entities
            .iter()
            .filter_map(|e| e.goal_acceptor().as_ref())
            .peekable();
        if acceptors.peek().is_none() {
            return Some("noGoalAcceptors");
        }
        for goal in acceptors {
            if goal.item.is_none() {
                return Some("goalAcceptorNoItem");
            }
            if goal.current_delivered_items < GOAL_ACCEPTOR_ITEMS_REQUIRED {
                return Some("goalAcceptorRateNotMet");
            }
        }
        if self
            .entities
            .iter()
            .any(|e| self.zone_blocks_placement(&e.static_map.tile_space_bounds()))
        {
            return Some("buildingOutOfBounds");
        }
        None
    }

    /// `GameLogic.clearAllBeltsAndItems()`: `clear()` on every component of
    /// every building (storage keeps its contents).
    pub fn clear_all_belts_and_items(&mut self) {
        let ids: Vec<EntityId> = self.entities.iter().map(|e| e.uid).collect();
        for id in ids {
            self.clear_building_contents(id);
        }
    }

    /// `HUDPuzzleEditorSettings.anyBuildingOutsideZone(width, height)`.
    pub fn any_building_outside_zone(&self, width: i32, height: i32) -> bool {
        if width.min(height) < PUZZLE_MIN_BOUNDS_SIZE {
            return true;
        }
        let zone = centered(width, height);
        self.entities
            .iter()
            .any(|e| !intersects_fully(&zone, &e.static_map.tile_space_bounds()))
    }

    /// `modifyZone(deltaW, deltaH)`: grows or shrinks the editor's zone.
    pub fn modify_zone(&mut self, delta_w: i32, delta_h: i32) -> ZoneChange {
        let w = self.mode.zone_width + delta_w;
        let h = self.mode.zone_height + delta_h;
        if w.min(h) < PUZZLE_MIN_BOUNDS_SIZE || w.max(h) > PUZZLE_MAX_BOUNDS_SIZE {
            return ZoneChange::Ignored;
        }
        if self.any_building_outside_zone(w, h) {
            return ZoneChange::BuildingsOutside;
        }
        self.mode.zone_width = w;
        self.mode.zone_height = h;
        ZoneChange::Changed
    }

    /// `trim()`: centers the buildings in the zone (re-placing them all
    /// when their bounds aren't centered), then shrinks the zone around
    /// them, width first.
    pub fn trim_zone(&mut self) {
        let buildings: Vec<EntityId> = self.entities.iter().map(|e| e.uid).collect();
        let Some(min_rect) = buildings
            .iter()
            .map(|&id| {
                self.entities
                    .get(id)
                    .expect("listed")
                    .static_map
                    .tile_space_bounds()
            })
            .reduce(|a, b| a.union(&b))
        else {
            return;
        };
        // `getCenter().round()`: `Math.round` rounds halves up.
        let round = |v: f64| (v + 0.5).floor() as i32;
        let dx = round(min_rect.x as f64 + min_rect.w as f64 / 2.0);
        let dy = round(min_rect.y as f64 + min_rect.h as f64 / 2.0);
        if dx != 0 || dy != 0 {
            self.mode.zone_width = PUZZLE_MAX_BOUNDS_SIZE;
            self.mode.zone_height = PUZZLE_MAX_BOUNDS_SIZE;
            self.clear_all_belts_and_items();
            let old: Vec<crate::entity::Entity> = buildings
                .iter()
                .map(|&id| self.entities.get(id).expect("listed").clone())
                .collect();
            for &id in &buildings {
                assert!(
                    self.try_delete_building(id),
                    "Failed to remove building in trim"
                );
            }
            for e in old {
                let data = building_data(e.static_map.code);
                let origin = TileVec::new(e.static_map.origin.x - dx, e.static_map.origin.y - dy);
                let uid = self
                    .try_place_building(
                        data.meta,
                        origin,
                        e.static_map.rotation,
                        data.rotation_variant,
                        e.static_map.original_rotation,
                        data.variant,
                    )
                    .expect("Failed to re-place building in trim");
                // `copyAdditionalStateTo`: constant signals, goal items and
                // levers keep their state.
                let placed = self.entities.get_mut(uid).expect("just placed");
                if e.constant_signal().is_some() && placed.constant_signal().is_some() {
                    placed.set_constant_signal(e.constant_signal());
                }
                if let (Some(from), Some(to)) = (e.goal_acceptor(), placed.goal_acceptor_mut()) {
                    to.item = from.item;
                }
                if e.lever().is_some() && placed.lever().is_some() {
                    placed.set_lever(e.lever());
                }
            }
        }
        let (mut w, mut h) = (self.mode.zone_width, self.mode.zone_height);
        while !self.any_building_outside_zone(w - 1, h) {
            w -= 1;
        }
        while !self.any_building_outside_zone(w, h - 1) {
            h -= 1;
        }
        self.mode.zone_width = w;
        self.mode.zone_height = h;
    }

    /// The editor's and the player's `resetPuzzle()`: every goal forgets its
    /// deliveries; the editor removes everything but goals, producers and
    /// blocks, the player everything removable.
    pub fn reset_puzzle(&mut self) {
        let editor = self.mode.is_editor();
        let ids: Vec<EntityId> = self.entities.iter().map(|e| e.uid).collect();
        for id in ids {
            let e = self.entities.get_mut(id).expect("listed");
            if let Some(goal) = e.goal_acceptor_mut() {
                goal.clear();
            }
            let meta = building_data(e.static_map.code).meta;
            let keep = if editor {
                matches!(
                    meta,
                    MetaBuilding::GoalAcceptor
                        | MetaBuilding::ConstantProducer
                        | MetaBuilding::Block
                )
            } else {
                !meta.is_removable(false)
            };
            if !keep {
                self.destroy_building(id);
            }
        }
    }

    /// `HUDBaseToolbar.toggleBuildingLock` and the unlock in
    /// `selectBuildingForPlacement`: locks or unlocks `building` on the
    /// editor's toolbar. Locking destroys every one of it on the map.
    pub fn set_building_locked(&mut self, building: MetaBuilding, locked: bool) {
        if !locked {
            self.mode.locked_buildings.retain(|&b| b != building);
            return;
        }
        if !self.mode.locked_buildings.contains(&building) {
            self.mode.locked_buildings.push(building);
        }
        let doomed: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|e| building_data(e.static_map.code).meta == building)
            .map(|e| e.uid)
            .collect();
        for id in doomed {
            self.destroy_building(id);
        }
    }
}

/// What [`World::modify_zone`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneChange {
    /// Out of the 2 to 20 range: nothing happens.
    Ignored,
    /// A building would end up outside (`puzzleResizeBadBuildings`).
    BuildingsOutside,
    Changed,
}

/// One building of a puzzle (`PuzzleGameData.buildings[]`).
#[derive(Debug, Clone, PartialEq)]
pub enum PuzzleBuilding {
    /// A constant producer with its item.
    Emitter {
        item: Item,
        pos: TileVec,
        rotation: Rotation,
    },
    /// A goal acceptor with the shape it wants.
    Goal {
        item: Item,
        pos: TileVec,
        rotation: Rotation,
    },
    Block {
        pos: TileVec,
        rotation: Rotation,
    },
}

/// `PuzzleGameData`: a puzzle as the editor saves it and the server keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct PuzzleGame {
    pub version: u32,
    pub buildings: Vec<PuzzleBuilding>,
    pub bounds: (i32, i32),
    /// Building ids, as upstream writes them.
    pub excluded_buildings: Vec<String>,
}

/// `PuzzleSerializer.parseItemCode(root, code)`: a color name or a shape
/// short key.
pub fn parse_item_code(code: &str) -> Option<Item> {
    let code = code.trim();
    if let Some(color) = Color::from_name(&code.to_lowercase()) {
        return Some(Item::Color(color));
    }
    if Shape::is_valid_short_key(code) {
        return Shape::parse(code).ok().map(Item::Shape);
    }
    None
}

impl PuzzleGame {
    /// `PuzzleSerializer.generateDumpFromGameRoot(root)`: the zone, the
    /// emitters, goals and blocks in entity order, and the locked buildings
    /// in registry order.
    pub fn from_world(world: &World) -> PuzzleGame {
        let mut buildings = Vec::new();
        for e in world.entities.iter() {
            let pos = e.static_map.origin;
            let rotation = e.static_map.rotation;
            if let Some(signal) = e.constant_signal() {
                let item = signal.expect("emitter has no item");
                buildings.push(PuzzleBuilding::Emitter {
                    item,
                    pos,
                    rotation,
                });
                continue;
            }
            if let Some(goal) = e.goal_acceptor() {
                let item = goal.item.expect("goal is missing item");
                buildings.push(PuzzleBuilding::Goal {
                    item,
                    pos,
                    rotation,
                });
                continue;
            }
            if crate::building::building_data(e.static_map.code).meta == MetaBuilding::Block {
                buildings.push(PuzzleBuilding::Block { pos, rotation });
            }
        }
        let excluded_buildings = MetaBuilding::REGISTRY_ORDER
            .iter()
            .filter(|b| world.mode.locked_buildings.contains(b))
            .map(|b| b.id().to_string())
            .collect();
        PuzzleGame {
            version: 1,
            buildings,
            bounds: (world.mode.zone_width, world.mode.zone_height),
            excluded_buildings,
        }
    }

    /// The buildings the puzzle excludes that the game knows.
    pub fn excluded(&self) -> Vec<MetaBuilding> {
        self.excluded_buildings
            .iter()
            .filter_map(|id| MetaBuilding::from_id(id))
            .collect()
    }

    /// `PuzzlePlayGameMode.loadPuzzle` / `PuzzleSerializer.deserializePuzzle`:
    /// sets the zone and places the buildings. Returns upstream's error text
    /// on failure.
    pub fn load_into(&self, world: &mut World) -> Result<(), String> {
        world.mode.zone_width = self.bounds.0;
        world.mode.zone_height = self.bounds.1;
        if self.version != 1 {
            return Err("invalid-version".into());
        }
        for building in &self.buildings {
            let (meta, pos, rotation) = match building {
                PuzzleBuilding::Emitter { pos, rotation, .. } => {
                    (MetaBuilding::ConstantProducer, pos, rotation)
                }
                PuzzleBuilding::Goal { pos, rotation, .. } => {
                    (MetaBuilding::GoalAcceptor, pos, rotation)
                }
                PuzzleBuilding::Block { pos, rotation } => (MetaBuilding::Block, pos, rotation),
            };
            let Some(uid) =
                world.try_place_building(meta, *pos, *rotation, 0, *rotation, Variant::Default)
            else {
                return Err(match building {
                    PuzzleBuilding::Emitter { .. } => "failed-to-place-emitter",
                    PuzzleBuilding::Goal { .. } => "failed-to-place-goal",
                    PuzzleBuilding::Block { .. } => "failed-to-place-block",
                }
                .into());
            };
            let e = world.entities.get_mut(uid).expect("just placed");
            match building {
                PuzzleBuilding::Emitter { item, .. } => e.set_constant_signal(Some(Some(*item))),
                PuzzleBuilding::Goal { item, .. } => {
                    e.goal_acceptor_mut().expect("goal component").item = Some(*item);
                }
                PuzzleBuilding::Block { .. } => {}
            }
        }
        Ok(())
    }

    /// The puzzle as upstream's JSON object.
    pub fn to_value(&self) -> Value {
        let pos = |p: &TileVec, r: &Rotation| {
            Value::Object(
                Object::new()
                    .with("x", Value::Number(p.x as f64))
                    .with("y", Value::Number(p.y as f64))
                    .with("r", Value::Number(r.degrees() as f64)),
            )
        };
        let buildings = self
            .buildings
            .iter()
            .map(|b| {
                Value::Object(match b {
                    PuzzleBuilding::Emitter {
                        item,
                        pos: p,
                        rotation,
                    } => Object::new()
                        .with("type", Value::String("emitter".into()))
                        .with("item", Value::String(item.as_copyable_key()))
                        .with("pos", pos(p, rotation)),
                    PuzzleBuilding::Goal {
                        item,
                        pos: p,
                        rotation,
                    } => Object::new()
                        .with("type", Value::String("goal".into()))
                        .with("item", Value::String(item.as_copyable_key()))
                        .with("pos", pos(p, rotation)),
                    PuzzleBuilding::Block { pos: p, rotation } => Object::new()
                        .with("type", Value::String("block".into()))
                        .with("pos", pos(p, rotation)),
                })
            })
            .collect();
        Value::Object(
            Object::new()
                .with("version", Value::Number(self.version as f64))
                .with("buildings", Value::Array(buildings))
                .with(
                    "bounds",
                    Value::Object(
                        Object::new()
                            .with("w", Value::Number(self.bounds.0 as f64))
                            .with("h", Value::Number(self.bounds.1 as f64)),
                    ),
                )
                .with(
                    "excludedBuildings",
                    Value::Array(
                        self.excluded_buildings
                            .iter()
                            .map(|s| Value::String(s.clone()))
                            .collect(),
                    ),
                ),
        )
    }

    /// Reads upstream's JSON object; the error is upstream's error text where
    /// it has one.
    pub fn from_value(value: &Value) -> Result<PuzzleGame, String> {
        let obj = value.as_object().ok_or("not an object")?;
        let num = |o: &Object, k: &str| o.get(k).and_then(Value::as_number);
        let version = num(obj, "version").ok_or("missing version")? as u32;
        let bounds = obj
            .get("bounds")
            .and_then(Value::as_object)
            .ok_or("missing bounds")?;
        let bounds = (
            num(bounds, "w").ok_or("missing bounds.w")? as i32,
            num(bounds, "h").ok_or("missing bounds.h")? as i32,
        );
        let mut buildings = Vec::new();
        for b in obj
            .get("buildings")
            .and_then(Value::as_array)
            .ok_or("missing buildings")?
        {
            let b = b.as_object().ok_or("bad building")?;
            let p = b.get("pos").and_then(Value::as_object).ok_or("bad pos")?;
            let pos = TileVec::new(
                num(p, "x").ok_or("bad pos")? as i32,
                num(p, "y").ok_or("bad pos")? as i32,
            );
            let rotation = Rotation::from_degrees(num(p, "r").ok_or("bad pos")? as i32)
                .ok_or("bad rotation")?;
            let kind = b.get("type").and_then(Value::as_str).unwrap_or("");
            let item = || {
                let code = b.get("item").and_then(Value::as_str).unwrap_or("");
                parse_item_code(code).ok_or_else(|| format!("bad-item:{code}"))
            };
            buildings.push(match kind {
                "emitter" => PuzzleBuilding::Emitter {
                    item: item()?,
                    pos,
                    rotation,
                },
                "goal" => PuzzleBuilding::Goal {
                    item: item()?,
                    pos,
                    rotation,
                },
                "block" => PuzzleBuilding::Block { pos, rotation },
                other => return Err(format!("invalid-building-type: {other}")),
            });
        }
        let excluded_buildings = obj
            .get("excludedBuildings")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Ok(PuzzleGame {
            version,
            buildings,
            bounds,
            excluded_buildings,
        })
    }
}

/// `PuzzleMetadata`: a puzzle as the server lists it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PuzzleMeta {
    pub id: i64,
    pub short_key: String,
    pub likes: f64,
    pub downloads: f64,
    pub completions: f64,
    /// 0 to 1, `None` while too few have played it.
    pub difficulty: Option<f64>,
    /// Seconds, `None` while too few have played it.
    pub average_time: Option<f64>,
    pub title: String,
    pub author: String,
    pub completed: bool,
}

impl PuzzleMeta {
    pub fn from_value(value: &Value) -> Result<PuzzleMeta, String> {
        let o = value.as_object().ok_or("not an object")?;
        let num = |k: &str| o.get(k).and_then(Value::as_number);
        let text = |k: &str| {
            o.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Ok(PuzzleMeta {
            id: num("id").ok_or("missing id")? as i64,
            short_key: text("shortKey"),
            likes: num("likes").unwrap_or(0.0),
            downloads: num("downloads").unwrap_or(0.0),
            completions: num("completions").unwrap_or(0.0),
            difficulty: num("difficulty"),
            average_time: num("averageTime"),
            title: text("title"),
            author: text("author"),
            completed: matches!(o.get("completed"), Some(Value::Bool(true))),
        })
    }
}

/// `PuzzleFullData`: what `/v1/puzzles/download/...` returns.
#[derive(Debug, Clone, PartialEq)]
pub struct PuzzleFull {
    pub meta: PuzzleMeta,
    pub game: PuzzleGame,
}

impl PuzzleFull {
    pub fn from_value(value: &Value) -> Result<PuzzleFull, String> {
        let o = value.as_object().ok_or("not an object")?;
        Ok(PuzzleFull {
            meta: PuzzleMeta::from_value(o.get("meta").ok_or("missing meta")?)?,
            game: PuzzleGame::from_value(o.get("game").ok_or("missing game")?)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::building_data;

    fn shape(key: &str) -> Item {
        Item::Shape(Shape::parse(key).unwrap())
    }

    fn producer(
        world: &mut World,
        x: i32,
        y: i32,
        rotation: Rotation,
        item: Option<Item>,
    ) -> EntityId {
        let uid = world
            .try_place_building(
                MetaBuilding::ConstantProducer,
                TileVec::new(x, y),
                rotation,
                0,
                rotation,
                Variant::Default,
            )
            .expect("fits");
        world
            .entities
            .get_mut(uid)
            .unwrap()
            .set_constant_signal(Some(item));
        uid
    }

    fn goal(world: &mut World, x: i32, y: i32, rotation: Rotation) -> EntityId {
        world
            .try_place_building(
                MetaBuilding::GoalAcceptor,
                TileVec::new(x, y),
                rotation,
                0,
                rotation,
                Variant::Default,
            )
            .expect("fits")
    }

    fn belt(world: &mut World, x: i32, y: i32) {
        world
            .try_place_building(
                MetaBuilding::Belt,
                TileVec::new(x, y),
                Rotation::R0,
                0,
                Rotation::R0,
                Variant::Default,
            )
            .expect("fits");
    }

    #[test]
    fn full_puzzles_parse_from_the_servers_json() {
        let text = r#"{"meta":{"id":7,"shortKey":"ABC","likes":3,"downloads":10,"completions":2,"difficulty":null,"averageTime":91.5,"title":"t","author":"a","completed":false},"game":{"version":1,"bounds":{"w":5,"h":4},"buildings":[{"type":"block","pos":{"x":0,"y":0,"r":0}}],"excludedBuildings":["cutter"]}}"#;
        let full = PuzzleFull::from_value(&crate::save::json::parse(text).unwrap()).unwrap();
        assert_eq!(full.meta.id, 7);
        assert_eq!(full.meta.difficulty, None);
        assert_eq!(full.meta.average_time, Some(91.5));
        assert_eq!(full.game.bounds, (5, 4));
        assert_eq!(full.game.excluded(), vec![MetaBuilding::Cutter]);
        let back = crate::save::json::stringify(&full.game.to_value());
        assert!(back.starts_with(r#"{"version":1,"#), "{back}");
    }

    #[test]
    fn locking_a_building_destroys_every_copy() {
        // toggleBuildingLock: lock -> all of that building go; unlock keeps
        // the map as it is.
        let mut world = World::new_puzzle(1, GameMode::puzzle_edit());
        belt(&mut world, 0, 0);
        belt(&mut world, 1, 0);
        goal(&mut world, 2, 0, Rotation::R90);
        world.set_building_locked(MetaBuilding::Belt, true);
        assert!(world.mode.is_locked(MetaBuilding::Belt));
        assert_eq!(world.entities.iter().count(), 1);
        world.set_building_locked(MetaBuilding::Belt, true);
        assert_eq!(world.mode.locked_buildings, vec![MetaBuilding::Belt]);
        world.set_building_locked(MetaBuilding::Belt, false);
        assert!(!world.mode.is_locked(MetaBuilding::Belt));
        assert_eq!(world.entities.iter().count(), 1);
        // Only the editor has locks.
        let mut play = GameMode::puzzle_play(&[]);
        play.locked_buildings.push(MetaBuilding::Belt);
        assert!(!play.is_locked(MetaBuilding::Belt));
    }

    #[test]
    fn the_editor_resizes_trims_and_resets_its_zone() {
        let mut world = World::new_puzzle(1, GameMode::puzzle_edit());
        // Zone 8x6 is x -4..4, y -3..3.
        let red = Item::Color(Color::Red);
        producer(&mut world, 2, 1, Rotation::R90, Some(red));
        belt(&mut world, 3, 1);
        goal(&mut world, 3, 2, Rotation::R90);
        assert_eq!(world.modify_zone(-7, 0), ZoneChange::Ignored);
        assert_eq!(world.modify_zone(13, 0), ZoneChange::Ignored);
        // Shrinking to 6 wide would leave x 3 outside.
        assert_eq!(world.modify_zone(-2, 0), ZoneChange::BuildingsOutside);
        assert_eq!(world.modify_zone(2, 0), ZoneChange::Changed);
        assert_eq!(world.mode.zone_width, 10);
        // Trim: bounds x 2..4, y 1..3, center (3, 2) -> everything moves by
        // (-3, -2), then the zone shrinks to 2x2.
        world.trim_zone();
        assert_eq!((world.mode.zone_width, world.mode.zone_height), (2, 2));
        let origins: Vec<(i32, i32)> = world
            .entities
            .iter()
            .map(|e| (e.static_map.origin.x, e.static_map.origin.y))
            .collect();
        assert_eq!(origins, vec![(-1, -1), (0, -1), (0, 0)]);
        // The producer kept its item.
        assert!(
            world
                .entities
                .iter()
                .any(|e| e.constant_signal() == Some(Some(red)))
        );
        // Trimming again changes nothing.
        world.trim_zone();
        assert_eq!((world.mode.zone_width, world.mode.zone_height), (2, 2));
        // Reset keeps the producer and the goal.
        world.reset_puzzle();
        assert_eq!(world.entities.iter().count(), 2);
        // The player's reset removes what's removable: the belt.
        let mut play = World::new_puzzle(1, GameMode::puzzle_play(&[]));
        producer(&mut play, 0, 0, Rotation::R90, Some(red));
        belt(&mut play, 1, 0);
        play.reset_puzzle();
        assert_eq!(play.entities.iter().count(), 1);
    }

    #[test]
    fn the_review_validates_like_upstream() {
        let mut world = World::new_puzzle(1, GameMode::puzzle_edit());
        assert_eq!(world.validate_puzzle(), Some("noProducers"));
        producer(&mut world, 0, 2, Rotation::R0, Some(shape("CuCuCuCu")));
        assert_eq!(world.validate_puzzle(), Some("noGoalAcceptors"));
        belt(&mut world, 0, 1);
        goal(&mut world, 0, 0, Rotation::R0);
        assert_eq!(world.validate_puzzle(), Some("goalAcceptorNoItem"));
        // The review's loop: cleared, then ticks until it validates.
        world.clear_all_belts_and_items();
        let mut ticks = 0;
        while world.validate_puzzle().is_some() && ticks < 9000 {
            world.tick();
            ticks += 1;
        }
        // Past the review's 500-tick "solves itself" limit.
        assert!(ticks > 500 && ticks < 9000, "{ticks}");
        assert_eq!(world.validate_puzzle(), None);
    }

    #[test]
    fn the_puzzle_modes_follow_upstream() {
        let edit = GameMode::puzzle_edit();
        assert!(edit.is_editor() && !edit.has_hub() && !edit.supports_wires());
        assert_eq!(edit.buildable_zone(), Some(TileRect::new(-4, -3, 8, 6)));
        assert_eq!(edit.camera_bounds(), Some(TileRect::new(-14, -13, 28, 26)));
        assert_eq!(centered(7, 5), TileRect::new(-4, -3, 7, 5));
        assert!(edit.is_building_excluded(MetaBuilding::Miner));
        assert!(!edit.is_building_excluded(MetaBuilding::GoalAcceptor));
        let play = GameMode::puzzle_play(&[MetaBuilding::Cutter]);
        assert!(!play.is_editor());
        assert!(play.is_building_excluded(MetaBuilding::GoalAcceptor));
        assert!(play.is_building_excluded(MetaBuilding::Cutter));
        assert!(!play.is_building_excluded(MetaBuilding::Rotator));
        let regular = GameMode::regular();
        assert!(regular.is_building_excluded(MetaBuilding::Block));
        assert_eq!(regular.buildable_zone(), None);
        assert_eq!(regular.fixed_tickrate(), None);
    }

    #[test]
    fn a_puzzle_world_has_no_hub_fast_belts_and_every_variant() {
        let world = World::new_puzzle(1, GameMode::puzzle_edit());
        assert_eq!(world.entities.iter().count(), 0);
        assert_eq!(world.tickrate.current_tick_rate, PUZZLE_TICK_RATE);
        assert_eq!(world.improvements.belt_base_speed(), 2.0 * 3.0);
        assert_eq!(world.improvements.miner_base_speed(), 0.4 * 3.0);
        assert_eq!(
            world
                .improvements
                .processor_base_speed(crate::item_processor::ProcessorType::Cutter),
            2.0 * 3.0 * 10.0
        );
        // Deterministic: balancers come only as splitters.
        assert_eq!(
            MetaBuilding::Balancer.available_variants_in(&world.hub_goals, &world.mode),
            vec![Variant::Splitter, Variant::SplitterInverse]
        );
        // No wires: the painter has no quad variant.
        assert_eq!(
            MetaBuilding::Painter.available_variants_in(&world.hub_goals, &world.mode),
            vec![Variant::Default, Variant::Mirrored, Variant::Double]
        );
        assert!(MetaBuilding::Rotator.is_unlocked(&world.hub_goals));
    }

    #[test]
    fn buildings_must_fit_the_zone() {
        let mut world = World::new_puzzle(1, GameMode::puzzle_edit());
        // The zone is x -4..4, y -3..3.
        assert!(goal(&mut world, -4, -3, Rotation::R0) > EntityId(0));
        assert!(
            world
                .try_place_building(
                    MetaBuilding::Belt,
                    TileVec::new(4, 0),
                    Rotation::R0,
                    0,
                    Rotation::R0,
                    Variant::Default
                )
                .is_none()
        );
        // A 2x1 cutter sticking out of the right edge.
        assert!(
            world
                .try_place_building(
                    MetaBuilding::Cutter,
                    TileVec::new(3, 0),
                    Rotation::R0,
                    0,
                    Rotation::R0,
                    Variant::Default
                )
                .is_none()
        );
        // Locked buildings can't be placed in the editor.
        world.mode.locked_buildings.push(MetaBuilding::Rotator);
        assert!(
            world
                .try_place_building(
                    MetaBuilding::Rotator,
                    TileVec::new(0, 0),
                    Rotation::R0,
                    0,
                    Rotation::R0,
                    Variant::Default
                )
                .is_none()
        );
    }

    #[test]
    fn puzzle_buildings_are_removable_only_in_the_editor() {
        let mut world = World::new_puzzle(1, GameMode::puzzle_play(&[]));
        let uid = goal(&mut world, 0, 0, Rotation::R0);
        assert!(!world.try_delete_building(uid));
        world.mode = GameMode::puzzle_edit();
        assert!(world.try_delete_building(uid));
    }

    /// A producer feeding a goal two tiles up: in play mode the goal fills
    /// to 12 and the puzzle completes once.
    fn run_line(mode: GameMode, emitted: Item, wanted: Option<Item>) -> World {
        let mut world = World::new_puzzle(1, mode);
        producer(&mut world, 0, 2, Rotation::R0, Some(emitted));
        belt(&mut world, 0, 1);
        let g = goal(&mut world, 0, 0, Rotation::R0);
        world
            .entities
            .get_mut(g)
            .unwrap()
            .goal_acceptor_mut()
            .unwrap()
            .item = wanted;
        world
    }

    #[test]
    fn a_fed_goal_completes_the_puzzle_once() {
        let item = shape("CuCuCuCu");
        let mut world = run_line(GameMode::puzzle_play(&[]), item, Some(item));
        let mut completions = 0;
        for _ in 0..(300 * 5) {
            world.tick();
            if world.take_puzzle_complete() {
                completions += 1;
            }
        }
        assert_eq!(completions, 1);
        let g = world
            .entities
            .iter()
            .find_map(|e| e.goal_acceptor().clone())
            .unwrap();
        assert_eq!(g.current_delivered_items, GOAL_ACCEPTOR_ITEMS_REQUIRED);
        assert!(g.is_satisfied());
    }

    #[test]
    fn a_wrong_item_resets_the_goal_and_the_editor_takes_what_comes() {
        let wanted = shape("RuRuRuRu");
        let mut world = run_line(GameMode::puzzle_play(&[]), shape("CuCuCuCu"), Some(wanted));
        for _ in 0..(300 * 5) {
            world.tick();
        }
        let g = world
            .entities
            .iter()
            .find_map(|e| e.goal_acceptor().clone())
            .unwrap();
        assert_eq!(g.current_delivered_items, 0);
        assert!(!world.puzzle_completed);

        let mut world = run_line(GameMode::puzzle_edit(), shape("CuCuCuCu"), None);
        for _ in 0..(300 * 5) {
            world.tick();
        }
        let g = world
            .entities
            .iter()
            .find_map(|e| e.goal_acceptor().clone())
            .unwrap();
        assert_eq!(g.item, Some(shape("CuCuCuCu")));
        assert_eq!(g.current_delivered_items, GOAL_ACCEPTOR_ITEMS_REQUIRED);
        // The editor never completes the puzzle.
        assert!(!world.puzzle_completed);
    }

    #[test]
    fn a_starved_goal_starts_over() {
        let mut g = GoalAcceptor::default();
        g.deliver(shape("CuCuCuCu"), 0.0, true);
        g.deliver(shape("CuCuCuCu"), 0.1, true);
        assert_eq!(g.current_delivered_items, 2);
        let mut world = World::new_puzzle(1, GameMode::puzzle_play(&[]));
        let uid = goal(&mut world, 0, 0, Rotation::R0);
        **world
            .entities
            .get_mut(uid)
            .unwrap()
            .goal_acceptor_mut()
            .unwrap() = g;
        // 5 / (3 * 2) seconds after the last delivery, the goal forgets it.
        for _ in 0..(300 * 2) {
            world.tick();
        }
        let g = world
            .entities
            .get(uid)
            .unwrap()
            .goal_acceptor()
            .clone()
            .unwrap();
        assert_eq!(g.current_delivered_items, 0);
        assert!(g.last_delivery.is_none());
    }

    #[test]
    fn puzzles_round_trip_through_the_serializer() {
        let mut world = World::new_puzzle(1, GameMode::puzzle_edit());
        producer(
            &mut world,
            -2,
            2,
            Rotation::R90,
            Some(Item::Color(Color::Red)),
        );
        let g = goal(&mut world, 1, -1, Rotation::R270);
        world
            .entities
            .get_mut(g)
            .unwrap()
            .goal_acceptor_mut()
            .unwrap()
            .item = Some(shape("CuCuCuCu"));
        world
            .try_place_building(
                MetaBuilding::Block,
                TileVec::new(0, 0),
                Rotation::R0,
                0,
                Rotation::R0,
                Variant::Default,
            )
            .unwrap();
        world.mode.locked_buildings = vec![MetaBuilding::Stacker, MetaBuilding::Cutter];
        let game = PuzzleGame::from_world(&world);
        // Registry order: cutter before stacker.
        assert_eq!(game.excluded_buildings, vec!["cutter", "stacker"]);
        let value = game.to_value();
        let back = PuzzleGame::from_value(&value).unwrap();
        assert_eq!(back, game);

        let mut play = World::new_puzzle(2, GameMode::puzzle_play(&back.excluded()));
        back.load_into(&mut play).unwrap();
        assert!(play.mode.is_building_excluded(MetaBuilding::Cutter));
        let codes: Vec<MetaBuilding> = play
            .entities
            .iter()
            .map(|e| building_data(e.static_map.code).meta)
            .collect();
        assert_eq!(
            codes,
            vec![
                MetaBuilding::ConstantProducer,
                MetaBuilding::GoalAcceptor,
                MetaBuilding::Block
            ]
        );
        assert_eq!(PuzzleGame::from_world(&play).buildings, game.buildings);
    }

    #[test]
    fn bad_puzzles_report_upstream_errors() {
        let mut game = PuzzleGame {
            version: 2,
            buildings: vec![],
            bounds: (8, 6),
            excluded_buildings: vec![],
        };
        let mut world = World::new_puzzle(1, GameMode::puzzle_play(&[]));
        assert_eq!(game.load_into(&mut world), Err("invalid-version".into()));
        game.version = 1;
        game.buildings.push(PuzzleBuilding::Block {
            pos: TileVec::new(10, 10),
            rotation: Rotation::R0,
        });
        assert_eq!(
            game.load_into(&mut world),
            Err("failed-to-place-block".into())
        );
        assert_eq!(parse_item_code(" red "), Some(Item::Color(Color::Red)));
        assert_eq!(parse_item_code("CuCu----"), Some(shape("CuCu----")));
        assert_eq!(parse_item_code("nope"), None);
    }
}
