# ROADMAP

Living implementation plan and the **primary resume point** between sessions.
Update this at the end of every session. Phases follow `SPEC.md` §34.

## Current status — Phase 2, playable

Last updated: 2026-12-27. `cargo run --release -p shapez-app` opens a window
and plays the story mode: build, deliver, level up, buy upgrades, save and
continue. What upstream has that this build lacks is listed in `PARITY.md`.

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
  - **Verification:** `differential_world` replays **50 scenarios / 5,318
    ops** (2,005 placements, 536 removals, 1,493 inserts, 32,399 ticks)
    recorded from the **real upstream modules** running under Node, and
    compares every path (items, positions, spacing, length, compression,
    acceptor), every entity and storage after each op, plus 640 lower-layer
    probes and 601 chunks' contents. Floats compared exactly. All green;
    a 0.0001 change to the curved-belt length makes it fail.

### Done — Phase 1b (tick loop, ejectors, machines)

  - `time.rs`: `GameTime` + `DynamicTickrate` (`time.js`, `dynamic_tickrate.js`,
    `core.js`): logic budget, clamp to `deltaMs * max(3, 3*rate/60)`, fixed
    `deltaSeconds` steps. Upstream never changes the rate at runtime (that code
    is commented out), so neither do we. `World::advance(delta_ms)` runs as
    many ticks as upstream would for a frame of that length.
  - `world.rs::update_logic`: systems run in upstream's order (belt,
    undergroundBelt, miner, storage, itemProcessor, itemEjector — the ported
    subset of `game_system_manager.js`). Entity signals (added / destroyed /
    changed / manually placed) feed the ejector and tunnel stale areas, the
    miner chain recompute flag and tunnel smart placement.
  - `hub_goals.rs`: base speeds for belts, tunnels, miners and each processor
    type, with upgrade multipliers (`Improvements`). Belt speed is no longer
    faked anywhere.
  - `ejector.rs` (`systems/item_ejector.js`): slot caches, stale-area
    recompute, eject progress, hand-over to belts and to buildings
    (`tryPassOverItem`: processors, tunnels, storage).
  - `underground.rs` (`systems/underground_belt.js`): tier 1/2 senders and
    receivers, linking, tunnel travel time, backpressure, smart placement.
  - `miner.rs` (`systems/miner.js`, `systems/storage.js`): mining timing,
    chained miners and their overflow buffer, storage output.
  - `item_processor.rs` (`systems/item_processor.js`): cutter, quad cutter,
    rotators (CW/CCW/180), stacker, mixer, painters (single/double/quad),
    charges, bonus time, queued ejects.
  - Belts hand items into building acceptors (`BoundAcceptor::Building`),
    honouring the acceptor's filter first, like upstream.
  - **Verification:** `differential_world` replays the belt fixture (50
    scenarios / 5,318 ops) and the machine fixture (**57 scenarios / 10,181
    ops / 77,246 ticks**), both recorded from the real upstream game loop and
    all upstream systems running under Node. Every entity, path, ejector slot,
    tunnel buffer, miner chain buffer, processor charge and storage is compared
    after every op; all green. Mutation checks (e.g. painter speed, tunnel
    travel time, chain buffer size, ejector 0.63 factor, budget clamp, bonus
    time) each make it fail.

