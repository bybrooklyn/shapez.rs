//! What the world view keeps from one frame to the next.
//!
//! Upstream looks at every building of every chunk in view each frame, and
//! so did this port: a sprite's name built and looked up for each belt, ten
//! passes over a chunk's buildings to find the few with something moving on
//! them, every belt path of the map checked against the view. Only items,
//! belts' animation frame and overlays change from frame to frame, though;
//! the buildings change when the player builds. Here each chunk's fixed
//! part is worked out once and kept while the chunk's stamp stays the same
//! ([`shapez_sim::map::MapChunk::stamp`]), and so are the belt paths in
//! view and the overview's pictures. What ends up in the draw list is the
//! same, sprite for sprite.

use std::collections::HashMap;
use std::f32::consts::PI;

use shapez_sim::building::{MetaBuilding, building_data};
use shapez_sim::entity::{BeltComponent, StaticMapEntity};
use shapez_sim::item_processor::ProcessingRequirement;
use shapez_sim::map::{CHUNK_SIZE, Layer, MapChunk};
use shapez_sim::{Direction, EntityId, Item, MapResource, PathId, Shape, World};

use crate::assets::Assets;
use crate::atlas::Region;
use crate::camera::TILE_SIZE;
use crate::draw::{Instance, Rect, Rgba, Space};
use crate::hash::FastMap;
use crate::scene::{Theme, live, resource_item, static_sprite};

const HALF_TILE: f32 = TILE_SIZE / 2.0;

/// A chunk not drawn for this many frames is forgotten.
const FORGET_AFTER: u64 = 240;

/// A building's sprite, ready for the draw list.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placed {
    /// The box that must touch the view for it to be drawn.
    pub cull: Rect,
    pub sprite: Instance,
}

/// `drawSpriteOnBoundsClipped(parameters, sprite, extrudePixels)`: where a
/// building's sprite goes.
pub(crate) fn place_on_bounds(sm: &StaticMapEntity, region: &Region, extrude: f32) -> Placed {
    let bounds = sm.tile_space_bounds();
    let cull = Rect::new(
        bounds.x as f32 * TILE_SIZE - extrude * 4.0,
        bounds.y as f32 * TILE_SIZE - extrude * 4.0,
        bounds.w as f32 * TILE_SIZE + extrude * 8.0,
        bounds.h as f32 * TILE_SIZE + extrude * 8.0,
    );
    let size = sm.tile_size();
    let (sx, sy) = (size.x as f32, size.y as f32);
    let wx = sm.origin.x as f32 * TILE_SIZE;
    let wy = sm.origin.y as f32 * TILE_SIZE;
    let rect = Rect::new(
        wx - extrude * sx,
        wy - extrude * sy,
        TILE_SIZE * sx + 2.0 * extrude * sx,
        TILE_SIZE * sy + 2.0 * extrude * sy,
    );
    let degrees = sm.rotation.degrees();
    let sprite = if degrees == 0 {
        Instance::sprite(Space::World, region, rect, Rgba::WHITE)
    } else {
        Instance::sprite_rotated(
            Space::World,
            region,
            rect,
            (wx + HALF_TILE, wy + HALF_TILE),
            degrees as f32 * PI / 180.0,
            Rgba::WHITE,
        )
    };
    Placed { cull, sprite }
}

