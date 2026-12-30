//! The world map container: chunks, per-tile entity occupancy on the regular
//! and wires layers, and the generated resource (lower) layer.
//!
//! Ports upstream `map.js` (`BaseMap`) and the storage half of `map_chunk.js`
//! (`MapChunk`: contents, wireContents, containedEntities,
//! containedEntitiesByLayer, lowerLayer). Resource generation itself is
//! [`crate::worldgen`].
//!
//! Not ported (render-only): `MapChunkAggregate` (overview drawing cache),
//! `MapChunkView`, chunk patches (used to draw resource labels), world-space
//! rectangles.
//!
//! Chunks are created on demand exactly where upstream creates them
//! (`getOrCreateChunkAtTile`, `getChunk(.., true)`) and keep upstream's
//! insertion order (`chunksById` is a JS `Map`).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::entity::EntityId;
use crate::geometry::TileRect;
use crate::worldgen::{LowerLayer, MAP_CHUNK_SIZE, MapResource, Patch, generate_chunk};

/// `globalConfig.mapChunkSize` as a signed tile count.
pub const CHUNK_SIZE: i32 = MAP_CHUNK_SIZE as i32;

/// Which layer an entity lives on (`entity.layer`: "regular" | "wires").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layer {
    Regular,
    Wires,
}

impl Layer {
    pub fn name(self) -> &'static str {
        match self {
            Layer::Regular => "regular",
            Layer::Wires => "wires",
        }
    }
}

/// A number no other change of any map has had, larger than all before it.
fn next_stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Hashes chunk coordinates by multiplying them (they are small integers
/// close together, looked up many times a frame).
#[derive(Default, Clone, Copy)]
struct ChunkHasher(u64);

impl Hasher for ChunkHasher {
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_i32(i32::from(b));
        }
    }
    fn write_i32(&mut self, n: i32) {
        self.0 = (self.0 ^ u64::from(n as u32))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(5);
    }
}

type Grid = [[Option<EntityId>; MAP_CHUNK_SIZE]; MAP_CHUNK_SIZE];

/// One 16x16 chunk (`MapChunk`).
#[derive(Debug, Clone)]
pub struct MapChunk {
    pub x: i32,
    pub y: i32,
    pub tile_x: i32,
    pub tile_y: i32,
    /// Generated resources, indexed `[local_x][local_y]`.
    pub lower_layer: LowerLayer,
    /// `patches`: where each resource patch was drawn (for the map overview).
    pub patches: Vec<Patch>,
    contents: Grid,
    wire_contents: Grid,
    /// `containedEntities`: every entity touching this chunk (both layers).
    pub contained_entities: Vec<EntityId>,
    /// `containedEntitiesByLayer.regular`.
    pub contained_regular: Vec<EntityId>,
    /// `containedEntitiesByLayer.wires`.
    pub contained_wires: Vec<EntityId>,
    stamp: u64,
}

impl MapChunk {
    fn new(seed: i64, x: i32, y: i32) -> MapChunk {
        let (lower_layer, patches) = generate_chunk(seed, x, y);
        MapChunk {
            x,
            y,
            tile_x: x * CHUNK_SIZE,
            tile_y: y * CHUNK_SIZE,
            lower_layer,
            patches,
            contents: [[None; MAP_CHUNK_SIZE]; MAP_CHUNK_SIZE],
            wire_contents: [[None; MAP_CHUNK_SIZE]; MAP_CHUNK_SIZE],
            contained_entities: Vec::new(),
            contained_regular: Vec::new(),
            contained_wires: Vec::new(),
            stamp: next_stamp(),
        }
    }

