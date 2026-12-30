//! Buildings: meta buildings, building codes and entity construction.
//!
//! Ports `meta_building.js` (the logic parts), `building_codes.js`,
//! `meta_building_registry.js` (variant registration) and the buildings
//! ported so far: belt, balancer (with merger and splitter variants),
//! storage, miner, cutter, rotator, stacker, trash, mixer, painter,
//! underground belt and hub (`buildings/*.js`).
//!
//! Building codes are upstream's `internalId`s, which are what savegames
//! store in `StaticMapEntity.code`; they must never change.

use crate::entity::{
    AcceptorSlot, BeltComponent, Building, Entity, EntityId, EntityManager, ItemAcceptor,
    ItemEjector, Miner, PartsMut, SlotPos, StaticMapEntity, Storage, UndergroundBelt,
    UndergroundMode, WiringBox,
};
use crate::geometry::{Direction, Rotation, TileVec};
use crate::hub_goals::HubGoals;
use crate::item::ItemType;
use crate::item_processor::{ItemProcessor, ProcessingRequirement, ProcessorType};
use crate::levels::Reward;
use crate::map::{BaseMap, Layer};
use crate::wires::{
    BeltReader, Filter, LogicGateType, PinType, Wire, WireTunnel, WireType, WireVariant, WiredPins,
};

/// `StaticMapEntity.code`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BuildingCode(pub u32);

/// A building variant (`defaultBuildingVariant` = "default").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Variant {
    #[default]
    Default,
    /// Miner.
    Chainable,
    /// Cutter, painter.
    Quad,
    /// Rotator.
    Ccw,
    /// Rotator.
    Rotate180,
    /// Painter.
    Mirrored,
    /// Painter.
    Double,
    /// Underground belt.
    Tier2,
    /// Balancer.
    Merger,
    /// Balancer.
    MergerInverse,
    /// Balancer.
    Splitter,
    /// Balancer.
    SplitterInverse,
    /// Wire.
    Second,
    /// Logic gate.
    Not,
    /// Logic gate.
    Xor,
    /// Logic gate.
    Or,
    /// Virtual processor.
    Rotator,
    /// Virtual processor.
    Unstacker,
    /// Virtual processor.
    Stacker,
    /// Virtual processor.
    Painter,
}

impl Variant {
    pub fn name(self) -> &'static str {
        match self {
            Variant::Default => "default",
            Variant::Chainable => "chainable",
            Variant::Quad => "quad",
            Variant::Ccw => "ccw",
            Variant::Rotate180 => "rotate180",
            Variant::Mirrored => "mirrored",
            Variant::Double => "double",
            Variant::Tier2 => "tier2",
            Variant::Merger => "merger",
            Variant::MergerInverse => "merger-inverse",
            Variant::Splitter => "splitter",
            Variant::SplitterInverse => "splitter-inverse",
            Variant::Second => "second",
            Variant::Not => "not",
            Variant::Xor => "xor",
            Variant::Or => "or",
            Variant::Rotator => "rotator",
            Variant::Unstacker => "unstacker",
            Variant::Stacker => "stacker",
            Variant::Painter => "painter",
        }
    }

    pub fn from_name(name: &str) -> Option<Variant> {
        Some(match name {
            "default" => Variant::Default,
            "chainable" => Variant::Chainable,
            "quad" => Variant::Quad,
            "ccw" => Variant::Ccw,
            "rotate180" => Variant::Rotate180,
            "mirrored" => Variant::Mirrored,
            "double" => Variant::Double,
            "tier2" => Variant::Tier2,
            "merger" => Variant::Merger,
            "merger-inverse" => Variant::MergerInverse,
            "splitter" => Variant::Splitter,
            "splitter-inverse" => Variant::SplitterInverse,
            "second" => Variant::Second,
            "not" => Variant::Not,
            "xor" => Variant::Xor,
            "or" => Variant::Or,
            "rotator" => Variant::Rotator,
            "unstacker" => Variant::Unstacker,
            "stacker" => Variant::Stacker,
            "painter" => Variant::Painter,
            _ => return None,
        })
    }
}

/// The meta building classes ported so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MetaBuilding {
    Belt,
    Storage,
    Miner,
    Cutter,
    Rotator,
    Stacker,
    Mixer,
    Painter,
    UndergroundBelt,
    Balancer,
    Trash,
    Hub,
    Wire,
    ConstantSignal,
    LogicGate,
    Lever,
    Filter,
    WireTunnel,
    Display,
    VirtualProcessor,
    Reader,
    Transistor,
    Analyzer,
    Comparator,
    /// `MetaItemProducerBuilding` (the sandbox's wire-driven item source).
    ItemProducer,
    /// `MetaConstantProducerBuilding` (puzzles: emits one item forever).
    ConstantProducer,
    /// `MetaGoalAcceptorBuilding` (puzzles: wants 12 of one shape).
    GoalAcceptor,
    /// `MetaBlockBuilding` (puzzles: an obstacle).
    Block,
}

/// `gBuildingVariants[code]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildingData {
    pub meta: MetaBuilding,
    pub variant: Variant,
    pub rotation_variant: u8,
    pub tile_size: TileVec,
}

