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
use crate::parallel::each_in_parallel;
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

/// The tiles of a chunk, as one array index (`[local_x][local_y]`).
const CHUNK_TILES: usize = MAP_CHUNK_SIZE * MAP_CHUNK_SIZE;

fn tile_index(lx: usize, ly: usize) -> usize {
    lx * MAP_CHUNK_SIZE + ly
}

/// Which entity stands on each tile of a chunk, on one layer. Most chunks
/// have nothing on the wires layer, and most a player scrolls past nothing
/// at all, so the tiles are allocated when the first entity comes; each is
/// a uid in 4 bytes. A uid that doesn't fit (only an odd savegame has one)
/// goes into `wide`.
#[derive(Debug, Clone, Default)]
struct Grid {
    tiles: Option<Box<[u32; CHUNK_TILES]>>,
    wide: Vec<(usize, EntityId)>,
}

impl Grid {
    const EMPTY: u32 = u32::MAX;
    const WIDE: u32 = u32::MAX - 1;

    #[inline]
    fn get(&self, tile: usize) -> Option<EntityId> {
        match self.tiles.as_ref()?[tile] {
            Self::EMPTY => None,
            Self::WIDE => self.wide.iter().find(|(t, _)| *t == tile).map(|(_, e)| *e),
            uid => Some(EntityId(uid as u64)),
        }
    }

    fn set(&mut self, tile: usize, entity: Option<EntityId>) {
        if entity.is_none() && self.tiles.is_none() {
            return;
        }
        let tiles = self
            .tiles
            .get_or_insert_with(|| Box::new([Self::EMPTY; CHUNK_TILES]));
        if tiles[tile] == Self::WIDE {
            self.wide.retain(|(t, _)| *t != tile);
        }
        tiles[tile] = match entity {
            None => Self::EMPTY,
            Some(id) if id.0 < Self::WIDE as u64 => id.0 as u32,
            Some(id) => {
                self.wide.push((tile, id));
                Self::WIDE
            }
        };
    }
}

/// A chunk's resources: the few kinds it has, and which of them each tile
/// is (nothing allocated for a chunk without any).
#[derive(Debug, Clone, Default)]
struct Resources {
    kinds: Vec<MapResource>,
    /// Per tile: 0 for none, else one more than the index into `kinds`.
    tiles: Option<Box<[u8; CHUNK_TILES]>>,
}

impl Resources {
    fn pack(layer: &LowerLayer) -> Resources {
        let mut out = Resources::default();
        for (lx, column) in layer.iter().enumerate() {
            for (ly, resource) in column.iter().enumerate() {
                let Some(resource) = resource else { continue };
                let kind = match out.kinds.iter().position(|k| k == resource) {
                    Some(kind) => kind,
                    None => {
                        out.kinds.push(*resource);
                        out.kinds.len() - 1
                    }
                };
                // At most 256 tiles, so at most 256 kinds; upstream places
                // three patches at most.
                let kind = u8::try_from(kind + 1).expect("a chunk has a few resources");
                out.tiles.get_or_insert_with(|| Box::new([0; CHUNK_TILES]))[tile_index(lx, ly)] =
                    kind;
            }
        }
        out.kinds.shrink_to_fit();
        out
    }

    #[inline]
    fn get(&self, tile: usize) -> Option<&MapResource> {
        match self.tiles.as_ref()?[tile] {
            0 => None,
            kind => Some(&self.kinds[kind as usize - 1]),
        }
    }
}

