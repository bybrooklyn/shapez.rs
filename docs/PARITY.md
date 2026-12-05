# PARITY MATRIX

Authoritative feature-parity tracking (SPEC §33). Status legend:

- ✅ done + verified against upstream
- 🟡 in progress / partial
- ⬜ not started

Verification columns: **Behavioral** = differential/property tested vs upstream;
**Visual** = screenshot-compared vs upstream.

| Feature | Upstream source | Rust location | Status | Behavioral | Visual | Tests / notes |
|---|---|---|---|---|---|---|
| Colors (8) + RGB mixing | `game/colors.js` | `sim/color.rs` | ✅ | ✅ | n/a | unit `mixing_is_or`; covered by shape oracle |
| Sub-shapes (R/C/S/W) | `game/shape_definition.js` | `sim/shape.rs` | ✅ | ✅ | ⬜ | — |
| Shape short-key parse/serialize | `shape_definition.js fromShortKey/getHash` | `sim/shape.rs` | ✅ | ✅ | n/a | oracle `hash`/`valid` (8011 cases) |
| Shape validity check | `isValidShortKey` | `sim/shape.rs::is_valid_short_key` | ✅ | ✅ | n/a | oracle `valid` incl. invalid keys |
| Shape rotate CW/CCW/180 | `cloneRotate*` | `sim/shape.rs::clone_rotate_*` | ✅ | ✅ | ⬜ | oracle (12000 cases) |
| Shape cut (quadrant filter) | `cloneFilteredByQuadrants` | `sim/shape.rs::clone_filtered_by_quadrants` | ✅ | ✅ | ⬜ | oracle (12000 cases) |
| Shape paint (1 & 4 color) | `cloneAndPaintWith*` | `sim/shape.rs::clone_and_paint_with*` | ✅ | ✅ | ⬜ | oracle (8000 cases) |
| Shape stack | `cloneAndStackWith` | `sim/shape.rs::clone_and_stack_with` | ✅ | ✅ | ⬜ | oracle (3000 cases) |
| Items (shape/color/boolean) + resolver | `game/items/*`, `base_item.js`, `item_resolver.js` | `sim/item.rs` | ✅ | ✅ | ⬜ | unit tests; exercised by belt oracle (6 item kinds) |
| RNG (Alea PRNG) | `core/rng.ts` | `sim/rng.rs` | ✅ | ✅ | n/a | bit-exact: 20000 draws, 10 seeds (`differential_rng`) |
| World generation (lower/resource layer) | `game/map_chunk.js` | `sim/worldgen.rs` | ✅ | ✅ | ⬜ | 430 chunks / 110k tiles, 5 seeds (`differential_worldgen`); color+shape patches, predefined chunks |
| World map (seed, chunk storage, entity layer) | `game/map.js`, `map_chunk.js` | `sim/map.rs` | ✅ | ✅ | n/a | 601 chunks' contents + 640 lower-layer probes vs upstream (`differential_world`); render-only aggregates omitted |
| Chunk/entity storage | `game/map.js`, `entity*.js` | `sim/map.rs`, `sim/entity.rs` | ✅ | ✅ | n/a | uids, contained lists and order compared per op |
| Building placement | `game/static_map_entity.js`, `meta_building*.js`, `logic.js` | `sim/building.rs`, `sim/world.rs` | 🟡 | ✅ | ⬜ | belt, storage, miner (+chainable), tunnels (2 tiers), cutter/rotator/stacker/mixer/painter variants, balancer, trash, hub; auto-orientation, replace, delete verified (2,005 places / 536 removes); WiredPins slots ported (storage writes its pins; saved); wire networks and prePlacementCheck not ported |
| Conveyor belts | `game/belt_path.js`, `systems/belt.js` | `sim/belt.rs` | 🟡 | ✅ | ⬜ | reference impl, 5,318 ops / 32,399 ticks exact vs upstream; hands over to processors, tunnels and storage; filter pass-over not ported; not yet optimized |
| Underground belts | `systems/underground_belt.js` | `sim/underground.rs` | ✅ | ✅ | ⬜ | both tiers, linking, travel time, backpressure (10/16 pending), smart placement; machine fixture |
| Miners | `systems/miner.js` | `sim/miner.rs` | ✅ | ✅ | ⬜ | timing, chained miners + overflow buffer; machine fixture |
| Cutter/Rotator/Stacker/Painter/Mixer | `systems/item_processor.js`, `buildings/*` | `sim/item_processor.rs` | 🟡 | ✅ | ⬜ | all variants, charges, bonus time; quad painter verified only with no wires connected (wire networks not ported) |
| Balancer (splitter/merger) | `buildings/balancer.js`, `item_processor.js` | `sim/building.rs`, `sim/item_processor.rs` | ✅ | ✅ | ⬜ | all 5 variants, every rotation; hub fixture |
| Storage / Trash | `systems/storage.js`, `buildings/trash.js` | `sim/entity.rs`, `sim/item_processor.rs` | ✅ | ✅ | ⬜ | storage (machine fixture); trash from all four sides (hub fixture) |
| Hub + goals + progression | `game/hub_goals.js`, `modes/regular.js`, `systems/hub.js` | `sim/hub_goals.rs`, `sim/levels.rs` | ✅ | ✅ | ⬜ | story played into freeplay; upgrades bought; level table, 292 upgrade tiers, 1,970 freeplay goals vs upstream |
| Blueprints | `game/blueprint.ts` | — | ⬜ | ⬜ | ⬜ | — |
| Wires + logic gates | `systems/wire.js`, `logic_gate.js`, etc. | — | ⬜ | ⬜ | ⬜ | — |
| Displays / Readers / Filters | `systems/{display,belt_reader,filter}.js` | — | ⬜ | ⬜ | ⬜ | — |
| Tick loop + system order | `core.js`, `time.js`, `dynamic_tickrate.js`, `game_system_manager.js` | `sim/time.rs`, `sim/world.rs` | ✅ | ✅ | n/a | real upstream loop in the oracle; ticks per frame at 10–240 Hz; HUD pause path not ported |
| Item ejector | `systems/item_ejector.js` | `sim/ejector.rs` | ✅ | ✅ | n/a | caches, stale areas, progress, pass-over to belts/processors/tunnels/storage |
| Statistics / production analytics | `game/production_analytics.js` | `sim/analytics.rs` | ✅ | ✅ | ⬜ | every slice of produced/stored/delivered compared per op (hub fixture) |
| Save load/save (v1010) | `savegame/*`, `core/read_write_proxy.js` | `sim/save/*`, `save/*` | ✅ | ✅ | n/a | dump + msgpack exact vs upstream's serializer (233 saves, 165 loads, `saves_match_upstream`, msgpack interop); strict loader (`save_loader`); gzip files and `savegames.bin` vs CE-style files and the web compression APIs (`shapez-save` tests); older save versions refused like CE |
| Puzzle DLC | `game/modes/*`, `savegame/puzzle_serializer.js` | — | ⬜ | ⬜ | ⬜ | Phase 5 |
| Rendering (wgpu/WESL) | `core/*`, `game/hud/*` | — | ⬜ | ⬜ | ⬜ | Phase 2 |
| UI | `src/js/states/*`, `game/hud/*`, `src/css/*` | — | ⬜ | ⬜ | ⬜ | Phase 2–3 |
| Audio | `platform/sound.js`, `sound_proxy.js` | — | ⬜ | ⬜ | ⬜ | — |
| Localization | `translations/`, `languages.ts` | — | ⬜ | ⬜ | ⬜ | preserve resources |