/// Every registered (code, building, variant, rotationVariant), in
/// registration order (`getAllVariantCombinations`).
const REGISTRY: &[(u32, MetaBuilding, Variant, u8)] = &[
    (1, MetaBuilding::Belt, Variant::Default, 0),
    (2, MetaBuilding::Belt, Variant::Default, 1),
    (3, MetaBuilding::Belt, Variant::Default, 2),
    (4, MetaBuilding::Balancer, Variant::Default, 0),
    (5, MetaBuilding::Balancer, Variant::Merger, 0),
    (6, MetaBuilding::Balancer, Variant::MergerInverse, 0),
    (47, MetaBuilding::Balancer, Variant::Splitter, 0),
    (48, MetaBuilding::Balancer, Variant::SplitterInverse, 0),
    (7, MetaBuilding::Miner, Variant::Default, 0),
    (8, MetaBuilding::Miner, Variant::Chainable, 0),
    (9, MetaBuilding::Cutter, Variant::Default, 0),
    (10, MetaBuilding::Cutter, Variant::Quad, 0),
    (11, MetaBuilding::Rotator, Variant::Default, 0),
    (12, MetaBuilding::Rotator, Variant::Ccw, 0),
    (13, MetaBuilding::Rotator, Variant::Rotate180, 0),
    (14, MetaBuilding::Stacker, Variant::Default, 0),
    (15, MetaBuilding::Mixer, Variant::Default, 0),
    (16, MetaBuilding::Painter, Variant::Default, 0),
    (17, MetaBuilding::Painter, Variant::Mirrored, 0),
    (18, MetaBuilding::Painter, Variant::Double, 0),
    (19, MetaBuilding::Painter, Variant::Quad, 0),
    (20, MetaBuilding::Trash, Variant::Default, 0),
    (21, MetaBuilding::Storage, Variant::Default, 0),
    (22, MetaBuilding::UndergroundBelt, Variant::Default, 0),
    (23, MetaBuilding::UndergroundBelt, Variant::Default, 1),
    (24, MetaBuilding::UndergroundBelt, Variant::Tier2, 0),
    (25, MetaBuilding::UndergroundBelt, Variant::Tier2, 1),
    (26, MetaBuilding::Hub, Variant::Default, 0),
    (27, MetaBuilding::Wire, Variant::Default, 0),
    (28, MetaBuilding::Wire, Variant::Default, 1),
    (29, MetaBuilding::Wire, Variant::Default, 2),
    (30, MetaBuilding::Wire, Variant::Default, 3),
    (52, MetaBuilding::Wire, Variant::Second, 0),
    (53, MetaBuilding::Wire, Variant::Second, 1),
    (54, MetaBuilding::Wire, Variant::Second, 2),
    (55, MetaBuilding::Wire, Variant::Second, 3),
    (31, MetaBuilding::ConstantSignal, Variant::Default, 0),
    (32, MetaBuilding::LogicGate, Variant::Default, 0),
    (34, MetaBuilding::LogicGate, Variant::Not, 0),
    (35, MetaBuilding::LogicGate, Variant::Xor, 0),
    (36, MetaBuilding::LogicGate, Variant::Or, 0),
    (33, MetaBuilding::Lever, Variant::Default, 0),
    (37, MetaBuilding::Filter, Variant::Default, 0),
    (39, MetaBuilding::WireTunnel, Variant::Default, 0),
    (40, MetaBuilding::Display, Variant::Default, 0),
    (42, MetaBuilding::VirtualProcessor, Variant::Default, 0),
    (44, MetaBuilding::VirtualProcessor, Variant::Rotator, 0),
    (45, MetaBuilding::VirtualProcessor, Variant::Unstacker, 0),
    (50, MetaBuilding::VirtualProcessor, Variant::Stacker, 0),
    (51, MetaBuilding::VirtualProcessor, Variant::Painter, 0),
    (49, MetaBuilding::Reader, Variant::Default, 0),
    (38, MetaBuilding::Transistor, Variant::Default, 0),
    (60, MetaBuilding::Transistor, Variant::Mirrored, 0),
    (43, MetaBuilding::Analyzer, Variant::Default, 0),
    (46, MetaBuilding::Comparator, Variant::Default, 0),
    (61, MetaBuilding::ItemProducer, Variant::Default, 0),
    (62, MetaBuilding::ConstantProducer, Variant::Default, 0),
    (63, MetaBuilding::GoalAcceptor, Variant::Default, 0),
    (64, MetaBuilding::Block, Variant::Default, 0),
];

/// Where each code is in [`REGISTRY`] (255: nowhere).
const REGISTRY_INDEX: [u8; 65] = {
    let mut index = [u8::MAX; 65];
    let mut i = 0;
    while i < REGISTRY.len() {
        index[REGISTRY[i].0 as usize] = i as u8;
        i += 1;
    }
    index
};

/// `getBuildingDataFromCode(code)`, or `None` for a code no building has.
#[inline]
pub fn try_building_data(code: BuildingCode) -> Option<BuildingData> {
    let index = *REGISTRY_INDEX.get(code.0 as usize)?;
    let &(_, meta, variant, rotation_variant) = REGISTRY.get(index as usize)?;
    Some(BuildingData {
        meta,
        variant,
        rotation_variant,
        tile_size: meta.dimensions(variant),
    })
}

/// `getBuildingDataFromCode(code)`. Panics on unknown codes (upstream asserts).
#[inline]
pub fn building_data(code: BuildingCode) -> BuildingData {
    try_building_data(code).unwrap_or_else(|| panic!("Invalid building code: {}", code.0))
}

/// `getCodeFromBuildingData(metaBuilding, variant, rotationVariant)`.
pub fn code_from_building_data(
    meta: MetaBuilding,
    variant: Variant,
    rotation_variant: u8,
) -> BuildingCode {
    REGISTRY
        .iter()
        .find(|(_, m, v, r)| *m == meta && *v == variant && *r == rotation_variant)
        .map(|(c, ..)| BuildingCode(*c))
        .unwrap_or_else(|| {
            panic!(
                "Building not found by data: {}/{}/{rotation_variant}",
                meta.id(),
                variant.name()
            )
        })
}

/// `arrayBeltVariantToRotation`: belt rotation variant -> belt direction.
pub const BELT_VARIANT_TO_DIRECTION: [Direction; 3] =
    [Direction::Top, Direction::Left, Direction::Right];

/// `arrayUndergroundRotationVariantToMode`.
pub const UNDERGROUND_ROTATION_VARIANT_TO_MODE: [UndergroundMode; 2] =
    [UndergroundMode::Sender, UndergroundMode::Receiver];

/// Storage capacity (`storageSize` in buildings/storage.js).
pub const STORAGE_SIZE: f64 = 5000.0;

impl MetaBuilding {
    /// Every building in `initMetaBuildingRegistry` order (`getAllIds()`).
    pub const REGISTRY_ORDER: [MetaBuilding; 28] = [
        MetaBuilding::Balancer,
        MetaBuilding::Miner,
        MetaBuilding::Cutter,
        MetaBuilding::Rotator,
        MetaBuilding::Stacker,
        MetaBuilding::Mixer,
        MetaBuilding::Painter,
        MetaBuilding::Trash,
        MetaBuilding::Storage,
        MetaBuilding::Belt,
        MetaBuilding::UndergroundBelt,
        MetaBuilding::GoalAcceptor,
        MetaBuilding::Hub,
        MetaBuilding::Wire,
        MetaBuilding::ConstantSignal,
        MetaBuilding::LogicGate,
        MetaBuilding::Lever,
        MetaBuilding::Filter,
        MetaBuilding::WireTunnel,
        MetaBuilding::Display,
        MetaBuilding::VirtualProcessor,
        MetaBuilding::Reader,
        MetaBuilding::Transistor,
        MetaBuilding::Analyzer,
        MetaBuilding::Comparator,
        MetaBuilding::ItemProducer,
        MetaBuilding::ConstantProducer,
        MetaBuilding::Block,
    ];