### Done — Phase 1c (balancer, trash, hub, goals, upgrades, statistics) (2026-12-05)

  - `building.rs`: balancer (default 2x1, merger, merger-inverse, splitter,
    splitter-inverse; codes 4, 5, 6, 47, 48), trash (20) and the 4x4 hub (26,
    not removable, not rotatable, 16 shape-only acceptors in upstream order).
  - `item_processor.rs`: `process_BALANCER` (round-robin preferred slot,
    untracked outputs), trash and hub charges (base speed 1e30, so bonus time
    accumulates exactly like upstream). Hub deliveries call
    `HubGoals::handle_definition_delivered`; miners and tracked processor
    outputs feed the `itemProduced` statistics.
  - `levels.rs`: the 26 story levels, the 28 rewards in upstream order, and the
    four upgrade trees (999 tiers each) generated by upstream's
    `findNiceIntegerValue` accumulation rules.
  - `hub_goals.rs`: `HubGoals` — level, gained rewards, stored shapes, upgrade
    levels, current goal, throughput goals, `onGoalCompleted`, freeplay goal
    generation (Alea seeded `seed/level`, random colour sets, layer count),
    `canUnlockUpgrade`/`tryUnlockUpgrade` (spends stored shapes, bumps the
    improvement multiplier).
  - `analytics.rs`: `ProductionAnalytics` — produced / stored / delivered
    histories, 100 slices of 10 s, `update()` after each frame's ticks.
  - `World::new_game` places the hub at (-2,-2) like `initNewGame`.
  - **Verification:** `differential_world` now also replays the hub fixture
    (**48 scenarios / 6,975 ops / 62,241 ticks**) from the real upstream
    `HubGoals`, `ProductionAnalytics`, `RegularGameMode` and hub, balancer and
    trash systems. Besides every entity and processor, it compares the goal,
    level, rewards, stored shapes, upgrade levels and improvements, and every
    non-empty statistics slice after every op. One scenario plays the whole
    story by delivery into freeplay (level 33); 30 fuzz scenarios mix building,
    deliveries, upgrade purchases and level jumps. `goal_tables_match_upstream`
    checks the level table, 292 sampled upgrade tiers and 1,970 freeplay goals
    (5 seeds, levels 27–420). Mutation checks (slice length, freeplay layer cap,
    hub base speed, balancer slot order) each make it fail.

