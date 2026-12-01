//! Buildings: meta buildings, building codes and entity construction.
//!
//! Ports `meta_building.js` (the logic parts), `building_codes.js`,
//! `meta_building_registry.js` (variant registration) and, so far, the
//! buildings needed through conveyor belts: `buildings/belt.js` and
//! `buildings/storage.js` (used as an item sink; its own output system is
//! not ported yet).
//!
//! Building codes are upstream's `internalId`s, which are what savegames
//! store in `StaticMapEntity.code`; they must never change.

use crate::entity::{
    AcceptorSlot, BeltComponent, Entity, EntityId, EntityManager, ItemAcceptor, ItemEjector,
    SlotPos, StaticMapEntity, Storage,
};
use crate::geometry::{Direction, Rotation, TileVec};
use crate::map::{BaseMap, Layer};

/// `StaticMapEntity.code`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BuildingCode(pub u32);

/// A building variant (`defaultBuildingVariant` = "default").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Variant {
    Default,
}

impl Variant {
    pub fn name(self) -> &'static str {
        match self {
            Variant::Default => "default",
        }
    }
}

/// The meta building classes ported so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MetaBuilding {
    Belt,
    Storage,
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
    (21, MetaBuilding::Storage, Variant::Default, 0),
];

/// `getBuildingDataFromCode(code)`. Panics on unknown codes (upstream asserts).
pub fn building_data(code: BuildingCode) -> BuildingData {
    let &(_, meta, variant, rotation_variant) = REGISTRY
        .iter()
        .find(|(c, ..)| *c == code.0)
        .unwrap_or_else(|| panic!("Invalid building code: {}", code.0));
    BuildingData {
        meta,
        variant,
        rotation_variant,
        tile_size: meta.dimensions(variant),
    }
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

/// Storage capacity (`storageSize` in buildings/storage.js).
pub const STORAGE_SIZE: f64 = 5000.0;

impl MetaBuilding {
    /// `getId()`.
    pub fn id(self) -> &'static str {
        match self {
            MetaBuilding::Belt => "belt",
            MetaBuilding::Storage => "storage",
        }
    }

    /// `getDimensions(variant)`.
    pub fn dimensions(self, _variant: Variant) -> TileVec {
        match self {
            MetaBuilding::Belt => TileVec::new(1, 1),
            MetaBuilding::Storage => TileVec::new(2, 2),
        }
    }

    /// `getLayer()`.
    pub fn layer(self) -> Layer {
        Layer::Regular
    }

    /// `getIsReplaceable(variant, rotationVariant)`.
    pub fn is_replaceable(self, _variant: Variant, _rotation_variant: u8) -> bool {
        matches!(self, MetaBuilding::Belt)
    }

    /// `getIsRemovable(root)`.
    pub fn is_removable(self) -> bool {
        true
    }

    /// `getIsRotateable()`.
    pub fn is_rotateable(self) -> bool {
        true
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
    ) -> Entity {
        let mut entity = Entity {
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
            item_ejector: None,
            storage: None,
        };
        self.setup_entity_components(&mut entity);
        self.update_variants(&mut entity, rotation_variant, variant);
        entity
    }

    /// `setupEntityComponents(entity)`.
    fn setup_entity_components(self, entity: &mut Entity) {
        match self {
            MetaBuilding::Belt => {
                entity.belt = Some(BeltComponent {
                    direction: Direction::Top,
                    assigned_path: None,
                });
            }
            MetaBuilding::Storage => {
                entity.item_ejector = Some(ItemEjector {
                    slots: vec![
                        SlotPos {
                            pos: TileVec::new(0, 0),
                            direction: Direction::Top,
                        },
                        SlotPos {
                            pos: TileVec::new(1, 0),
                            direction: Direction::Top,
                        },
                    ],
                });
                entity.item_acceptor = Some(ItemAcceptor {
                    slots: vec![
                        AcceptorSlot {
                            pos: TileVec::new(0, 1),
                            direction: Direction::Bottom,
                            filter: None,
                        },
                        AcceptorSlot {
                            pos: TileVec::new(1, 1),
                            direction: Direction::Bottom,
                            filter: None,
                        },
                    ],
                });
                entity.storage = Some(Storage::new(STORAGE_SIZE));
                // Upstream also adds WiredPins (two logical ejectors); wires are
                // not ported yet.
            }
        }
    }

    /// `updateVariants(entity, rotationVariant, variant)`.
    pub fn update_variants(self, entity: &mut Entity, rotation_variant: u8, _variant: Variant) {
        if self == MetaBuilding::Belt {
            if let Some(belt) = entity.belt.as_mut() {
                belt.direction = BELT_VARIANT_TO_DIRECTION[rotation_variant as usize];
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
        _variant: Variant,
    ) -> (Rotation, u8) {
        match self {
            MetaBuilding::Belt => belt_optimal_direction(map, entities, tile, rotation),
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

            let mut ejector_slots: Vec<SlotPos> = entity
                .item_ejector
                .as_ref()
                .map(|e| e.slots.clone())
                .unwrap_or_default();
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