/// One 16x16 chunk (`MapChunk`).
#[derive(Debug, Clone)]
pub struct MapChunk {
    pub x: i32,
    pub y: i32,
    pub tile_x: i32,
    pub tile_y: i32,
    /// `lowerLayer`: the generated resources.
    lower_layer: Resources,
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
        let mut chunk = MapChunk::empty(x, y);
        chunk.generate(seed);
        chunk
    }

    /// A chunk before its resources are made.
    fn empty(x: i32, y: i32) -> MapChunk {
        MapChunk {
            x,
            y,
            tile_x: x * CHUNK_SIZE,
            tile_y: y * CHUNK_SIZE,
            lower_layer: Resources::default(),
            patches: Vec::new(),
            contents: Grid::default(),
            wire_contents: Grid::default(),
            contained_entities: Vec::new(),
            contained_regular: Vec::new(),
            contained_wires: Vec::new(),
            stamp: next_stamp(),
        }
    }

    fn generate(&mut self, seed: i64) {
        let (lower_layer, patches) = generate_chunk(seed, self.x, self.y);
        self.lower_layer = Resources::pack(&lower_layer);
        self.patches = patches;
    }

    /// Changes whenever a building in the chunk is placed, removed, turned
    /// or takes another variant, to a number no chunk of any map has had
    /// before: what was drawn for one stamp needn't be worked out again.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The tile's index in this chunk's arrays.
    fn tile(&self, world_x: i32, world_y: i32) -> usize {
        let (lx, ly) = self.local(world_x, world_y);
        tile_index(lx, ly)
    }

    /// The tile's local coordinates in this chunk.
    fn local(&self, world_x: i32, world_y: i32) -> (usize, usize) {
        let lx = world_x - self.tile_x;
        let ly = world_y - self.tile_y;
        assert!((0..CHUNK_SIZE).contains(&lx), "local x out of chunk: {lx}");
        assert!((0..CHUNK_SIZE).contains(&ly), "local y out of chunk: {ly}");
        (lx as usize, ly as usize)
    }

    /// `getLowerLayerFromWorldCoords`.
    pub fn lower_layer_at(&self, world_x: i32, world_y: i32) -> Option<&MapResource> {
        let tile = self.tile(world_x, world_y);
        self.lower_layer.get(tile)
    }

    /// `getLayerContentFromWorldCoords`.
    pub fn layer_content(&self, world_x: i32, world_y: i32, layer: Layer) -> Option<EntityId> {
        let tile = self.tile(world_x, world_y);
        match layer {
            Layer::Regular => self.contents.get(tile),
            Layer::Wires => self.wire_contents.get(tile),
        }
    }

    /// `getLayersContentsMultipleFromWorldCoords`: regular first, then wires.
    pub fn layers_contents_multiple(&self, world_x: i32, world_y: i32) -> Vec<EntityId> {
        let tile = self.tile(world_x, world_y);
        self.contents
            .get(tile)
            .into_iter()
            .chain(self.wire_contents.get(tile))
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
        let tile = self.tile(world_x, world_y);
        let grid = match layer {
            Layer::Regular => &mut self.contents,
            Layer::Wires => &mut self.wire_contents,
        };
        let old = grid.get(tile);
        assert!(
            contents.is_none() || old.is_none(),
            "Tile already used: {world_x} / {world_y}"
        );
        grid.set(tile, contents);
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

    /// Puts an entity new to this chunk on tiles inside it; `false` if one
    /// is taken.
    fn fill_new(&mut self, entity: EntityId, tiles: TileRect, layer: Layer) -> bool {
        let (lx, ly) = self.local(tiles.x, tiles.y);
        let (grid, by_layer) = match layer {
            Layer::Regular => (&mut self.contents, &mut self.contained_regular),
            Layer::Wires => (&mut self.wire_contents, &mut self.contained_wires),
        };
        for x in lx..lx + tiles.w as usize {
            for y in ly..ly + tiles.h as usize {
                let tile = tile_index(x, y);
                if grid.get(tile).is_some() {
                    return false;
                }
                grid.set(tile, Some(entity));
            }
        }
        self.contained_entities.push(entity);
        by_layer.push(entity);
        true
    }
}

/// Upstream `fastArrayDeleteValueIfContained`: remove by swapping the last
/// element into the hole.
pub(crate) fn fast_array_delete_value_if_contained<T: PartialEq>(array: &mut Vec<T>, value: T) {
    if let Some(index) = array.iter().position(|v| *v == value) {
        array.swap_remove(index);
    }
}

/// Hashes a chunk's coordinates by multiplying them (every tile looked up
/// hashes one, and drawing looks up many a frame).
#[derive(Debug, Default, Clone, Copy)]
struct ChunkHasher(u64);