    /// Changes whenever a building in the chunk is placed, removed, turned
    /// or takes another variant, to a number no chunk of any map has had
    /// before: what was drawn for one stamp needn't be worked out again.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    fn local(&self, world_x: i32, world_y: i32) -> (usize, usize) {
        let lx = world_x - self.tile_x;
        let ly = world_y - self.tile_y;
        assert!((0..CHUNK_SIZE).contains(&lx), "local x out of chunk: {lx}");
        assert!((0..CHUNK_SIZE).contains(&ly), "local y out of chunk: {ly}");
        (lx as usize, ly as usize)
    }

    /// `getLowerLayerFromWorldCoords`.
    pub fn lower_layer_at(&self, world_x: i32, world_y: i32) -> Option<&MapResource> {
        let (lx, ly) = self.local(world_x, world_y);
        self.lower_layer[lx][ly].as_ref()
    }

    /// `getLayerContentFromWorldCoords`.
    pub fn layer_content(&self, world_x: i32, world_y: i32, layer: Layer) -> Option<EntityId> {
        let (lx, ly) = self.local(world_x, world_y);
        match layer {
            Layer::Regular => self.contents[lx][ly],
            Layer::Wires => self.wire_contents[lx][ly],
        }
    }

    /// `getLayersContentsMultipleFromWorldCoords`: regular first, then wires.
    pub fn layers_contents_multiple(&self, world_x: i32, world_y: i32) -> Vec<EntityId> {
        let (lx, ly) = self.local(world_x, world_y);
        self.contents[lx][ly]
            .into_iter()
            .chain(self.wire_contents[lx][ly])
            .collect()
    }

    /// `setLayerContentFromWorldCords`. Panics like upstream's assertion when
    /// writing an entity onto an occupied tile.
    fn set_layer_content(
        &mut self,
        world_x: i32,
        world_y: i32,
        contents: Option<EntityId>,
        layer: Layer,
    ) {
        let (lx, ly) = self.local(world_x, world_y);
        let slot = match layer {
            Layer::Regular => &mut self.contents[lx][ly],
            Layer::Wires => &mut self.wire_contents[lx][ly],
        };
        let old = *slot;
        assert!(
            contents.is_none() || old.is_none(),
            "Tile already used: {world_x} / {world_y}"
        );
        *slot = contents;
        let by_layer = match layer {
            Layer::Regular => &mut self.contained_regular,
            Layer::Wires => &mut self.contained_wires,
        };
        if let Some(old) = old {
            // Upstream: fastArrayDeleteValueIfContained (swap with last).
            fast_array_delete_value_if_contained(&mut self.contained_entities, old);
            fast_array_delete_value_if_contained(by_layer, old);
        }
        if let Some(new) = contents {
            if !self.contained_entities.contains(&new) {
                self.contained_entities.push(new);
            }
            if !by_layer.contains(&new) {
                by_layer.push(new);
            }
        }
    }
}

/// Upstream `fastArrayDeleteValueIfContained`: remove by swapping the last
/// element into the hole.
pub(crate) fn fast_array_delete_value_if_contained<T: PartialEq>(array: &mut Vec<T>, value: T) {
    if let Some(index) = array.iter().position(|v| *v == value) {
        array.swap_remove(index);
    }
}

/// The map (`BaseMap`).
#[derive(Debug, Clone)]
pub struct BaseMap {
    pub seed: i64,
    chunks: Vec<MapChunk>,
    chunk_index: HashMap<(i32, i32), usize, BuildHasherDefault<ChunkHasher>>,
    chunks_stamp: u64,
    buildings_stamp: u64,
}

impl BaseMap {
    pub fn new(seed: i64) -> BaseMap {
        BaseMap {
            seed,
            chunks: Vec::new(),
            chunk_index: HashMap::default(),
            chunks_stamp: next_stamp(),
            buildings_stamp: next_stamp(),
        }
    }

    /// The largest [`MapChunk::stamp`] so far or more: while it stays, no
    /// chunk was made and none changed.
    pub fn stamp(&self) -> u64 {
        self.chunks_stamp.max(self.buildings_stamp)
    }

    /// Like [`BaseMap::stamp`], but making a chunk leaves it: while it
    /// stays, the buildings and so the belt paths are the same ones.
    pub fn buildings_stamp(&self) -> u64 {
        self.buildings_stamp
    }