- **Savegame dump (v1010)** — `crates/sim/src/save/`:
  - `World::to_dump` writes upstream's `SavegameSerializer` dump: the same
    keys in the same order, `round4Digits` on every float and vector, and the
    same omissions (components whose saved form is empty).
  - `World::from_dump` loads it in upstream's order (entity manager, time,
    camera, map, game mode, hub goals, entities, belt paths, then
    `postLoadHook`), with upstream's consequences: processors lose their
    charges, statistics restart, ejector caches rebuild, the time budget is
    empty, and floats come back rounded. Pinned shapes, waypoints, camera,
    mod data and upgrade levels from mods are kept and saved again.
  - It refuses what upstream refuses or would crash on, and broken states
    upstream would load anyway (overlaps, belts in no path or two, paths
    that don't connect, uids at or past `nextUid`, components a building
    lacks, bad items), with the place in the dump (`save_loader` tests).
  - `msgpack.rs`: `@msgpack/msgpack`'s encoding byte for byte; `value.rs`:
    JavaScript values with JavaScript's key order (integer keys first).
  - **Verification:** a new oracle (`gen_save_fixture.mjs`) saves and loads
    with upstream's real serializer: **27 games, 233 saves, 165 loads,
    5,822 ops, 38,784 ticks**. Every Rust dump equals upstream's exactly
    (keys, order, every number's bits); after every load the whole Rust
    state equals upstream's freshly loaded game, and play continues in step.
    The msgpack bytes of the 27 final dumps match an independent encoder
    (`gen_msgpack_interop.py`) byte for byte.

- **Savegame files** — `crates/save` (`shapez-save`):
  - `gzip(msgpack(data))` like upstream's storage (`read_write_proxy.js`,
    the compression workers): one gzip member, CRC and length checked, a
    256 MiB guard against decompression bombs.
  - Savegame files (`{dump, lastUpdate, version, mods}`) and the list
    (`savegames.bin`, version 1002, migrating 1000/1001), with upstream's
    version rules (newer refused; older refused, since CE can't upgrade
    either).
  - `SaveStore`: a folder laid out like CE's `saves/` (create, save, load,
    rename, delete, import, keep the 30 newest), every write atomic
    (temporary file, then rename). shapez.rs keeps its own folder;
    `upstream_saves_dir()` points at CE's for importing.
  - **Verification:** files written the way CE writes them (an independent
    msgpack encoder and the `CompressionStream("gzip")` web API, via
    `gen_savegame_files.py`) load and play; our files read back through
    `DecompressionStream("gzip")`, the API CE reads with.
  - **Saves remade (2026-12-07):** each game is now `savegame-{id}.shapez`,
    readable JSON with a line per building and per belt path
    (`save/text.rs`), listed in `savegames.json`. A damaged line costs only
    that line (`text::recover`); `World::from_dump_repairing`
    (`sim/save/repair.rs`) then fixes what the strict loader refuses (drops
    a bad building, reconnects the belts, resets a bad upgrade level, the
    camera, the clock...) and says what it changed; the game shows that in
    a dialog. Each save keeps the one before (`backups/{id}/previous.shapez`)
    and a snapshot at most every 15 minutes (the newest 5); a file that
    can't be read falls back to the newest backup that can; a file that
    needed repair is kept as it was. Writes run on a background thread and
    are waited for before reading and on quitting. CE's folders and `.bin`
    games still open (a game moves to the text format when next saved, its
    old file kept as `original.bin`), import takes `.bin` and `.shapez`,
    and Download still gives upstream's `.bin`, which CE imports.
    `shapez --repair FILE` repairs a file from the command line. Tests:
    `save_repair` (sim), `text` units and `files` (store).
  - **Saves packed (2026-12-30):** `.shapez` files are compressed blocks
    (`sim/save/compact.rs`, `save/packed.rs`), not text: a thousandth the
    size on regular factories, a pause of milliseconds, loads straight into
    the game. Older text files open and import; `shapez --text FILE` writes
    one. A file that lost a block loads its newest whole backup, or without
    one all but that block. The save before is copied to the backups, not
    moved, so there is a save in place at every moment (killed 150 times
    while saving non-stop, it always loaded its last save). Tests:
    `save_compact` and the world fixtures (sim), `packed` and `store` units,
    `files`. Figures in PERFORMANCE.md.
  - **Controllers (2026-12-07):** Xbox and PlayStation pads and the Steam
    Deck (through Steam Input), read with `gilrs`. Upstream has none, so
    `app/gamepad.rs` turns a pad into the keys and mouse the game already
    takes: every screen works, and the bindings follow the player's keys.
    The system cursor follows the pad's pointer; where it can't be moved
    (Wayland) the game draws one. Tests: `gamepad` units and the play test
    `a_controller_lays_belts_zooms_and_moves_the_map`.
  - **Less memory (2026-12-30):** map chunks allocate their tiles when built
    on, the sprite texture grows with use, tutorial animations keep only
    the pixels that change, and freed memory goes back to the system. A
    99,936-building factory takes 226 MB from 388 on a machine drawing in
    software, a new game 191 from 262; a browser page's memory a sixth to a
    half of what it was. Tests: `atlas_growth` (render), `map` and `image` units. Figures in
    PERFORMANCE.md.
  - **Browser build (2026-12-07):** `crates/web` and `tools/web/build.sh`
    build the game for `wasm32-unknown-unknown` with `wasm-bindgen`. The
    window code moved out of `main.rs` into `app/window.rs` so both share
    it; files go through `save/fs.rs` (std on a desktop, the page's
    `localStorage` in the browser, each file deflated); the clipboard,
    file picker, downloads, link opening and the puzzle API's requests
    have browser versions; the GPU starts asynchronously; sound starts at
    the first key or click. Played in Chromium since December 7 (WebGL 2
    and WebGPU); saves moved to IndexedDB then.
  - **Browser music and saving on close (2026-12-27):** the music streams
    from `music/` next to the page through an audio element; the effects,
    which never played in the browser (their loader needs a thread), are
    prepared between frames; the game saves when the tab is hidden and
    when the page goes (winit's `LoopExiting`/`Suspended` on `pagehide`),
    and database writes still running then are copied to `localStorage`
    and put back on the next visit. Tried in Chromium (Electron 37,
    software WebGL 2): before, no music, silent effects and nothing saved
    on hide, reload or close; after, all three rows of belts built in a
    test survive hide, reload and close.
  - **More machines (2026-12-27):** on Linux with no Vulkan driver the game
    couldn't start (wgpu's OpenGL backend needs the window's display
    connection, which the instance lacked); it now starts on OpenGL, tried
    under Mesa with the Vulkan driver hidden. `WGPU_BACKEND` and
    `WGPU_POWER_PREF` pick the driver; when one adapter's driver refuses a
    device the others are tried; a texture limit under the atlas's 4096 px
    is reported plainly. The browser module went from 30.9 to 17.6 MB
    (9.3 MB compressed, was 22.3) by fetching the tutorial animations and
    the buildings' pictures after the start (`FETCHED_ON_THE_WEB` in
    `render/build.rs`). Figures in PERFORMANCE.md.
  - **Start-up and the browser build (2026-12-30):** the module is 8.7 MB
    (3.4 compressed, was 9.4) and a first visit 8.4 MB (was 24.9); the
    menu shows in about half the time on the desktop and in a page. Safari's
    engine hung on the visit after a game (an open IndexedDB write kept
    with the put-away page): fixed, and looked at again in WebKitGTK,
    going back to the page included. Raced against Shapez.rust in
    PERFORMANCE.md: ahead on download, on starting and on opening large
    saves (read while the menu fades out), level on small ones, and behind
    in a page on ticks, save size and memory.