    /// `getId()`.
    pub fn id(self) -> &'static str {
        match self {
            MetaBuilding::Belt => "belt",
            MetaBuilding::Storage => "storage",
            MetaBuilding::Miner => "miner",
            MetaBuilding::Cutter => "cutter",
            MetaBuilding::Rotator => "rotator",
            MetaBuilding::Stacker => "stacker",
            MetaBuilding::Mixer => "mixer",
            MetaBuilding::Painter => "painter",
            MetaBuilding::UndergroundBelt => "underground_belt",
            MetaBuilding::Balancer => "balancer",
            MetaBuilding::Trash => "trash",
            MetaBuilding::Hub => "hub",
            MetaBuilding::Wire => "wire",
            MetaBuilding::ConstantSignal => "constant_signal",
            MetaBuilding::LogicGate => "logic_gate",
            MetaBuilding::Lever => "lever",
            MetaBuilding::Filter => "filter",
            MetaBuilding::WireTunnel => "wire_tunnel",
            MetaBuilding::Display => "display",
            MetaBuilding::VirtualProcessor => "virtual_processor",
            MetaBuilding::Reader => "reader",
            MetaBuilding::Transistor => "transistor",
            MetaBuilding::Analyzer => "analyzer",
            MetaBuilding::Comparator => "comparator",
            MetaBuilding::ItemProducer => "item_producer",
            MetaBuilding::ConstantProducer => "constant_producer",
            MetaBuilding::GoalAcceptor => "goal_acceptor",
            MetaBuilding::Block => "block",
        }
    }

    /// The building by its `getId()`.
    pub fn from_id(id: &str) -> Option<MetaBuilding> {
        Some(match id {
            "belt" => MetaBuilding::Belt,
            "storage" => MetaBuilding::Storage,
            "miner" => MetaBuilding::Miner,
            "cutter" => MetaBuilding::Cutter,
            "rotator" => MetaBuilding::Rotator,
            "stacker" => MetaBuilding::Stacker,
            "mixer" => MetaBuilding::Mixer,
            "painter" => MetaBuilding::Painter,
            "underground_belt" => MetaBuilding::UndergroundBelt,
            "balancer" => MetaBuilding::Balancer,
            "trash" => MetaBuilding::Trash,
            "hub" => MetaBuilding::Hub,
            "wire" => MetaBuilding::Wire,
            "constant_signal" => MetaBuilding::ConstantSignal,
            "logic_gate" => MetaBuilding::LogicGate,
            "lever" => MetaBuilding::Lever,
            "filter" => MetaBuilding::Filter,
            "wire_tunnel" => MetaBuilding::WireTunnel,
            "display" => MetaBuilding::Display,
            "virtual_processor" => MetaBuilding::VirtualProcessor,
            "reader" => MetaBuilding::Reader,
            "transistor" => MetaBuilding::Transistor,
            "analyzer" => MetaBuilding::Analyzer,
            "comparator" => MetaBuilding::Comparator,
            "item_producer" => MetaBuilding::ItemProducer,
            "constant_producer" => MetaBuilding::ConstantProducer,
            "goal_acceptor" => MetaBuilding::GoalAcceptor,
            "block" => MetaBuilding::Block,
            _ => return None,
        })
    }

    /// `getDimensions(variant)`.
    pub fn dimensions(self, variant: Variant) -> TileVec {
        match (self, variant) {
            (MetaBuilding::Hub, _) => TileVec::new(4, 4),
            (MetaBuilding::Filter, _) => TileVec::new(2, 1),
            (MetaBuilding::Balancer, Variant::Default) => TileVec::new(2, 1),
            (MetaBuilding::Storage, _) | (MetaBuilding::Painter, Variant::Double) => {
                TileVec::new(2, 2)
            }
            (MetaBuilding::Cutter, Variant::Quad) | (MetaBuilding::Painter, Variant::Quad) => {
                TileVec::new(4, 1)
            }
            (MetaBuilding::Cutter, _)
            | (MetaBuilding::Stacker, _)
            | (MetaBuilding::Mixer, _)
            | (MetaBuilding::Painter, _) => TileVec::new(2, 1),
            (MetaBuilding::Belt, _)
            | (MetaBuilding::Miner, _)
            | (MetaBuilding::Rotator, _)
            | (MetaBuilding::Balancer, _)
            | (MetaBuilding::Trash, _)
            | (MetaBuilding::UndergroundBelt, _)
            | (MetaBuilding::Wire, _)
            | (MetaBuilding::ConstantSignal, _)
            | (MetaBuilding::LogicGate, _)
            | (MetaBuilding::Lever, _)
            | (MetaBuilding::WireTunnel, _)
            | (MetaBuilding::Display, _)
            | (MetaBuilding::VirtualProcessor, _)
            | (MetaBuilding::Reader, _)
            | (MetaBuilding::Transistor, _)
            | (MetaBuilding::Analyzer, _)
            | (MetaBuilding::Comparator, _)
            | (MetaBuilding::ItemProducer, _)
            | (MetaBuilding::ConstantProducer, _)
            | (MetaBuilding::GoalAcceptor, _)
            | (MetaBuilding::Block, _) => TileVec::new(1, 1),
        }
    }

    /// `getLayer()`.
    pub fn layer(self) -> Layer {
        match self {
            MetaBuilding::Wire
            | MetaBuilding::WireTunnel
            | MetaBuilding::ConstantSignal
            | MetaBuilding::LogicGate
            | MetaBuilding::VirtualProcessor
            | MetaBuilding::Transistor
            | MetaBuilding::Analyzer
            | MetaBuilding::Comparator => Layer::Wires,
            _ => Layer::Regular,
        }
    }

    /// `getIsReplaceable(variant, rotationVariant)`.
    pub fn is_replaceable(self, _variant: Variant, _rotation_variant: u8) -> bool {
        matches!(self, MetaBuilding::Belt | MetaBuilding::Wire)
    }

    /// `getIsRemovable(root)`: the hub never; the puzzle buildings only in
    /// the puzzle editor.
    pub fn is_removable(self, editor: bool) -> bool {
        match self {
            MetaBuilding::Hub => false,
            MetaBuilding::ConstantProducer | MetaBuilding::GoalAcceptor | MetaBuilding::Block => {
                editor
            }
            _ => true,
        }
    }

    /// `getIsRotateable()`.
    pub fn is_rotateable(self) -> bool {
        !matches!(
            self,
            MetaBuilding::Trash | MetaBuilding::Hub | MetaBuilding::WireTunnel
        )
    }

    /// `getIsUnlocked(root)` in the regular game mode.
    pub fn is_unlocked(self, goals: &HubGoals) -> bool {
        let reward = match self {
            MetaBuilding::Cutter | MetaBuilding::Trash => Reward::CutterAndTrash,
            MetaBuilding::Rotator => Reward::Rotator,
            MetaBuilding::Stacker => Reward::Stacker,
            MetaBuilding::Mixer => Reward::Mixer,
            MetaBuilding::Painter => Reward::Painter,
            MetaBuilding::Balancer => Reward::Balancer,
            MetaBuilding::UndergroundBelt => Reward::Tunnel,
            MetaBuilding::Storage => Reward::Storage,
            MetaBuilding::Wire | MetaBuilding::WireTunnel | MetaBuilding::Lever => {
                Reward::WiresPainterAndLevers
            }
            MetaBuilding::ConstantSignal => Reward::ConstantSignal,
            MetaBuilding::LogicGate | MetaBuilding::Transistor => Reward::LogicGates,
            MetaBuilding::VirtualProcessor | MetaBuilding::Analyzer | MetaBuilding::Comparator => {
                Reward::VirtualProcessing
            }
            MetaBuilding::Filter => Reward::Filter,
            MetaBuilding::Reader => Reward::BeltReader,
            MetaBuilding::Display => Reward::Display,
            MetaBuilding::Belt
            | MetaBuilding::Miner
            | MetaBuilding::Hub
            | MetaBuilding::ItemProducer
            | MetaBuilding::ConstantProducer
            | MetaBuilding::GoalAcceptor
            | MetaBuilding::Block => return true,
        };
        goals.is_reward_unlocked(reward)
    }

    /// `getAvailableVariants(root)` in the regular game mode (which isn't
    /// deterministic and supports wires).
    pub fn available_variants(self, goals: &HubGoals) -> Vec<Variant> {
        self.available_variants_in(goals, &crate::puzzle::GameMode::regular())
    }

    /// `getAvailableVariants(root)` in `mode`: a deterministic mode (puzzles)
    /// has only the splitter balancers, and one without wires no quad
    /// painter.
    pub fn available_variants_in(
        self,
        goals: &HubGoals,
        mode: &crate::puzzle::GameMode,
    ) -> Vec<Variant> {
        let has = |r| goals.is_reward_unlocked(r);
        let mut v = vec![Variant::Default];
        match self {
            MetaBuilding::Balancer if mode.is_deterministic() => {
                v.clear();
                if has(Reward::Splitter) {
                    v.extend([Variant::Splitter, Variant::SplitterInverse]);
                }
            }
            MetaBuilding::Balancer => {
                if has(Reward::Merger) {
                    v.extend([Variant::Merger, Variant::MergerInverse]);
                }
                if has(Reward::Splitter) {
                    v.extend([Variant::Splitter, Variant::SplitterInverse]);
                }
            }
            MetaBuilding::UndergroundBelt => {
                if has(Reward::UndergroundBeltTier2) {
                    v.push(Variant::Tier2);
                }
            }
            MetaBuilding::Miner => {
                if has(Reward::MinerChainable) {
                    v = vec![Variant::Chainable];
                }
            }
            MetaBuilding::Cutter => {
                if has(Reward::CutterQuad) {
                    v.push(Variant::Quad);
                }
            }
            MetaBuilding::Rotator => {
                if has(Reward::RotatorCcw) {
                    v.push(Variant::Ccw);
                }
                if has(Reward::Rotator180) {
                    v.push(Variant::Rotate180);
                }
            }
            MetaBuilding::Painter => {
                v.push(Variant::Mirrored);
                if has(Reward::PainterDouble) {
                    v.push(Variant::Double);
                }
                if has(Reward::WiresPainterAndLevers) && mode.supports_wires() {
                    v.push(Variant::Quad);
                }
            }
            MetaBuilding::Wire => v.push(Variant::Second),
            MetaBuilding::LogicGate => v.extend([Variant::Or, Variant::Not, Variant::Xor]),
            MetaBuilding::VirtualProcessor => v.extend([
                Variant::Rotator,
                Variant::Stacker,
                Variant::Painter,
                Variant::Unstacker,
            ]),
            MetaBuilding::Transistor => v.push(Variant::Mirrored),
            _ => {}
        }
        v
    }

    /// `getHasDirectionLockAvailable(variant)`: drag-placing draws a line.
    pub fn has_direction_lock(self) -> bool {
        matches!(self, MetaBuilding::Belt | MetaBuilding::Wire)
    }

    /// `getRotateAutomaticallyWhilePlacing(variant)`.
    pub fn rotates_automatically_while_placing(self) -> bool {
        matches!(self, MetaBuilding::Belt | MetaBuilding::Wire)
    }

    /// `getStayInPlacementMode()`.
    pub fn stays_in_placement_mode(self) -> bool {
        matches!(
            self,
            MetaBuilding::Belt | MetaBuilding::UndergroundBelt | MetaBuilding::Wire
        )
    }

    /// `createEntity({ origin, rotation, originalRotation, rotationVariant, variant })`:
    /// builds an unregistered entity (uid 0 until registered).
    pub fn create_entity(
        self,
        origin: TileVec,
        rotation: Rotation,
        original_rotation: Rotation,
        rotation_variant: u8,
        variant: Variant,
    ) -> Building {
        let entity = Entity {
            uid: EntityId(0),
            layer: self.layer(),
            static_map: StaticMapEntity {
                origin,
                rotation,
                original_rotation,
                code: code_from_building_data(self, variant, rotation_variant),
            },
            belt: None,
            item_acceptor: None,
            hub: false,
            wiring: WiringBox::default(),
            display: false,
            item_producer: false,
        };
        let mut building = Building::new(entity);
        self.setup_entity_components(&mut building);
        let Building {
            entity,
            item_ejector,
            item_processor,
            underground_belt,
            miner,
            ..
        } = &mut building;
        self.update_variants(
            PartsMut {
                entity,
                item_ejector: item_ejector.as_mut(),
                item_processor: item_processor.as_mut(),
                storage: None,
                underground_belt: underground_belt.as_mut(),
                miner: miner.as_mut(),
            },
            rotation_variant,
            variant,
        );
        building
    }

    /// `setupEntityComponents(entity)`.
    fn setup_entity_components(self, entity: &mut Building) {
        let top = |x: i32| SlotPos {
            pos: TileVec::new(x, 0),
            direction: Direction::Top,
        };
        let input = |x: i32, y: i32, direction: Direction, filter: Option<ItemType>| AcceptorSlot {
            pos: TileVec::new(x, y),
            direction,
            filter,
        };
        let shape = Some(ItemType::Shape);
        let color = Some(ItemType::Color);
        let pin = |direction: Direction, kind: PinType| (TileVec::new(0, 0), direction, kind);
        match self {
            MetaBuilding::Belt => {
                entity.belt = Some(BeltComponent {
                    direction: Direction::Top,
                    assigned_path: None,
                });
            }
            MetaBuilding::Storage => {
                entity.item_ejector = Some(ItemEjector::new(&[top(0), top(1)]));
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![
                        input(0, 1, Direction::Bottom, None),
                        input(1, 1, Direction::Bottom, None),
                    ],
                });
                entity.storage = Some(Storage::new(STORAGE_SIZE));
                // WiredPins: two logical ejectors (stored item, full flag).
                entity.set_wired_pins(Some(WiredPins::new(&[
                    (TileVec::new(1, 1), Direction::Right, PinType::Ejector),
                    (TileVec::new(0, 1), Direction::Left, PinType::Ejector),
                ])));
            }
            MetaBuilding::Miner => {
                entity.miner = Some(Miner::new(false));
                entity.item_ejector = Some(ItemEjector::new(&[top(0)]));
            }
            MetaBuilding::Cutter => {
                entity.item_processor = Some(ItemProcessor::new(ProcessorType::Cutter, None, 1));
                entity.item_ejector = Some(ItemEjector::new(&[]));
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![input(0, 0, Direction::Bottom, shape)],
                });
            }
            MetaBuilding::Rotator => {
                entity.item_processor = Some(ItemProcessor::new(ProcessorType::Rotator, None, 1));
                entity.item_ejector = Some(ItemEjector::new(&[top(0)]));
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![input(0, 0, Direction::Bottom, shape)],
                });
            }
            MetaBuilding::Stacker | MetaBuilding::Mixer => {
                let (processor_type, filter) = if self == MetaBuilding::Stacker {
                    (ProcessorType::Stacker, shape)
                } else {
                    (ProcessorType::Mixer, color)
                };
                entity.item_processor = Some(ItemProcessor::new(processor_type, None, 2));
                entity.item_ejector = Some(ItemEjector::new(&[top(0)]));
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![
                        input(0, 0, Direction::Bottom, filter),
                        input(1, 0, Direction::Bottom, filter),
                    ],
                });
            }
            MetaBuilding::Painter => {
                // `new ItemProcessorComponent({})`: updateVariants sets it up.
                entity.item_processor = Some(ItemProcessor::new(ProcessorType::Balancer, None, 1));
                entity.item_ejector = Some(ItemEjector::new(&[SlotPos {
                    pos: TileVec::new(1, 0),
                    direction: Direction::Right,
                }]));
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![
                        input(0, 0, Direction::Left, shape),
                        input(1, 0, Direction::Top, color),
                    ],
                });
            }
            MetaBuilding::UndergroundBelt => {
                entity.item_ejector = Some(ItemEjector::new(&[]));
                entity.underground_belt = Some(UndergroundBelt::new());
                entity.item_acceptor = Some(ItemAcceptor { slots: vec![] });
            }
            MetaBuilding::Balancer => {
                entity.item_acceptor = Some(ItemAcceptor { slots: vec![] });
                entity.item_processor = Some(ItemProcessor::new(ProcessorType::Balancer, None, 1));
                entity.item_ejector = Some(ItemEjector::new(&[]));
                // (BeltUnderlays: render only.)
            }
            MetaBuilding::Trash => {
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![
                        input(0, 0, Direction::Top, None),
                        input(0, 0, Direction::Right, None),
                        input(0, 0, Direction::Bottom, None),
                        input(0, 0, Direction::Left, None),
                    ],
                });
                entity.item_processor = Some(ItemProcessor::new(ProcessorType::Trash, None, 1));
            }
            MetaBuilding::Hub => {
                entity.hub = true;
                entity.item_processor = Some(ItemProcessor::new(ProcessorType::Hub, None, 1));
                // WiredPins: one logical ejector with the current goal.
                entity.set_wired_pins(Some(WiredPins::new(&[(
                    TileVec::new(0, 2),
                    Direction::Left,
                    PinType::Ejector,
                )])));
                let mut slots = Vec::new();
                for i in 0..4 {
                    slots.push(input(i, 0, Direction::Top, shape));
                    slots.push(input(i, 3, Direction::Bottom, shape));
                    slots.push(input(0, i, Direction::Left, shape));
                    slots.push(input(3, i, Direction::Right, shape));
                }
                entity.item_acceptor = Some(ItemAcceptor { slots });
            }
            MetaBuilding::Wire => {
                entity.set_wire(Some(Wire {
                    wire_type: WireType::Forward,
                    variant: WireVariant::First,
                    linked_network: None,
                }));
            }
            MetaBuilding::WireTunnel => {
                entity.set_wire_tunnel(Some(WireTunnel::default()));
            }
            MetaBuilding::ConstantSignal => {
                entity.set_wired_pins(Some(WiredPins::new(&[pin(
                    Direction::Top,
                    PinType::Ejector,
                )])));
                entity.set_constant_signal(Some(None));
            }
            MetaBuilding::Lever => {
                entity.set_wired_pins(Some(WiredPins::new(&[pin(
                    Direction::Top,
                    PinType::Ejector,
                )])));
                entity.set_lever(Some(false));
            }
            MetaBuilding::Display => {
                entity.set_wired_pins(Some(WiredPins::new(&[pin(
                    Direction::Bottom,
                    PinType::Acceptor,
                )])));
                entity.display = true;
            }
            MetaBuilding::LogicGate | MetaBuilding::VirtualProcessor => {
                // updateVariants sets the slots and the gate type.
                entity.set_wired_pins(Some(WiredPins::default()));
                entity.set_logic_gate(Some(LogicGateType::And));
            }
            MetaBuilding::Transistor => {
                entity.set_wired_pins(Some(WiredPins::new(&[
                    pin(Direction::Top, PinType::Ejector),
                    pin(Direction::Left, PinType::Acceptor),
                    pin(Direction::Bottom, PinType::Acceptor),
                ])));
                entity.set_logic_gate(Some(LogicGateType::Transistor));
            }
            MetaBuilding::Analyzer => {
                entity.set_wired_pins(Some(WiredPins::new(&[
                    pin(Direction::Left, PinType::Ejector),
                    pin(Direction::Right, PinType::Ejector),
                    pin(Direction::Bottom, PinType::Acceptor),
                ])));
                entity.set_logic_gate(Some(LogicGateType::Analyzer));
            }
            MetaBuilding::Comparator => {
                entity.set_wired_pins(Some(WiredPins::new(&[
                    pin(Direction::Top, PinType::Ejector),
                    pin(Direction::Left, PinType::Acceptor),
                    pin(Direction::Right, PinType::Acceptor),
                ])));
                entity.set_logic_gate(Some(LogicGateType::Compare));
            }
            MetaBuilding::Filter => {
                entity.set_wired_pins(Some(WiredPins::new(&[pin(
                    Direction::Left,
                    PinType::Acceptor,
                )])));
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![input(0, 0, Direction::Bottom, None)],
                });
                entity.item_ejector = Some(ItemEjector::new(&[
                    top(0),
                    SlotPos {
                        pos: TileVec::new(1, 0),
                        direction: Direction::Right,
                    },
                ]));
                entity.set_filter(Some(Box::new(Filter::default())));
            }
            MetaBuilding::Reader => {
                entity.set_wired_pins(Some(WiredPins::new(&[
                    pin(Direction::Right, PinType::Ejector),
                    pin(Direction::Left, PinType::Ejector),
                ])));
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![input(0, 0, Direction::Bottom, None)],
                });
                entity.item_ejector = Some(ItemEjector::new(&[top(0)]));
                entity.item_processor = Some(ItemProcessor::new(ProcessorType::Reader, None, 1));
                // (BeltUnderlays: render only.)
                entity.set_belt_reader(Some(Box::new(BeltReader::default())));
            }
            MetaBuilding::ItemProducer => {
                entity.item_ejector = Some(ItemEjector::new(&[top(0)]));
                entity.set_wired_pins(Some(WiredPins::new(&[pin(
                    Direction::Bottom,
                    PinType::Acceptor,
                )])));
                entity.item_producer = true;
            }
            MetaBuilding::ConstantProducer => {
                entity.item_ejector = Some(ItemEjector::new(&[top(0)]));
                entity.item_producer = true;
                entity.set_constant_signal(Some(None));
            }
            MetaBuilding::GoalAcceptor => {
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![input(0, 0, Direction::Bottom, shape)],
                });
                entity.item_processor = Some(ItemProcessor::new(ProcessorType::Goal, None, 1));
                entity.set_goal_acceptor(Some(Box::new(crate::puzzle::GoalAcceptor::default())));
            }
            MetaBuilding::Block => {}
        }
    }

    /// `updateVariants(entity, rotationVariant, variant)`.
    /// The table components are the building's (a registered one's live in
    /// the entity manager's tables): `None` for buildings that have none,
    /// as belts and wires ([`PartsMut::entity_only`]).
    pub fn update_variants(self, parts: PartsMut<'_>, rotation_variant: u8, variant: Variant) {
        let PartsMut {
            entity,
            item_ejector: mut ejector,
            item_processor: mut processor,
            underground_belt,
            miner,
            ..
        } = parts;
        let top = |x: i32| SlotPos {
            pos: TileVec::new(x, 0),
            direction: Direction::Top,
        };
        let input = |x: i32, y: i32, direction: Direction, filter: Option<ItemType>| AcceptorSlot {
            pos: TileVec::new(x, y),
            direction,
            filter,
        };
        let shape = Some(ItemType::Shape);
        let color = Some(ItemType::Color);
        match self {
            MetaBuilding::Belt => {
                if let Some(belt) = entity.belt.as_mut() {
                    belt.direction = BELT_VARIANT_TO_DIRECTION[rotation_variant as usize];
                }
            }
            MetaBuilding::Storage
            | MetaBuilding::Stacker
            | MetaBuilding::Mixer
            | MetaBuilding::Trash
            | MetaBuilding::Hub
            | MetaBuilding::WireTunnel
            | MetaBuilding::ConstantSignal
            | MetaBuilding::Lever
            | MetaBuilding::Display
            | MetaBuilding::Filter
            | MetaBuilding::Reader
            | MetaBuilding::Analyzer
            | MetaBuilding::Comparator
            | MetaBuilding::ItemProducer
            | MetaBuilding::ConstantProducer
            | MetaBuilding::GoalAcceptor
            | MetaBuilding::Block => {}
            MetaBuilding::Wire => {
                let wire = entity.wire_mut().expect("wire component");
                wire.wire_type = WireType::BY_ROTATION_VARIANT[rotation_variant as usize];
                wire.variant = WireVariant::from_building_variant(variant);
            }
            MetaBuilding::Transistor => {
                entity.wired_pins_mut().expect("pins").slots[1].direction =
                    if variant == Variant::Mirrored {
                        Direction::Right
                    } else {
                        Direction::Left
                    };
            }
            MetaBuilding::LogicGate | MetaBuilding::VirtualProcessor => {
                let pin =
                    |direction: Direction, kind: PinType| (TileVec::new(0, 0), direction, kind);
                let (gate, layout) = match (self, variant) {
                    (MetaBuilding::LogicGate, Variant::Default | Variant::Xor | Variant::Or) => (
                        match variant {
                            Variant::Xor => LogicGateType::Xor,
                            Variant::Or => LogicGateType::Or,
                            _ => LogicGateType::And,
                        },
                        vec![
                            pin(Direction::Top, PinType::Ejector),
                            pin(Direction::Left, PinType::Acceptor),
                            pin(Direction::Right, PinType::Acceptor),
                        ],
                    ),
                    (MetaBuilding::LogicGate, Variant::Not) => (
                        LogicGateType::Not,
                        vec![
                            pin(Direction::Top, PinType::Ejector),
                            pin(Direction::Bottom, PinType::Acceptor),
                        ],
                    ),
                    (MetaBuilding::VirtualProcessor, Variant::Default | Variant::Unstacker) => (
                        if variant == Variant::Unstacker {
                            LogicGateType::Unstacker
                        } else {
                            LogicGateType::Cutter
                        },
                        vec![
                            pin(Direction::Left, PinType::Ejector),
                            pin(Direction::Right, PinType::Ejector),
                            pin(Direction::Bottom, PinType::Acceptor),
                        ],
                    ),
                    (MetaBuilding::VirtualProcessor, Variant::Rotator) => (
                        LogicGateType::Rotator,
                        vec![
                            pin(Direction::Top, PinType::Ejector),
                            pin(Direction::Bottom, PinType::Acceptor),
                        ],
                    ),
                    (MetaBuilding::VirtualProcessor, Variant::Stacker | Variant::Painter) => (
                        if variant == Variant::Painter {
                            LogicGateType::Painter
                        } else {
                            LogicGateType::Stacker
                        },
                        vec![
                            pin(Direction::Top, PinType::Ejector),
                            pin(Direction::Bottom, PinType::Acceptor),
                            pin(Direction::Right, PinType::Acceptor),
                        ],
                    ),
                    _ => panic!("unknown logic gate type: {}", variant.name()),
                };
                entity.set_logic_gate(Some(gate));
                entity.wired_pins_mut().expect("pins").set_slots(&layout);
            }
            MetaBuilding::Balancer => {
                let side = |inverse: bool| {
                    if inverse {
                        Direction::Left
                    } else {
                        Direction::Right
                    }
                };
                let (acceptors, ejectors) = match variant {
                    Variant::Default => (
                        vec![
                            input(0, 0, Direction::Bottom, None),
                            input(1, 0, Direction::Bottom, None),
                        ],
                        vec![top(0), top(1)],
                    ),
                    Variant::Merger | Variant::MergerInverse => (
                        vec![
                            input(0, 0, Direction::Bottom, None),
                            input(0, 0, side(variant == Variant::MergerInverse), None),
                        ],
                        vec![top(0)],
                    ),
                    Variant::Splitter | Variant::SplitterInverse => (
                        vec![input(0, 0, Direction::Bottom, None)],
                        vec![
                            top(0),
                            SlotPos {
                                pos: TileVec::new(0, 0),
                                direction: side(variant == Variant::SplitterInverse),
                            },
                        ],
                    ),
                    _ => panic!("Unknown balancer variant: {}", variant.name()),
                };
                entity.item_acceptor.as_mut().expect("acceptor").slots = acceptors;
                ejector.as_mut().expect("ejector").set_slots(&ejectors);
            }
            MetaBuilding::Miner => {
                miner.expect("miner component").chainable = variant == Variant::Chainable;
            }
            MetaBuilding::Cutter => {
                let (slots, t): (Vec<SlotPos>, _) = match variant {
                    Variant::Default => (vec![top(0), top(1)], ProcessorType::Cutter),
                    Variant::Quad => ((0..4).map(top).collect(), ProcessorType::CutterQuad),
                    _ => panic!("Unknown painter variant: {}", variant.name()),
                };
                ejector.as_mut().expect("ejector").set_slots(&slots);
                processor.as_mut().expect("processor").processor_type = t;
            }
            MetaBuilding::Rotator => {
                processor.as_mut().expect("processor").processor_type = match variant {
                    Variant::Default => ProcessorType::Rotator,
                    Variant::Ccw => ProcessorType::RotatorCcw,
                    Variant::Rotate180 => ProcessorType::Rotator180,
                    _ => panic!("Unknown rotator variant: {}", variant.name()),
                };
            }
            MetaBuilding::Painter => {
                let right_out = SlotPos {
                    pos: TileVec::new(1, 0),
                    direction: Direction::Right,
                };
                let (acceptors, ejectors, t, requirement, inputs) = match variant {
                    Variant::Default | Variant::Mirrored => (
                        vec![
                            input(0, 0, Direction::Left, shape),
                            input(
                                1,
                                0,
                                if variant == Variant::Default {
                                    Direction::Top
                                } else {
                                    Direction::Bottom
                                },
                                color,
                            ),
                        ],
                        vec![right_out],
                        ProcessorType::Painter,
                        None,
                        2,
                    ),
                    Variant::Double => (
                        vec![
                            input(0, 0, Direction::Left, shape),
                            input(0, 1, Direction::Left, shape),
                            input(1, 0, Direction::Top, color),
                        ],
                        vec![right_out],
                        ProcessorType::PainterDouble,
                        None,
                        3,
                    ),
                    Variant::Quad => (
                        vec![
                            input(0, 0, Direction::Left, shape),
                            input(0, 0, Direction::Bottom, color),
                            input(1, 0, Direction::Bottom, color),
                            input(2, 0, Direction::Bottom, color),
                            input(3, 0, Direction::Bottom, color),
                        ],
                        vec![top(0)],
                        ProcessorType::PainterQuad,
                        Some(ProcessingRequirement::PainterQuad),
                        5,
                    ),
                    _ => panic!("Unknown painter variant: {}", variant.name()),
                };
                // Four logical acceptors for the quad painter, none otherwise.
                entity.set_wired_pins((variant == Variant::Quad).then(|| {
                    WiredPins::new(
                        &[0, 1, 2, 3]
                            .map(|x| (TileVec::new(x, 0), Direction::Bottom, PinType::Acceptor)),
                    )
                }));
                entity.item_acceptor.as_mut().expect("acceptor").slots = acceptors;
                ejector.as_mut().expect("ejector").set_slots(&ejectors);
                let p = processor.as_mut().expect("processor");
                p.processor_type = t;
                p.processing_requirement = requirement;
                p.inputs_per_charge = inputs;
            }
            MetaBuilding::UndergroundBelt => {
                let ub = underground_belt.expect("underground belt");
                ub.tier = if variant == Variant::Tier2 { 1 } else { 0 };
                let mode = UNDERGROUND_ROTATION_VARIANT_TO_MODE[rotation_variant as usize];
                ub.mode = mode;
                match mode {
                    UndergroundMode::Sender => {
                        ejector.as_mut().expect("ejector").set_slots(&[]);
                        entity.item_acceptor.as_mut().expect("acceptor").slots =
                            vec![input(0, 0, Direction::Bottom, None)];
                    }
                    UndergroundMode::Receiver => {
                        entity.item_acceptor.as_mut().expect("acceptor").slots = vec![];
                        ejector.as_mut().expect("ejector").set_slots(&[top(0)]);
                    }
                }
            }
        }
    }

    /// `computeOptimalDirectionAndRotationVariantAtTile({ tile, rotation, variant, layer })`.
    pub fn compute_optimal_direction_and_rotation_variant_at_tile(
        self,
        map: &BaseMap,
        entities: &EntityManager,
        tile: TileVec,
        rotation: Rotation,
        variant: Variant,
    ) -> (Rotation, u8) {
        match self {
            MetaBuilding::Belt => belt_optimal_direction(map, entities, tile, rotation),
            MetaBuilding::UndergroundBelt => crate::underground::underground_optimal_direction(
                map, entities, tile, rotation, variant,
            ),
            MetaBuilding::Wire => {
                crate::wires::wire_optimal_direction(map, entities, tile, variant)
            }
            _ => {
                if !self.is_rotateable() {
                    (Rotation::R0, 0)
                } else {
                    (rotation, 0)
                }
            }
        }
    }
}

