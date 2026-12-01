# ROADMAP

Living implementation plan and the **primary resume point** between sessions.
Update this at the end of every session. Phases follow `SPEC.md` §34.

## Current status — Phase 0 ↔ Phase 1

Last updated: 2026-11-29.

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

### Next (Phase 1 continued)

1. **World map container** — `map.js`: seed storage, chunk container/lookup,
   upper (entity) + wire layers, tile→chunk coordinate math, resource queries.
2. **Items & item resolver** — `base_item.js`, `items/{shape,color,boolean}_item.js`,
   `item_resolver.js`. Shape items wrap `Shape`; color items wrap `Color`;
   boolean items are wire signals. Interning / compact ids for belt transport.
3. **Chunk + entity storage** — sparse chunk map, generational entity ids,
   component storage. Decide specialized storage vs. ECS by measurement.
4. **Building placement** — `static_map_entity.js`, tile occupancy, orientation,
   variants, rotation.
5. **Conveyor reference implementation** — faithful `belt_path.js` semantics
   first (correctness), differential-tested, before any optimization (SPEC §12).
6. **Basic machine processing** — `item_processor.js` timings for
   cutter/rotator/stacker/painter/mixer using the shape ops already ported.
7. **Deterministic fixed-timestep loop** — derive tick rate + system ordering
   from `core.js`/`game_system_manager.js`.

### Known open questions / to investigate

- Exact simulation tick rate and system execution order (read `core.js`,
  `dynamic_tickrate.js`, `game_system_manager.js`).
- Packed/interned shape id for belt hot path (deferred to a perf pass; current
  `Shape` is already `Copy` + allocation-free, which satisfies the belt
  requirement for now).
- Save container/compression format details (`core/read_write_proxy.js`,
  `savegame_serializer.js`) — begin save round-trip tests early (SPEC §19).
