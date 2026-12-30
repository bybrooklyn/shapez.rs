# ARCHITECTURE

How shapez.rs is structured and how it maps onto upstream. Expands as subsystems
land; see `PARITY.md` for per-feature status.

## Principle

A minimal, specialized application — not a generic engine (SPEC §8). Hard
separation between authoritative **simulation state**, **rendering state**, **UI
state**, **input/commands**, **persistent state** and **platform services**. The
simulation runs with no renderer, audio, window or browser. Headless simulation
is first-class and is where most differential testing happens.

## Crates

- **`crates/sim`** — the simulation core and data model. No GPU/audio/windowing/
  platform dependencies; `unsafe` is forbidden. Contains shapes/colors, RNG,
  world gen, map/chunks, entities, placement, belts, tunnels, miners,
  processors, the hub, goals, upgrades, statistics and the savegame dump
  (`save/`) today; will grow to wires. Deterministic and portable (native +
  WASM).
- **`crates/save`** — savegame files: gzip, the savegame list and a savegame
  folder with atomic writes. Depends on `sim` and `miniz_oxide` only.
- **`crates/render`** — wgpu + WESL 2D renderer, reading the simulation
  without changing it. A `Canvas` collects sprites (world or screen space)
  into a `DrawList`; `SpriteRenderer` draws a list in one instanced batch
  from one atlas. `Scene` draws the world in `GameCore.draw`'s order. Also
  shapes, text, number formatting and the UI strings.