/// `MetaBeltBuilding.computeOptimalDirectionAndRotationVariantAtTile`.
fn belt_optimal_direction(
    map: &BaseMap,
    entities: &EntityManager,
    tile: TileVec,
    rotation: Rotation,
) -> (Rotation, u8) {
    let top = rotation.to_direction();
    let right = rotation.plus(Rotation::R90).to_direction();
    let bottom = rotation.plus(Rotation::R180).to_direction();
    let left = rotation.plus(Rotation::R270).to_direction();

    let (ejectors, acceptors) = ejectors_and_acceptors_at_tile(map, entities, tile);

    // Upstream's naming: an ejector pointing *into* `left` sits on our right.
    let (mut has_bottom_ejector, mut has_right_ejector, mut has_left_ejector) =
        (false, false, false);
    for to_direction in ejectors {
        if to_direction == top {
            has_bottom_ejector = true;
        } else if to_direction == left {
            has_right_ejector = true;
        } else if to_direction == right {
            has_left_ejector = true;
        }
    }
    let (mut has_top_acceptor, mut has_left_acceptor, mut has_right_acceptor) =
        (false, false, false);
    for from_direction in acceptors {
        if from_direction == bottom {
            has_top_acceptor = true;
        } else if from_direction == right {
            has_left_acceptor = true;
        } else if from_direction == left {
            has_right_acceptor = true;
        }
    }

    if !has_bottom_ejector {
        if has_right_ejector && !has_left_ejector {
            return (rotation.plus(Rotation::R270), 2);
        }
        if has_left_ejector && !has_right_ejector {
            return (rotation.plus(Rotation::R90), 1);
        }
    }
    if !has_top_acceptor {
        if has_right_acceptor && !has_left_acceptor {
            return (rotation, 2);
        }
        if has_left_acceptor && !has_right_acceptor {
            return (rotation, 1);
        }
    }
    (rotation, 0)
}

