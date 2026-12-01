# ROADMAP

Living implementation plan and the **primary resume point** between sessions.
Update this at the end of every session. Phases follow `SPEC.md` §34.

## Current status — Phase 0 ↔ Phase 1

Last updated: 2026-12-01.

### Done

- **Phase 0 — foundation**
  - Repo initialized (`git`), GPL-3.0 `LICENSE` copied from upstream.
  - Upstream pinned as submodule `upstream/shapez-community-edition/` @
    `fb1717a6878466b7864dbf64934cf9200a6a06da`.
  - Subsystem survey: ~48k LOC JS/TS; game logic ~31k LOC. 23 systems, 25
    buildings, 20 components, 3 item types, 4 sub-shapes, 8 colors. Save version
    **1010** (CE fork refuses older — no migration chain).
  - Cargo workspace (`crates/sim`, headless, `unsafe` forbidden). Release
    profile: thin LTO, codegen-units=1, panic=abort.
  - Differential oracle harness: Node loader (`tools/oracle/`) runs the real
    upstream `shape_definition.js`/`colors.js` logic to emit committed fixtures.
  - Docs: `SPEC.md`, `ARCHITECTURE.md`, `PARITY.md`, `PERFORMANCE.md`,
    `LICENSES.md`, this file.

- **Phase 1 — shapes (keystone)**
  - `crates/sim/src/color.rs`: 8 colors as RGB bitfield, OR mixing, shortcodes,
    names, hex. Matches `colors.js`.
  - `crates/sim/src/shape.rs`: `Shape` — `Copy`, allocation-free `[Layer;4]` +
    len. Short-key parse/serialize, validity, rotate CW/CCW/180, cut
    (`clone_filtered_by_quadrants`), paint (1- and 4-color), stack
    (`clone_and_stack_with` gap algorithm + 4-layer cap). Matches
    `shape_definition.js`.
  - **Verification:** 12 unit tests + a differential test over **43,011** cases
    generated from upstream — all green.

- **Phase 1 — RNG**
  - `crates/sim/src/rng.rs`: exact port of the Alea PRNG (`core/rng.ts`),
    reproducing ECMAScript `ToUint32`/`ToInt32` (`>>> 0`, `| 0`) and UTF-16
    `charCodeAt`. `new`/`from_seed`, `next_f64`, `next_int_range`, `next_range`,
    `choice`.
  - **Verification:** bit-for-bit over **20,000** draws (10 seeds incl.
    multi-byte + negative) vs V8 (`differential_rng`), plus 3 unit tests.

- **Phase 1 — world generation (lower/resource layer)**
  - `crates/sim/src/worldgen.rs`: exact port of `MapChunk.generateLowerLayer`
    and friends — per-chunk RNG seeding (`"{x}|{y}|{seed}"`), color/shape
    patches, distance-based weights, windmill rule, predefined chunks. Uses
    `js_round` (`Math.round`, half toward +∞) and f64 `next_int_range` to match
    the float-argument calls in patch generation.
  - **Verification:** **430 chunks / 110,080 tiles** across 5 seeds match
    upstream tile-for-tile (`differential_worldgen`), covering predefined,
    near, mid, far and mixed-shape chunks. 3 unit tests.

- **Phase 1 — world map, items, entities, placement, belts** (2026-12-01)
  - `geometry.rs`: `Direction`/`Rotation`/`TileVec`/`Vec2`/`TileRect` matching
    `core/vector.js` + `rectangle.js` semantics used by placement.
  - `item.rs`: `Item` (`Copy`) = shape / color / boolean, `as_copyable_key`,
    `Item::resolve` (`item_resolver.js`).
  - `map.rs`: `BaseMap` + `MapChunk` (`map.js`, `map_chunk.js`): seed, chunk
    lookup in insertion order, regular + wire layer grids, contained-entity
    lists with swap-remove, lower-layer queries (uses `worldgen.rs`).
  - `entity.rs`: `EntityId` (uids from 10000 like upstream),
    `StaticMapEntity` transforms, `Belt`, `ItemAcceptor`, `ItemEjector`,
    `Storage` (accept/take only) components, `EntityManager`.
  - `building.rs`: building codes + `MetaBuilding` for belt (3 variants) and
    storage; belt `computeOptimalDirectionAndRotationVariantAtTile` ported
    verbatim (including upstream quirks).
  - `world.rs`: `tryPlaceBuilding`, `freeEntityAreaBeforeBuild`,
    `tryDeleteBuilding`, signal ordering (entityAdded → belt system →
    surrounding re-placement; destroyed likewise).
  - `belt.rs`: faithful `belt_path.js` + `systems/belt.js` reference port —
    path create/extend/split/merge/delete, item spacing, compression counter,
    bound acceptors (belt + storage), per-tick update incl. self-loops.
  - **Verification:** `differential_belts` replays **50 scenarios / 5,318
    ops** (2,005 placements, 536 removals, 1,493 inserts, 32,399 ticks)
    recorded from the **real upstream modules** running under Node, and
    compares every path (items, positions, spacing, length, compression,
    acceptor), every entity and storage after each op, plus 640 lower-layer
    probes and 601 chunks' contents. Floats compared exactly. All green;
    a 0.0001 change to the curved-belt length makes it fail.

### Next (Phase 1 continued)

1. **Deterministic fixed-timestep loop** — derive tick rate + system ordering
   from `core.js`/`game_system_manager.js`/`dynamic_tickrate.js`; replace the
   oracle's faked `dynamicTickrate`/`hubGoals` with real ones.
2. **Item ejector/acceptor systems** — `systems/item_ejector.js`,
   `item_acceptor.js` (belts currently hand items straight to acceptors, as
   upstream does; other buildings need the ejector path).
3. **Basic machine processing** — `item_processor.js` timings for
   cutter/rotator/stacker/painter/mixer using the shape ops already ported.
   Extend the world oracle with each building's meta + system.
4. **Storage output + trash, miners, balancers, underground belts** —
   each with a world-oracle scenario set.
5. **Belt hot-path optimization** — only after the above, measured against the
   reference port (SPEC §12), keeping `differential_belts` green.

### Known open questions / to investigate

- Belt port caveats: belt pass-over into processors / underground / filters
  (`tryPassOverItem`) is not ported yet; `WiredPins` and `prePlacementCheck`
  hooks are not ported; render-only map parts (`MapChunkAggregate`, patch
  draw lists, `worldBounds`) are omitted.
- The world oracle fakes `hubGoals` (belt speed), `dynamicTickrate`
  (deltaSeconds) and runs only the belt system; upstream's
  `debug_checkIntegrity` is run after each op for info (0 reports) rather than
  live, because it trips on transient mid-operation states.
- The worldgen oracle (`gen_worldgen_fixture.mjs`) is hand-transcribed, unlike
  the world oracle which loads real upstream modules — consider moving it onto
  `world_harness.mjs`.

- Exact simulation tick rate and system execution order (read `core.js`,
  `dynamic_tickrate.js`, `game_system_manager.js`).
- Packed/interned shape id for belt hot path (deferred to a perf pass; current
  `Shape` is already `Copy` + allocation-free, which satisfies the belt
  requirement for now).
- Save container/compression format details (`core/read_write_proxy.js`,
  `savegame_serializer.js`) — begin save round-trip tests early (SPEC §19).