    /// Tells the chunk at a tile that the building there was turned or
    /// took another variant in place.
    pub(crate) fn building_changed(&mut self, tile_x: i32, tile_y: i32) {
        let stamp = next_stamp();
        self.buildings_stamp = stamp;
        self.chunk_at_tile_or_create(tile_x, tile_y).stamp = stamp;
    }

    /// All chunks, in creation order (upstream `chunksById` iteration order).
    pub fn chunks(&self) -> &[MapChunk] {
        &self.chunks
    }

    /// `getChunk(chunkX, chunkY, false)`.
    pub fn chunk(&self, chunk_x: i32, chunk_y: i32) -> Option<&MapChunk> {
        self.chunk_index
            .get(&(chunk_x, chunk_y))
            .map(|&i| &self.chunks[i])
    }

    /// `getChunk(chunkX, chunkY, true)`.
    pub fn chunk_or_create(&mut self, chunk_x: i32, chunk_y: i32) -> &mut MapChunk {
        let index = match self.chunk_index.get(&(chunk_x, chunk_y)) {
            Some(&i) => i,
            None => {
                let chunk = MapChunk::new(self.seed, chunk_x, chunk_y);
                self.chunks_stamp = chunk.stamp;
                self.chunks.push(chunk);
                let i = self.chunks.len() - 1;
                self.chunk_index.insert((chunk_x, chunk_y), i);
                i
            }
        };
        &mut self.chunks[index]
    }

    /// Tile -> chunk coordinate (`Math.floor(tile / mapChunkSize)`).
    pub fn tile_to_chunk(tile_x: i32, tile_y: i32) -> (i32, i32) {
        (tile_x.div_euclid(CHUNK_SIZE), tile_y.div_euclid(CHUNK_SIZE))
    }

    /// `getOrCreateChunkAtTile`.
    pub fn chunk_at_tile_or_create(&mut self, tile_x: i32, tile_y: i32) -> &mut MapChunk {
        let (cx, cy) = Self::tile_to_chunk(tile_x, tile_y);
        self.chunk_or_create(cx, cy)
    }

    /// `getChunkAtTileOrNull`.
    pub fn chunk_at_tile(&self, tile_x: i32, tile_y: i32) -> Option<&MapChunk> {
        let (cx, cy) = Self::tile_to_chunk(tile_x, tile_y);
        self.chunk(cx, cy)
    }

    /// `getLowerLayerContentXY` (creates the chunk, like upstream).
    pub fn lower_layer_content_xy(&mut self, x: i32, y: i32) -> Option<MapResource> {
        self.chunk_at_tile_or_create(x, y)
            .lower_layer_at(x, y)
            .cloned()
    }

    /// `getLayerContentXY` / `getTileContent`.
    pub fn layer_content_xy(&self, x: i32, y: i32, layer: Layer) -> Option<EntityId> {
        self.chunk_at_tile(x, y)
            .and_then(|c| c.layer_content(x, y, layer))
    }

    /// `getLayersContentsMultipleXY`.
    pub fn layers_contents_multiple_xy(&self, x: i32, y: i32) -> Vec<EntityId> {
        match self.chunk_at_tile(x, y) {
            Some(c) => c.layers_contents_multiple(x, y),
            None => Vec::new(),
        }
    }

    /// `isTileUsedXY` / `isTileUsed`.
    pub fn is_tile_used_xy(&self, x: i32, y: i32, layer: Layer) -> bool {
        self.layer_content_xy(x, y, layer).is_some()
    }

    /// `placeStaticEntity`: writes the entity into every tile of its bounds.
    pub fn place_static_entity(&mut self, entity: EntityId, bounds: TileRect, layer: Layer) {
        for dx in 0..bounds.w {
            for dy in 0..bounds.h {
                let (x, y) = (bounds.x + dx, bounds.y + dy);
                let chunk = self.chunk_at_tile_or_create(x, y);
                chunk.set_layer_content(x, y, Some(entity), layer);
                chunk.stamp = next_stamp();
            }
        }
        self.buildings_stamp = next_stamp();
    }