/// The three belt pictures (`forward`, `left`, `right`), as
/// [`Assets::belts`] has them.
fn belt_picture(direction: Direction) -> usize {
    match direction {
        Direction::Left => 1,
        Direction::Right => 2,
        _ => 0,
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PlacedBelt {
    pub placed: Placed,
    /// Which of [`Assets::belts`].
    pub picture: usize,
    pub id: EntityId,
}

/// A chunk's buildings and resources, sorted by what draws them.
#[derive(Debug, Clone, Default)]
pub(crate) struct ChunkView {
    stamp: u64,
    dark: bool,
    last_drawn: u64,
    /// The resource tiles' backgrounds.
    pub backgrounds: Vec<Instance>,
    /// The resource items no building covers: tile and item.
    pub items: Vec<(Rect, Item)>,
    pub belts: Vec<PlacedBelt>,
    /// The building sprites, with the uid of one that reaches into another
    /// chunk (which is drawn once, by the first of them).
    pub statics: Vec<(Placed, Option<EntityId>)>,
    /// The buildings each system looks at every frame.
    pub underlays: Vec<EntityId>,
    pub ejectors: Vec<EntityId>,
    pub acceptors: Vec<EntityId>,
    pub miners: Vec<EntityId>,
    pub levers: Vec<EntityId>,
    pub displays: Vec<EntityId>,
    pub storages: Vec<EntityId>,
    pub producers: Vec<EntityId>,
    pub goals: Vec<EntityId>,
    pub overlays: Vec<EntityId>,
}

impl ChunkView {
    fn build(world: &World, chunk: &MapChunk, assets: &Assets, theme: &Theme) -> ChunkView {
        let mut view = ChunkView {
            stamp: chunk.stamp(),
            dark: *theme == Theme::DARK,
            ..Default::default()
        };
        let white = assets.white();
        for x in 0..CHUNK_SIZE {
            for y in 0..CHUNK_SIZE {
                let (tx, ty) = (chunk.tile_x + x, chunk.tile_y + y);
                let Some(resource) = chunk.lower_layer_at(tx, ty) else {
                    continue;
                };
                let item = resource_item(resource);
                let rect = Rect::new(
                    tx as f32 * TILE_SIZE,
                    ty as f32 * TILE_SIZE,
                    TILE_SIZE,
                    TILE_SIZE,
                );
                if let Some(color) = theme.resource_background(&item) {
                    let color = Rgba::hex(color).with_alpha(0.5);
                    view.backgrounds
                        .push(Instance::sprite(Space::World, &white, rect, color));
                }
                if chunk.layer_content(tx, ty, Layer::Regular).is_none() {
                    view.items.push((rect, item));
                }
            }
        }
        let inside = Rect::new(
            chunk.tile_x as f32,
            chunk.tile_y as f32,
            CHUNK_SIZE as f32,
            CHUNK_SIZE as f32,
        );
        for &id in &chunk.contained_regular {
            let entity = live(world, id);
            let sm = &entity.static_map;
            if let Some(belt) = entity.belt {
                let picture = belt_picture(belt.direction);
                view.belts.push(PlacedBelt {
                    placed: place_on_bounds(sm, &assets.belts[picture][0], 0.0),
                    picture,
                    id,
                });
            }
            if let Some(name) = static_sprite(entity) {
                let region = assets.sprite(&format!("buildings/{name}"));
                let b = sm.tile_space_bounds();
                let alone = b.x as f32 >= inside.x
                    && b.y as f32 >= inside.y
                    && (b.x + b.w) as f32 <= inside.x + inside.w
                    && (b.y + b.h) as f32 <= inside.y + inside.h;
                view.statics
                    .push((place_on_bounds(sm, &region, 2.0), (!alone).then_some(id)));
            }
            let meta = building_data(sm.code).meta;
            for (list, has) in [
                (
                    &mut view.underlays,
                    matches!(meta, MetaBuilding::Balancer | MetaBuilding::Reader),
                ),
                (&mut view.ejectors, world.entities.ejector(id).is_some()),
                (&mut view.acceptors, entity.item_acceptor.is_some()),
                (&mut view.miners, world.entities.miner(id).is_some()),
                (&mut view.levers, entity.lever().is_some()),
                (&mut view.displays, entity.display),
                (&mut view.storages, world.entities.storage(id).is_some()),
                (&mut view.producers, entity.item_producer),
                (&mut view.goals, entity.goal_acceptor().is_some()),
                (
                    &mut view.overlays,
                    match world.entities.processor(id) {
                        Some(p) => {
                            p.processing_requirement == Some(ProcessingRequirement::PainterQuad)
                        }
                        None => entity.filter().is_some(),
                    } || entity.belt_reader().is_some(),
                ),
            ] {
                if has {
                    list.push(id);
                }
            }
        }
        view
    }
}

/// A belt of a path: what placing an item on it needs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PathBelt {
    pub sm: StaticMapEntity,
    pub belt: BeltComponent,
    pub length: f64,
    /// The box an item on it stays in.
    pub reach: Rect,
}

/// The belt paths in and around the view.
#[derive(Debug, Clone, Default)]
pub(crate) struct Paths {
    buildings: u64,
    chunks: (i32, i32, i32, i32),
    /// In the belt system's order.
    pub in_view: Vec<PathId>,
    belts: FastMap<PathId, Vec<PathBelt>>,
}

impl Paths {
    /// Finds the paths with a belt in the chunks `x0..=x1`, `y0..=y1`,
    /// unless they are the ones found last.
    fn update(&mut self, world: &World, chunks: (i32, i32, i32, i32)) {
        let buildings = world.map.buildings_stamp();
        let built = self.buildings != buildings;
        if !built && self.chunks == chunks {
            return;
        }
        if built {
            self.belts.clear();
        }
        self.buildings = buildings;
        self.chunks = chunks;
        let mut near = Vec::new();
        for cx in chunks.0..=chunks.2 {
            for cy in chunks.1..=chunks.3 {
                let Some(chunk) = world.map.chunk(cx, cy) else {
                    continue;
                };
                for &id in &chunk.contained_regular {
                    if let Some(path) = live(world, id).belt.and_then(|b| b.assigned_path) {
                        let i = path.index as usize;
                        if i >= near.len() {
                            near.resize(i + 1, false);
                        }
                        near[i] = true;
                    }
                }
            }
        }
        self.in_view.clear();
        self.in_view.extend(
            world
                .belts
                .path_ids()
                .iter()
                .filter(|p| near.get(p.index as usize).copied().unwrap_or(false)),
        );
        if self.belts.len() > 4 * self.in_view.len() + 64 {
            self.belts.clear();
        }
        for &path in &self.in_view {
            self.belts.entry(path).or_insert_with(|| {
                let belts = &world.belts.get(path).entity_path;
                belts.iter().map(|&id| PathBelt::new(world, id)).collect()
            });
        }
    }

    /// The belts of a path in [`Paths::in_view`], from start to end.
    pub fn belts(&self, path: PathId) -> &[PathBelt] {
        &self.belts[&path]
    }
}

impl PathBelt {
    fn new(world: &World, id: EntityId) -> PathBelt {
        let entity = live(world, id);
        let belt = entity.belt.expect("belt path entity is a belt");
        let o = entity.static_map.origin;
        // The item's own size either side, and a little for rounding.
        let r = crate::scene::DEFAULT_ITEM_DIAMETER + 1.0;
        PathBelt {
            sm: entity.static_map,
            belt,
            length: belt.effective_length_tiles(),
            reach: Rect::new(
                o.x as f32 * TILE_SIZE - r,
                o.y as f32 * TILE_SIZE - r,
                TILE_SIZE + 2.0 * r,
                TILE_SIZE + 2.0 * r,
            ),
        }
    }
}

/// A picture of the map overview: an aggregate of 4 x 4 chunks.
#[derive(Debug, Clone)]
pub(crate) struct Aggregate {
    /// The map's stamp when this was last looked at.
    seen: u64,
    /// The largest stamp of its chunks.
    stamp: u64,
    /// Its name in the assets' pool.
    pub key: String,
    /// Whether all its chunks exist.
    pub complete: bool,
    /// Where its shape patches' items go, in world pixels.
    pub patches: Vec<(Shape, f32, f32)>,
}

/// Which aggregate, and the look it is drawn in.
pub(crate) type AggregateKey = (i32, i32, u8);

/// See the module.
#[derive(Debug, Clone, Default)]
pub struct SceneCache {
    frame: u64,
    chunks: FastMap<(i32, i32), ChunkView>,
    pub(crate) paths: Paths,
    aggregates: HashMap<AggregateKey, Aggregate, crate::hash::BuildFastHasher>,
}

impl SceneCache {
    /// Starts a frame showing the chunks `x0..=x1`, `y0..=y1`: brings what
    /// is kept about them up to date.
    pub(crate) fn update_chunks(
        &mut self,
        world: &World,
        assets: &Assets,
        theme: &Theme,
        (x0, y0, x1, y1): (i32, i32, i32, i32),
    ) {
        self.frame += 1;
        for cx in x0..=x1 {
            for cy in y0..=y1 {
                let Some(chunk) = world.map.chunk(cx, cy) else {
                    self.chunks.remove(&(cx, cy));
                    continue;
                };
                let dark = *theme == Theme::DARK;
                let view = self.chunks.entry((cx, cy)).or_default();
                if view.stamp != chunk.stamp() || view.dark != dark {
                    *view = ChunkView::build(world, chunk, assets, theme);
                }
                view.last_drawn = self.frame;
            }
        }
        if self.frame.is_multiple_of(60) {
            let frame = self.frame;
            self.chunks
                .retain(|_, v| v.last_drawn + FORGET_AFTER > frame);
        }
    }

    pub(crate) fn update_paths(&mut self, world: &World, chunks: (i32, i32, i32, i32)) {
        self.paths.update(world, chunks);
    }

    /// The chunk as [`SceneCache::update_chunks`] left it.
    pub(crate) fn chunk(&self, cx: i32, cy: i32) -> Option<&ChunkView> {
        self.chunks.get(&(cx, cy))
    }

    /// Aggregate `(ax, ay)` drawn in `look`, `side` chunks a side.
    pub(crate) fn aggregate(
        &mut self,
        world: &World,
        ax: i32,
        ay: i32,
        look: u8,
        side: i32,
    ) -> &Aggregate {
        // Far more than a screen shows, even zoomed out all the way.
        if self.aggregates.len() > 4096 {
            self.aggregates.clear();
        }
        let now = world.map.stamp();
        let kept = self
            .aggregates
            .entry((ax, ay, look))
            .or_insert_with(|| Aggregate {
                seen: 0,
                stamp: 0,
                key: String::new(),
                complete: false,
                patches: Vec::new(),
            });
        if kept.seen == now {
            return kept;
        }
        kept.seen = now;
        let chunks = || {
            (0..side)
                .flat_map(move |dx| (0..side).map(move |dy| (ax * side + dx, ay * side + dy)))
                .map(|(cx, cy)| world.map.chunk(cx, cy))
        };
        let stamp = chunks().flatten().map(MapChunk::stamp).max().unwrap_or(0);
        if kept.stamp == stamp && !kept.key.is_empty() {
            return kept;
        }
        kept.stamp = stamp;
        kept.key = format!("agg/{ax}/{ay}/{stamp:x}/{look}");
        kept.complete = chunks().all(|c| c.is_some());
        kept.patches.clear();
        for chunk in chunks().flatten() {
            for patch in &chunk.patches {
                if let (MapResource::Shape(shape), Some((px, py))) = (&patch.item, patch.pos) {
                    let corner = |chunk: i32| {
                        // As `drawOverlay` adds them up, for the same bits.
                        let first = chunk.div_euclid(side);
                        let dims = TILE_SIZE * CHUNK_SIZE as f32 * side as f32;
                        first as f32 * dims
                            + chunk.rem_euclid(side) as f32 * (TILE_SIZE * CHUNK_SIZE as f32)
                    };
                    kept.patches.push((
                        *shape,
                        corner(chunk.x) + px as f32 * TILE_SIZE,
                        corner(chunk.y) + py as f32 * TILE_SIZE,
                    ));
                }
            }
        }
        kept
    }
}
