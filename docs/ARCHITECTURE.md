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
  platform dependencies; `unsafe` is forbidden. Contains the shape/color model
  today; will grow to world gen, chunks, entities, buildings, belts, processors,
  wires and the save pipeline. Deterministic and portable (native + WASM).
- *(planned)* `crates/render` — wgpu + WESL 2D renderer, consuming read-only
  views of simulation state.
- *(planned)* `crates/app` — the binary: window (winit), input, audio, and the
  loop wiring sim ↔ render ↔ UI.
- *(planned)* `crates/platform` / `crates/web` — platform services (storage,
  file dialogs) and WASM glue.

## Determinism model (SPEC §11, §13)

The simulation is authoritative, deterministic and fixed-timestep. Tick rate,
system ordering and numerical semantics are derived from upstream
(`src/js/game/core.js`, `game_system_manager.js`, `dynamic_tickrate.js`) — not
chosen freely. RNG and world generation reproduce upstream's JS numerics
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

## Differential oracle (SPEC §28)

`tools/oracle/` runs the **real upstream JavaScript** under Node via a loader
(`loader.mjs`) that stubs only the rendering/serialization imports the pure
logic never touches, and appends `.js` to upstream's bundler-style extensionless
imports. `gen_shape_fixture.mjs` emits a committed, seed-reproducible fixture
(`tests/fixtures/shape_oracle.json`) of input→expected pairs. Rust integration
tests replay those inputs and assert identical output. This keeps CI Rust-only
while the fixtures encode upstream truth; regenerate when the ported surface
grows or the upstream pin moves. Running JS here is a test oracle only — the
shipped game contains no JavaScript (SPEC §28).

## Save pipeline (planned, SPEC §19)

Internal optimized representations stay separate from the external
upstream-compatible save format. Current save version is **1010**; this CE fork
has no migration chain (older versions are refused in `savegame.js`), which
bounds scope — but unknown data is never silently discarded and imported
originals are never overwritten without intent.