    /// `removeStaticEntity`: clears every tile of the entity's bounds.
    pub fn remove_static_entity(&mut self, bounds: TileRect, layer: Layer) {
        for dx in 0..bounds.w {
            for dy in 0..bounds.h {
                let (x, y) = (bounds.x + dx, bounds.y + dy);
                let chunk = self.chunk_at_tile_or_create(x, y);
                chunk.set_layer_content(x, y, None, layer);
                chunk.stamp = next_stamp();
            }
        }
        self.buildings_stamp = next_stamp();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_to_chunk_floors_negative_coordinates() {
        assert_eq!(BaseMap::tile_to_chunk(0, 15), (0, 0));
        assert_eq!(BaseMap::tile_to_chunk(16, -1), (1, -1));
        assert_eq!(BaseMap::tile_to_chunk(-16, -17), (-1, -2));
    }

    #[test]
    fn place_and_remove_multi_tile_entity_across_chunks() {
        let mut map = BaseMap::new(1);
        let e = EntityId(10000);
        let rect = TileRect::new(15, -1, 2, 2); // touches four chunks
        map.place_static_entity(e, rect, Layer::Regular);
        for t in rect.tiles() {
            assert_eq!(map.layer_content_xy(t.x, t.y, Layer::Regular), Some(e));
            assert!(!map.is_tile_used_xy(t.x, t.y, Layer::Wires));
        }
        assert_eq!(map.chunks().len(), 4);
        map.remove_static_entity(rect, Layer::Regular);
        for t in rect.tiles() {
            assert_eq!(map.layer_content_xy(t.x, t.y, Layer::Regular), None);
        }
        assert!(map.chunks().iter().all(|c| c.contained_entities.is_empty()));
        assert_eq!(map.layer_content_xy(1000, 1000, Layer::Regular), None);
    }

    #[test]
    fn stamps_change_with_the_buildings_and_only_where_they_are() {
        let mut map = BaseMap::new(1);
        map.chunk_or_create(0, 0);
        map.chunk_or_create(1, 0);
        let stamps = |m: &BaseMap| [0, 1].map(|x| m.chunk(x, 0).unwrap().stamp());
        let (before, all, buildings) = (stamps(&map), map.stamp(), map.buildings_stamp());
        // Another chunk made: neither these nor the buildings change.
        map.chunk_or_create(5, 5);
        assert_eq!((stamps(&map), map.buildings_stamp()), (before, buildings));
        assert_ne!(map.stamp(), all);
        // A building placed, turned and removed: a new stamp each time, in
        // its chunk only.
        let tile = TileRect::new(3, 3, 1, 1);
        let mut seen = vec![before[0]];
        let steps: [fn(&mut BaseMap, TileRect); 3] = [
            |m, t| m.place_static_entity(EntityId(1), t, Layer::Regular),
            |m, t| m.building_changed(t.x, t.y),
            |m, t| m.remove_static_entity(t, Layer::Regular),
        ];
        for step in steps {
            let buildings = map.buildings_stamp();
            step(&mut map, tile);
            let now = stamps(&map);
            assert!(!seen.contains(&now[0]));
            assert_eq!(now[1], before[1]);
            assert_ne!(map.buildings_stamp(), buildings);
            assert!(map.stamp() >= now[0]);
            seen.push(now[0]);
        }
        // Another map never repeats one.
        let mut other = BaseMap::new(1);
        assert!(!seen.contains(&other.chunk_or_create(0, 0).stamp()));
    }

    #[test]
    #[should_panic(expected = "Tile already used")]
    fn double_occupancy_panics_like_upstream_assert() {
        let mut map = BaseMap::new(1);
        map.place_static_entity(EntityId(1), TileRect::new(0, 0, 1, 1), Layer::Regular);
        map.place_static_entity(EntityId(2), TileRect::new(0, 0, 1, 1), Layer::Regular);
    }
}