- **`crates/app`** — the game around them. Input is library-independent
  (`input::Key`, `MouseButton`), so `Game` is driven the same way by the
  window (`main.rs`, winit) and by tests (`tests/play.rs`). Per frame:
  `Game::frame(dt)` advances the world, the camera (`controls.rs`), the
  placer (`placer.rs`) and the HUD (`hud.rs`), and autosaves; `Game::draw()`
  builds the draw list (scene, placement preview, HUD). Events go HUD first
  (a press on the HUD is consumed, as upstream's `ClickDetector`), then the
  placer, then the camera, matching upstream's input order. The HUD lays
  itself out from upstream's SCSS numbers at upstream's rem scale and uses
  the same layout for drawing and hit testing.
- *(planned)* `crates/platform` / `crates/web` — platform services (storage,
  file dialogs) and WASM glue.

## Determinism model (SPEC §11, §13)

The simulation is authoritative, deterministic and fixed-timestep. Tick rate,
system ordering and numerical semantics are derived from upstream
(`src/js/game/core.js`, `game_system_manager.js`, `dynamic_tickrate.js`) — not
chosen freely. This is implemented in `sim/time.rs` and
`World::advance`/`update_logic`: each frame's milliseconds go into a logic
budget (clamped to `deltaMs * max(3, 3*rate/60)`), and every whole `deltaMs`
in it runs one tick of the systems in upstream's order. The default rate is
60 Hz. RNG and world generation reproduce upstream's JS numerics
exactly (never Rust's default RNG). Parallelism (native) must not change
outcomes: order-sensitive mutations are applied in a stable order; core count is
invisible to results. This is enforced by thread-count-independence tests.

## Shape model (implemented)

`sim/shape.rs`. A `Shape` is `Copy` and allocation-free: a fixed `[Layer; 4]`
(each `Layer = [Option<Part>; 4]`, quadrants ordered TR, BR, BL, TL) plus a
layer count. This satisfies the "no heap object per shape on a conveyor"
requirement (SPEC §10) without yet needing a packed integer id; a packed/interned
representation is a later perf option, gated on measurement. The canonical
identity at all compatibility boundaries (saves, blueprints, HUB goals) is the
upstream **short key** string, produced bit-identically by `to_short_key()`.

Colors (`sim/color.rs`) are the upstream additive RGB bitfield (red=001,
green=010, blue=100), so mixing is a bitwise OR.

## World, entities and belts (implemented)

`sim/world.rs` owns `BaseMap` (chunks in insertion order plus a coordinate
index), `EntityManager` and `BeltSystem`. Entities are plain structs with one
`Option` per component (static map entity, belt, acceptor, ejector, storage)
in a `BTreeMap` keyed by uid, so iteration order matches upstream's insertion
order of increasing uids. This is the simplest faithful layout; switching to
specialized arrays is a later perf decision, made by measurement.

Belt paths live in a generational slab (`PathId { index, generation }`) plus an
`order` list that mirrors upstream's `beltPaths` array, including its
swap-remove on delete, so update order is identical. A stale `PathId` can never
alias a new path. Each path's bound acceptor is computed once, like upstream
(`BoundAcceptor::{Belt, Building}`; a building target checks the acceptor filter, then `World::pass_over_to_building`); a belt target resolves its current path
when items are handed over. Placement and deletion go through
`World::register_entity` / `on_entity_destroyed`, which dispatch in upstream's
signal order (belt system first, then surrounding re-placement).

## Differential oracle (SPEC §28)

`tools/oracle/` runs the **real upstream JavaScript** under Node via a loader
(`loader.mjs`) that stubs only the rendering/serialization imports the pure
logic never touches, and appends `.js` to upstream's bundler-style extensionless
imports. `gen_shape_fixture.mjs` emits a committed, seed-reproducible fixture
(`tests/fixtures/shape_oracle.json`) of input→expected pairs. Rust integration
tests replay those inputs and assert identical output. This keeps CI Rust-only
while the fixtures encode upstream truth; regenerate when the ported surface
grows or the upstream pin moves.

For whole-world behaviour, `world_loader.mjs` + `world_register.mjs` load the
real upstream `.js`/`.ts` modules (map, chunks, entity manager, logic, belt
system, buildings) and stub only render, audio, i18n, serialization and wire
modules. `world_harness.mjs` builds a `GameRoot` (a plain object) with the real
`GameTime`, `DynamicTickrate` and every upstream game system, and reproduces
`core.js`'s `updateLogic`. The belt and machine fixtures bypass the `HubGoals`
constructor (upgrade levels are set directly); with `goals: true` the harness
builds the real `HubGoals`, `ProductionAnalytics` and hub, borrowing the level
and upgrade tables from `RegularGameMode`, and the HUD part modules are
replaced by empty class stubs. `gen_belt_fixture.mjs`, `gen_machine_fixture.mjs`
and `gen_hub_fixture.mjs`
script and fuzz place/remove/insert/frame ops and record the state changes
after each; `differential_world` replays them in Rust and compares everything. Run it with:

    SHAPEZ_UPSTREAM=/path/to/upstream-checkout node --experimental-transform-types \
      --no-warnings --import ./tools/oracle/world_register.mjs \
      tools/oracle/gen_belt_fixture.mjs   # or gen_machine_fixture.mjs

(The upstream checkout must be at the pinned commit; the submodule works if
it is checked out.) Running JS here is a test oracle only — the
shipped game contains no JavaScript (SPEC §28).

## Save pipeline (SPEC §19)

Internal optimized representations stay separate from the external
upstream-compatible save format. Current save version is **1010**; this CE fork
has no migration chain (older versions are refused in `savegame.js`), which
bounds scope — but unknown data is never silently discarded and imported
originals are never overwritten without intent.

    World ──to_dump──▶ save::Value ──msgpack::encode──▶ bytes ──gzip──▶ savegame-<id>.bin
    World ◀─from_dump── save::Value ◀─msgpack::decode── bytes ◀─gunzip── (shapez-save)

    World ──snapshot──▶ save::compact::Snapshot ──packed::Packer──▶ savegame-<id>.shapez
    World ◀─from_snapshot── Snapshot ◀─packed::read── (or Snapshot::to_dump ──▶ save::Value)

- shapez.rs's own files skip the dump: a `Snapshot` is the same game as
  columns of bytes in blocks of a few thousand buildings, made in the frame
  that saves; the writer thread (or, in a page, a little of each frame)
  compresses the blocks. `World::from_snapshot` gives the game
  `World::from_dump` would, and leaves anything `from_dump` refuses to it,
  so there is one set of rules and one place that explains and repairs.
- `save::Value` is a JavaScript value (an object keeps JavaScript's key
  order: integer keys first, then insertion order), so a dump and its
  msgpack bytes come out exactly as upstream's.
- `World::to_dump` is `SavegameSerializer.generateDumpFromGameRoot`;
  `World::from_dump` is `SavegameSerializer.deserialize` + `postLoadHook`,
  stricter than upstream about broken data (see the module docs).
- What the simulation doesn't use (camera, waypoints, pinned shapes, real
  time, mod data, upgrade levels from mods) travels in `SaveExtras` and is
  written back unchanged.
- `shapez-save` adds the file container and `savegames.bin`. shapez.rs keeps
  its own folder (`default_saves_dir`), never CE's; games from CE come in by
  `SaveStore::import`, which copies them.
