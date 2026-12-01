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
| World map (seed, chunk storage, entity layer) | `game/map.js`, `map_chunk.js` | `sim/map.rs` | ✅ | ✅ | n/a | 601 chunks' contents + 640 lower-layer probes vs upstream (`differential_belts`); render-only aggregates omitted |
| Chunk/entity storage | `game/map.js`, `entity*.js` | `sim/map.rs`, `sim/entity.rs` | ✅ | ✅ | n/a | uids, contained lists and order compared per op |
| Building placement | `game/static_map_entity.js`, `meta_building*.js`, `logic.js` | `sim/building.rs`, `sim/world.rs` | 🟡 | ✅ | ⬜ | belt + storage only; auto-orientation, replace, delete verified (2,005 places / 536 removes); WiredPins/prePlacementCheck not ported |
| Conveyor belts | `game/belt_path.js`, `systems/belt.js` | `sim/belt.rs` | 🟡 | ✅ | ⬜ | reference impl, 5,318 ops / 32,399 ticks exact vs upstream; pass-over to processors/underground/filter not ported; not yet optimized |
| Underground belts | `systems/underground_belt.js` | — | ⬜ | ⬜ | ⬜ | — |
| Miners | `systems/miner.js` | — | ⬜ | ⬜ | ⬜ | — |
| Cutter/Rotator/Stacker/Painter/Mixer | `systems/item_processor.js`, `buildings/*` | — | ⬜ | ⬜ | ⬜ | shape ops ready |
| Balancer (splitter/merger) | `buildings/balancer.js` | — | ⬜ | ⬜ | ⬜ | — |
| Storage / Trash | `systems/storage.js`, `buildings/trash.js` | `sim/entity.rs` (Storage) | 🟡 | 🟡 | ⬜ | storage accept/take as belt acceptor only; no output system, no trash |
| Hub + goals + progression | `game/hub_goals.js`, `systems/hub.js` | — | ⬜ | ⬜ | ⬜ | — |
| Blueprints | `game/blueprint.ts` | — | ⬜ | ⬜ | ⬜ | — |
| Wires + logic gates | `systems/wire.js`, `logic_gate.js`, etc. | — | ⬜ | ⬜ | ⬜ | — |
| Displays / Readers / Filters | `systems/{display,belt_reader,filter}.js` | — | ⬜ | ⬜ | ⬜ | — |
| Statistics / production analytics | `game/production_analytics.js` | — | ⬜ | ⬜ | ⬜ | — |
| Save load/save (v1010) | `savegame/*`, `core/read_write_proxy.js` | — | ⬜ | ⬜ | ⬜ | round-trip tests early |
| Puzzle DLC | `game/modes/*`, `savegame/puzzle_serializer.js` | — | ⬜ | ⬜ | ⬜ | Phase 5 |
| Rendering (wgpu/WESL) | `core/*`, `game/hud/*` | — | ⬜ | ⬜ | ⬜ | Phase 2 |
| UI | `src/js/states/*`, `game/hud/*`, `src/css/*` | — | ⬜ | ⬜ | ⬜ | Phase 2–3 |
| Audio | `platform/sound.js`, `sound_proxy.js` | — | ⬜ | ⬜ | ⬜ | — |
| Localization | `translations/`, `languages.ts` | — | ⬜ | ⬜ | ⬜ | preserve resources |