### Done — Phase 2 (renderer, HUD, window: playable) (2026-12-06)

- **Renderer** — `crates/render` (`shapez-render`): wgpu 31 + WESL, one
  instanced sprite batch over a mipmapped atlas; upstream's sprites and icons
  loaded from the submodule's `res/`; shapes drawn from the same paths as
  `internalGenerateShapeBuffer`; text in Barlow (upstream's GameFont) with
  canvas-style fake bold and a fallback font for "→"; the scene in
  `GameCore.draw`'s order, including the map overview.
- **App** — `crates/app` (`shapez-app`, binary `shapez`):
  - `input.rs`: upstream's default key bindings (`KEYMAPPINGS`).
  - `controls.rs`: `camera.js` — drag with inertia, wheel zoom to the
    cursor, WASD (shift faster), edge panning, animated zoom and centering
    at 240 steps per second.
  - `placer.rs`: `hud/parts/building_placer*.js` — selection, rotation
    (R, shift+R, arrows), variants (T), pipette (Q), drag placement with
    Bresenham, auto-orientation while dragging, direction lock (shift),
    right-click delete and drag delete, the placement preview with its
    acceptor/ejector arrows, upstream's "deselect after placing unless the
    building stays selected or shift is held".
  - `hud.rs`: toolbar (primary and secondary rows, locked cells, Tab
    cycling), game menu (shop and stats from level 3, the shop's badge and
    pulse, the save button's bounce), pinned shapes (goal, blueprint shape,
    pin/unpin from the shop), the shop (tiers, requirements, buy, pins), the
    level-complete screen (title, reward text and pictures, the button's
    1.5 s lock) and notifications — laid out from upstream's SCSS at its rem
    scale, with the same functions for drawing and hit testing.
  - `game.rs`: the frame loop (sim, camera, placer, HUD), autosave every
    120 s, saving and opening the newest savegame.
  - `main.rs`: a winit 0.30 window drawing through a wgpu surface; HiDPI,
    resize, focus loss (keys released), surface loss; saves on close.
- **Verification:**
  - `crates/app/tests/play.rs` plays through keys and mouse only: placing a
    line of belts by dragging, the toolbar (and a locked cell passing the
    click through), Escape, right-click delete, auto-orientation into a line,
    arrows and R, WASD and drag panning, the hub counting deliveries, buying
    an upgrade in the shop (F), the shop blocking the map, finishing a level
    (the button locked for 1.5 s, keys ignored), and the save button followed
    by reopening (entities, upgrades, pinned shapes, camera).
  - The HUD's rem scale is unit-tested against upstream's formula; Tab
    cycling and the level-complete screen have unit tests too.
  - `examples/hud_shot` renders the HUD, shop, level-complete screen and
    notifications offscreen; `tools/window/drive.sh` plays the real window
    under Xvfb with xdotool (place, delete, move, shop, zoom, close, reopen)
    and saves screenshots. Both were looked at; `tools/parity` now compares
    against upstream pixel for pixel (see below).

### Done — visual parity tooling (2026-12-06)

- `tools/parity/` compares the two games: with upstream's dev build running
  (its npm packages installed in the cloud, never shipped), it writes the
  same savegame for both games, screenshots upstream's Electron build frozen
  at load and `examples/parity_shot` offscreen, and diffs them per region.
  Fresh game: 67% of pixels differed at first, now 1.37%; demo factory
  2.70%.
- Fixed from the diffs: the vignette, the keybinding overlay, the
  interactive tutorial (panel, rich text, GIF, toolbar glow), the HUB
  marker list, miners showing their item on load (`stage5FirstUpdate`),
  DOM text at regular weight (`font-synthesis: none`), Skia's fake-bold
  outset and Chromium's text gamma.
- Left, and why: glyph edges (a different rasterizer), GIF frames and CSS
  animations (wall-clock time), the `backdrop-filter` blur, the tutorial's
  canvas overlays while a building is selected, marker editing.

### Next

1. **Missing HUD parts** — markers done (docs/PARITY.md, HUD: waypoints);
   F2/F3/F4 (hide the HUD, export the base, debug info) done, and every
   modifier and rotate key follows its binding; the shape viewer, the level 3/5 introductions, the miner highlight and the tutorial's map overlays done;
   the tutorial's canvas overlays. Every setting is now applied (docs/PARITY.md). Each gets a
   parity scene as it lands.
2. **Sound and music** — done: upstream's effects and themes, played where upstream plays them (docs/PARITY.md, Audio).
3. **Wires** — the simulation is ported and matches upstream (`wires_oracle`);
   the wires layer works in the app (E, its toolbar, drawing, the constant
   signal dialog, lever clicks, the wire info overlay and the layer peek).
4. **Languages** — done: every string comes from upstream's translations,
   the language chooser restarts into the language picked, and characters
   the game font lacks are drawn with system fonts, shaped, Arabic and
   Hebrew right to left (docs/PARITY.md, Localization).
5. **Belt hot-path optimization** — done (2026-12-07): faster than upstream
   on every benchmark size with the same state hashes (PERFORMANCE.md).
6. **Weak GPUs** — the menus' blurs fit a software renderer's frame now
   (December 27, second pass), and the map overview's pans nearly do
   (median 13.7 ms, a few frames of 240 over). Untried on real low-end
   GPUs, Windows, macOS and ARM, which this cloud machine can't run.
7. **Huge factories** — frames stay under budget at 100x100 (323,333
   buildings); an autosave there holds a frame about 8 ms on 4 cores
   (December 30), 15 ms in a browser page, which has no threads.
   A building takes about 800 bytes. Figures in PERFORMANCE.md.
   Drawing raced against the other Rust port (December 30,
   `tools/race/`); not yet on a real graphics card.
8. **The browser** — played in Chrome and WebKit (December 30); Firefox
   untried. Phones held upright cut the main menu off at the sides, as
   upstream's did; a touch layout would be a design change.

### Known open questions / to investigate

- Puzzle mode: the simulation (`sim/puzzle.rs`), the editor and play HUD
  (`app/puzzle_hud.rs`), the API client (`app/api.rs`) and the login and
  puzzle menu states (`app/puzzle_menu.rs`) are ported; the API is untested
  live (api.shapez.io is unreachable from the build machine). Not needed: the demo-end check (always false in this build, as upstream's
  standalone CE). Done since this list was written: the acceptors'
  consumption animations, ejector `lastItem`, the pause menu, the chunk
  aggregates of the map overview. Render bookkeeping with no visible
  effect (patch draw lists, `worldBounds`) is left out.
- The world oracle now runs the real `GameTime`, `DynamicTickrate` and every
  upstream game system. What is still stubbed: `GameRoot` is a plain object,
  `core.js`'s `updateLogic` is reproduced (same order, same calls), the
  `HubGoals` constructor is bypassed for the belt and machine fixtures (upgrade
  levels set directly; the hub fixture uses the real constructor), and
  settings use their defaults. Upstream's `debug_checkIntegrity` runs after
  each op (0 reports, asserted by the test) rather than live, because it trips
  on transient mid-operation states.
- The worldgen oracle (`gen_worldgen_fixture.mjs`) is hand-transcribed, unlike
  the world oracle which loads real upstream modules — consider moving it onto
  `world_harness.mjs`.

- Packed/interned shape id for belt hot path (deferred to a perf pass; current
  `Shape` is already `Copy` + allocation-free, which satisfies the belt
  requirement for now).
- Save container/c