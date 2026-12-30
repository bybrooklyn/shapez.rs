//! Miners (`systems/miner.js`) and the storage system's output
//! (`systems/storage.js`).
//!
//! A miner produces the resource under it every `1 / minerSpeed` seconds and
//! ejects it; overshoot of up to one tick is carried into the next cycle so
//! the rate doesn't depend on the tick rate. A chainable miner hands its
//! items to the chainable miner it points at instead (which passes them on,
//! ahead of its own production).

use crate::entity::{ChainedMiner, EntityId};
use crate::item::Item;
use crate::map::Layer;
use crate::world::World;
use crate::worldgen::MapResource;

fn resource_item(r: MapResource) -> Item {
    match r {
        MapResource::Shape(s) => Item::Shape(s),
        MapResource::Color(c) => Item::Color(c),
    }
}

impl World {
    /// `MinerSystem.update()`.
    pub(crate) fn miner_update(&mut self) {
        let mining_speed = self.improvements.miner_base_speed();
        // Entities only come and go through placement and removal, never
        // during an update, so the list holds still.
        for i in 0..self.entities.with(crate::entity::Component::Miner).len() {
            let id = self.entities.with(crate::entity::Component::Miner)[i];
            let needs_recompute = self.miner_needs_recompute;
            let (origin, cached) = {
                let origin = self.entities.get(id).expect("listed").static_map.origin;
                let m = self.entities.miners.get_mut(id).expect("listed");
                if needs_recompute {
                    m.cached_chained_miner = ChainedMiner::Unknown;
                }
                (origin, m.cached_mined_item)
            };
            if cached.is_none() {
                let Some(below) = self.map.lower_layer_content_xy(origin.x, origin.y) else {
                    continue;
                };
                self.miner_mut(id).cached_mined_item = Some(resource_item(below));
            }

            if let Some(&first) = self.miner_mut(id).item_chain_buffer.first() {
                if self.miner_try_perform_eject(id, first) {
                    self.miner_mut(id).item_chain_buffer.remove(0);
                    continue;
                }
            }

            let mine_duration = 1.0 / mining_speed;
            let now = self.time.now();
            let time_since_mine = now - self.miner_mut(id).last_mining_time;
            if time_since_mine > mine_duration {
                let buffer = f64::min(time_since_mine - mine_duration, self.tickrate.delta_seconds);
                let item = self.miner_mut(id).cached_mined_item.expect("set above");
                if self.miner_try_perform_eject(id, item) {
                    // signals.itemProduced
                    self.analytics.on_item_produced(&item);
                    self.miner_mut(id).last_mining_time = now - buffer;
                }
            }
        }
        self.miner_needs_recompute = false;
    }

    fn miner_mut(&mut self, id: EntityId) -> &mut crate::entity::Miner {
        self.entities.miner_mut(id).expect("entity is not a miner")
    }

    /// `findChainedMiner(entity)`. Looking up the lower layer can create
    /// map chunks, exactly as upstream.
    fn miner_find_chained_miner(&mut self, id: EntityId) -> ChainedMiner {
        let static_comp = self.entities.get(id).expect("listed").static_map;
        let slot = self
            .entities
            .ejector(id)
            .expect("miner has an ejector")
            .slots[0];
        if self
            .map
            .lower_layer_content_xy(static_comp.origin.x, static_comp.origin.y)
            .is_none()
        {
            return ChainedMiner::Unknown;
        }
        let ejecting_pos = static_comp.local_tile_to_world(slot.pos);
        let ejecting_direction = static_comp.local_direction_to_world(slot.direction);
        let target = ejecting_pos + ejecting_direction.to_vector();
        if let Some(tid) = self
            .map
            .layer_content_xy(target.x, target.y, Layer::Regular)
        {
            let chainable = self.entities.miner(tid).is_some_and(|m| m.chainable);
            if chainable
                && self
                    .map
                    .lower_layer_content_xy(target.x, target.y)
                    .is_some()
            {
                return ChainedMiner::Miner(tid);
            }
        }
        ChainedMiner::NoChain
    }