/// `GameLogic.getEjectorsAndAcceptorsAtTile(tile)`, reduced to what callers
/// use: the world `toDirection` of every ejector slot that ejects into `tile`,
/// and the world `fromDirection` of every acceptor slot that accepts from
/// `tile`, in upstream's neighbour/slot order.
pub fn ejectors_and_acceptors_at_tile(
    map: &BaseMap,
    entities: &EntityManager,
    tile: TileVec,
) -> (Vec<Direction>, Vec<Direction>) {
    let mut ejectors = Vec::new();
    let mut acceptors = Vec::new();
    for dx in -1..=1i32 {
        for dy in -1..=1i32 {
            if dx.abs() + dy.abs() != 1 {
                continue;
            }
            let Some(id) = map.layer_content_xy(tile.x + dx, tile.y + dy, Layer::Regular) else {
                continue;
            };
            let entity = entities
                .get(id)
                .expect("map references unregistered entity");
            let static_comp = &entity.static_map;

            let mut ejector_slots: Vec<SlotPos> =
                entities.ejector(id).map(|e| e.layout()).unwrap_or_default();
            let mut acceptor_slots: Vec<SlotPos> = entity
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
            if let Some(belt) = &entity.belt {
                ejector_slots.push(belt.fake_ejector_slot());
                acceptor_slots.push(belt.fake_acceptor_slot());
            }

            for slot in &ejector_slots {
                let ws_tile = static_comp.local_tile_to_world(slot.pos);
                let ws_direction = static_comp.local_direction_to_world(slot.direction);
                if (ws_tile + ws_direction.to_vector()) == tile {
                    ejectors.push(ws_direction);
                }
            }
            for slot in &acceptor_slots {
                let ws_tile = static_comp.local_tile_to_world(slot.pos);
                let ws_direction = static_comp.local_direction_to_world(slot.direction);
                if (ws_tile + ws_direction.to_vector()) == tile {
                    acceptors.push(ws_direction);
                }
            }
        }
    }
    (ejectors, acceptors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip() {
        for &(code, meta, variant, rv) in REGISTRY {
            assert_eq!(
                code_from_building_data(meta, variant, rv),
                BuildingCode(code)
            );
            let data = building_data(BuildingCode(code));
            assert_eq!(
                (data.meta, data.variant, data.rotation_variant),
                (meta, variant, rv)
            );
        }
        assert_eq!(
            building_data(BuildingCode(21)).tile_size,
            TileVec::new(2, 2)
        );
    }

    #[test]
    fn belt_entity_direction_follows_rotation_variant() {
        for (rv, dir) in BELT_VARIANT_TO_DIRECTION.iter().enumerate() {
            let e = MetaBuilding::Belt.create_entity(
                TileVec::new(0, 0),
                Rotation::R90,
                Rotation::R90,
                rv as u8,
                Variant::Default,
            );
            assert_eq!(e.belt.unwrap().direction, *dir);
            assert_eq!(e.static_map.code, BuildingCode(rv as u32 + 1));
        }
    }
}