impl Hasher for ChunkHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u32(u32::from(b));
        }
    }
    fn write_i32(&mut self, n: i32) {
        self.write_u32(n as u32);
    }
    fn write_u32(&mut self, n: u32) {
        self.0 = (self.0.rotate_left(32) ^ u64::from(n)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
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

    /// Creates the chunks under each of `areas` that aren't there yet, in the
    /// order placing something on them one by one would. Making a chunk
    /// (its resources) is most of the work of loading a game, and on the
    /// desktop this makes them on several threads.
    pub(crate) fn create_chunks(&mut self, areas: &[TileRect]) {
        let mut new = Vec::new();
        let mut last = None;
        for a in areas {
            let (x0, y0) = Self::tile_to_chunk(a.x, a.y);
            let (x1, y1) = Self::tile_to_chunk(a.right() - 1, a.bottom() - 1);
            if last == Some((x0, y0, x1, y1)) {
                continue;
            }
            last = Some((x0, y0, x1, y1));
            for x in x0..=x1 {
                for y in y0..=y1 {
                    let next = self.chunks.len() + new.len();
                    self.chunk_index.entry((x, y)).or_insert_with(|| {
                        new.push((x, y));
                        next
                    });
                }
            }
        }
        let first = self.chunks.len();
        let seed = self.seed;
        self.chunks.reserve_exact(new.len());
        self.chunks
            .extend(new.iter().map(|&(x, y)| MapChunk::empty(x, y)));
        self.chunks_stamp = next_stamp();
        // (A chunk's 256 tiles are worth about as many buildings.)
        each_in_parallel(&mut self.chunks[first..], new.len() * 256, |_, chunk| {
            chunk.generate(seed);
        });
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
    // Not inlined: in the tick's one big function it cost the loops around
    // it their registers (ticks 6% slower), and it's rarely called there.
    #[inline(never)]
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

    /// [`BaseMap::place_static_entity`] for a building new to the map, as a
    /// loading game places one: `false`, with part of it placed, if any of
    /// its tiles is taken.
    pub(crate) fn try_place_static_entity(
        &mut self,
        entity: EntityId,
        bounds: TileRect,
        layer: Layer,
    ) -> bool {
        // Nearly every building stands in one chunk, so it is looked up once
        // for all of its tiles.
        let mut dx = 0;
        while dx < bounds.w {
            let x = bounds.x + dx;
            let w = (CHUNK_SIZE - x.rem_euclid(CHUNK_SIZE)).min(bounds.w - dx);
            let mut dy = 0;
            while dy < bounds.h {
                let y = bounds.y + dy;
                let h = (CHUNK_SIZE - y.rem_euclid(CHUNK_SIZE)).min(bounds.h - dy);
                let chunk = self.chunk_at_tile_or_create(x, y);
                if !chunk.fill_new(entity, TileRect::new(x, y, w, h), layer) {
                    return false;
                }
                chunk.stamp = next_stamp();
                dy += h;
            }
            dx += w;
        }
        self.buildings_stamp = next_stamp();
        true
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
        // As a loading game makes and fills chunks.
        let mut loaded = BaseMap::new(1);
        let all = loaded.stamp();
        loaded.create_chunks(&[TileRect::new(0, 0, 32, 1)]);
        assert!(loaded.stamp() > all && loaded.stamp() >= stamps(&loaded)[1]);
        let (before, buildings) = (stamps(&loaded), loaded.buildings_stamp());
        assert!(loaded.try_place_static_entity(
            EntityId(1),
            TileRect::new(2, 2, 2, 1),
            Layer::Regular
        ));
        let now = stamps(&loaded);
        assert!(now[0] > before[0] && now[1] == before[1]);
        assert!(loaded.buildings_stamp() > buildings && loaded.stamp() >= now[0]);
    }

    #[test]
    fn a_uid_too_large_for_a_tile_is_kept_whole() {
        let mut map = BaseMap::new(1);
        let uids = [0, u32::MAX as u64 - 1, u32::MAX as u64, u64::MAX];
        for (x, uid) in uids.into_iter().enumerate() {
            let tile = TileRect::new(x as i32, 0, 1, 1);
            map.place_static_entity(EntityId(uid), tile, Layer::Wires);
        }
        for (x, uid) in uids.into_iter().enumerate() {
            let x = x as i32;
            assert_eq!(
                map.layer_content_xy(x, 0, Layer::Wires),
                Some(EntityId(uid))
            );
            assert_eq!(map.layers_contents_multiple_xy(x, 0), [EntityId(uid)]);
            map.remove_static_entity(TileRect::new(x, 0, 1, 1), Layer::Wires);
            assert!(!map.is_tile_used_xy(x, 0, Layer::Wires));
        }
        let chunk = map.chunk(0, 0).unwrap();
        assert!(chunk.wire_contents.wide.is_empty() && chunk.contained_wires.is_empty());
    }

    #[test]
    fn a_chunk_keeps_every_generated_resource() {
        let mut map = BaseMap::new(12345);
        for (cx, cy) in (-6..6).flat_map(|x| (-6..6).map(move |y| (x, y))) {
            let layer = crate::worldgen::generate_lower_layer(12345, cx, cy);
            let chunk = map.chunk_or_create(cx, cy);
            for (lx, column) in layer.iter().enumerate() {
                for (ly, resource) in column.iter().enumerate() {
                    let (x, y) = (chunk.tile_x + lx as i32, chunk.tile_y + ly as i32);
                    assert_eq!(chunk.lower_layer_at(x, y), resource.as_ref());
                }
            }
        }
    }

    #[test]
    #[should_panic(expected = "Tile already used")]
    fn double_occupancy_panics_like_upstream_assert() {
        let mut map = BaseMap::new(1);
        map.place_static_entity(EntityId(1), TileRect::new(0, 0, 1, 1), Layer::Regular);
        map.place_static_entity(EntityId(2), TileRect::new(0, 0, 1, 1), Layer::Regular);
    }
}
