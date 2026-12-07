# shapez.rs

A faithful, GPL-3.0 **Rust source port of
[shapez Community Edition](https://github.com/tobspr-games/shapez-community-edition)**
(originally [shapez.io](https://github.com/tobspr-games/shapez.io) by tobspr
Games).

This project replaces shapez's JavaScript/TypeScript/Electron/HTML runtime with
a predominantly Rust implementation — a custom wgpu renderer, WESL shaders and a
minimal game-specific runtime — while preserving the original game's identity,
mechanics, progression, appearance, audio, terminology and controls. It is a
port, **not** a new or "inspired" factory game.

> **Status: early development (Phase 2), playable.** The simulation (shapes,
> world generation, belts, tunnels, miners, every processor, balancers, trash,
> the hub, goals, upgrades and statistics) and savegames are verified against
> the real upstream game. A window plays the story mode with the in-game HUD
> (toolbar, goal, shop, level-complete screen); menus, statistics, settings,
> sound and wires are not built yet. See [`docs/ROADMAP.md`](docs/ROADMAP.md)
> and [`docs/PARITY.md`](docs/PARITY.md).

## Goals

- Near-perfect behavioral and visual parity with upstream.
- Compatibility with existing unmodded shapez save files (version 1010).
  shapez.rs keeps its own games as readable text (`savegame-{id}.shapez` in
  `~/.config/shapez.rs/saves` on Linux), with backups and repair; CE's
  `.bin` files open, import and export as before.
- Full base game + Puzzle DLC (subject to asset/service access).
- Native desktop (Windows/Linux/macOS), browser via WebAssembly, and mobile
  where practical — one shared Rust codebase.
- Extremely fast, deterministic simulation; small, self-contained binaries with
  embedded assets.
- No JavaScript game runtime, no Electron, no embedded browser, no
  general-purpose game engine.

## Repository layout

```
crates/sim/     headless, deterministic simulation + data model (no GPU/platform deps)
crates/save/    savegame files and the savegame folder
crates/render/  wgpu + WESL renderer
crates/app/     the game: input, camera, placement, HUD, window (binary `shapez`)
upstream/       pinned shapez-community-edition submodule (the behavioral spec)
tools/oracle/   Node harness that runs real upstream logic to generate test fixtures
tests/fixtures/ committed differential-test fixtures (upstream ground truth)
docs/           SPEC (charter), ROADMAP, PARITY, ARCHITECTURE, PERFORMANCE, LICENSES
```

## Building and testing

```sh
# Clone with the pinned upstream submodule
git clone --recurse-submodules <repo-url>
# or, in an existing clone:
git submodule update --init

# Play (opens the newest savegame, or starts a new game; --new for a fresh one)
# On Linux, controllers need libudev's headers to build (Debian/Ubuntu:
# sudo apt install libudev-dev; Fedora: systemd-devel).
cargo run --release -p shapez-app
# The pictures are built into target/release/shapez, so that one file runs
# from anywhere; the submodule is only needed to build it.

# Benchmark the simulation without a window (see docs/PERFORMANCE.md)
cargo run --release -p shapez-app -- --bench 30

# Repair a damaged savegame file (writes NAME-repaired.shapez next to it)
cargo run --release -p shapez-app -- --repair path/to/savegame.shapez

# Build the browser version into target/web, then serve that folder over
# HTTP and open it (see "In the browser" below)
tools/web/build.sh

# Run the test suite (unit + differential parity tests + scripted play)
cargo test

# Regenerate the shape differential fixture from upstream (needs Node + submodule)
node --import ./tools/oracle/register.mjs tools/oracle/gen_shape_fixture.mjs
```

A controller works too (Xbox, PlayStation, or a Steam Deck's own controls):
the left stick moves the map, the right stick the pointer, A clicks (hold to
lay belts), B deletes or stops placing, the triggers zoom, X rotates, Y picks
the building under the pointer, the bumpers go through the buildings and
their variants, and Start pauses. The full list is at the top of
`crates/app/src/gamepad.rs`.

In the browser: `tools/web/build.sh` builds the same game as a WebAssembly
module (it needs `rustup target add wasm32-unknown-unknown` and the
`wasm-bindgen-cli` version the script names). It draws with WebGPU, or WebGL 2
where a browser has no WebGPU; savegames and settings are kept in the page's
`localStorage`; sound starts at the first key, click or touch (browsers allow
no sound before one); importing opens the browser's file picker, and exports
and screenshots download. Music from the game folder isn't there in the
browser yet. It has been built but not yet tried in a browser.

The differential suite checks the Rust code against fixtures recorded from the
real upstream JavaScript: 43,011 shape cases, 20,000 RNG draws, 110,080
generated tiles, and 155 whole-