    /// `findChainedMiner(entity)` for the HUD (`HUDMinerHighlight`): the
    /// chainable miner this one feeds, if any. It reads the lower layer
    /// without creating chunks (the HUD draws only what is on screen,
    /// whose chunks exist).
    pub fn chained_miner_of(&self, id: EntityId) -> Option<EntityId> {
        let static_comp = self.entities.get(id)?.static_map;
        let slot = self.entities.ejector(id)?.slots.first()?;
        let lower = |x: i32, y: i32| {
            self.map
                .chunk_at_tile(x, y)
                .and_then(|c| c.lower_layer_at(x, y))
                .is_some()
        };
        if !lower(static_comp.origin.x, static_comp.origin.y) {
            return None;
        }
        let ejecting_pos = static_comp.local_tile_to_world(slot.pos);
        let ejecting_direction = static_comp.local_direction_to_world(slot.direction);
        let target = ejecting_pos + ejecting_direction.to_vector();
        let tid = self
            .map
            .layer_content_xy(target.x, target.y, Layer::Regular)?;
        let chainable = self.entities.miner(tid).is_some_and(|m| m.chainable);
        (chainable && lower(target.x, target.y)).then_some(tid)
    }

    /// `tryPerformMinerEject(entity, item)`.
    fn miner_try_perform_eject(&mut self, id: EntityId, item: Item) -> bool {
        let (chainable, target) = {
            let m = self.miner_mut(id);
            (m.chainable, m.cached_chained_miner)
        };
        if chainable {
            // Upstream reads the cache into a local first: a fresh lookup only
            // takes effect from the next call.
            if target == ChainedMiner::Unknown {
                let found = self.miner_find_chained_miner(id);
                self.miner_mut(id).cached_chained_miner = found;
            }
            if let ChainedMiner::Miner(target) = target {
                return self.miner_mut(target).try_accept_chained_item(item);
            }
        }
        self.entities
            .ejector_mut(id)
            .expect("miner has an ejector")
            .try_eject(0, item)
    }

    /// `StorageSystem.update()`: a storage puts one stored item into its
    /// first free ejector slot per tick. (The overlay fade and the wired pin
    /// values it also sets are render and wire state.)
    pub(crate) fn storage_update(&mut self) {
        // Entities only come and go through placement and removal, never
        // during an update, so the list holds still.
        self.storage_sleep.fit(
            self.entities.storages.generation(),
            self.entities.storages.len(),
        );
        for row in 0..self.entities.storages.len() {
            if self.storage_sleep.is_asleep(row) {
                continue;
            }
            let crate::entity::SplitMut {
                mut entities,
                ejectors,
                storages,
                ..
            } = self.entities.split_mut();
            let (id, storage) = storages.at_mut(row);
            // Whether the ejector has no free slot (when there is something
            // to eject).
            let mut blocked = false;
            if let Some(stored) = storage.stored_item
                && storage.stored_count > 0
            {
                let erow = storage
                    .ejector_row
                    .get(ejectors.generation(), || ejectors.row(id))
                    .expect("storage has an ejector");
                let ejector = ejectors.at_mut(erow).1;
                match ejector.first_free_slot() {
                    Some(slot) => {
                        if ejector.try_eject(slot, stored) {
                            storage.stored_count -= 1;
                            if storage.stored_count == 0 {
                                storage.stored_item = None;
                            }
                        }
                    }
                    None => blocked = true,
                }
            }
            // lerp(overlayOpacity, target, 0.05)
            let target = if storage.stored_count > 0 { 1.0 } else { 0.0 };
            storage.overlay_opacity = storage.overlay_opacity * (1.0 - 0.05) + target * 0.05;
            // A wired pins component is not guaranteed, but if it's there,
            // set its values. (Only storages write a storage's pins, so
            // values the same as last tick's are already there.)
            let pins = (storage.stored_item, storage.is_full());
            if storage.pins_written.0 != Some(pins) {
                storage.pins_written.0 = Some(pins);
                if let Some(wired) = entities.get_mut(id).expect("listed").wired_pins_mut() {
                    wired.slots[0].value = pins.0;
                    wired.slots[1].value = Some(Item::Boolean(pins.1));
                }
            }
            // Asleep until something changes for it (see `Sleepers`): the
            // next step would eject nothing and leave the overlay as it is.
            if (storage.stored_count == 0 || blocked)
                && storage.overlay_opacity * (1.0 - 0.05) + target * 0.05 == storage.overlay_opacity
            {
                self.storage_sleep.put_to_sleep(row);
            }
        }
    }
}
