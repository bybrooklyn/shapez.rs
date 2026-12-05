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

> **Status: early development (Phase 1).** The headless simulation (shapes,
> world generation, belts, tunnels, miners, every processor, balancers, trash,
> the hub, goals, upgrades and statistics) is verified against the real
> upstream game loop; saves, rendering and UI are not built yet. See [`docs/ROADMAP.md`](docs/ROADMAP.md)
> and [`docs/PARITY.md`](docs/PARITY.md).

## Goals

- Near-perfect behavioral and visual parity with upstream.
- Compatibility with existing unmodded shapez save files (version 1010).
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

# Run the test suite (unit + differential parity tests)
cargo test

# Regenerate the shape differential fixture from upstream (needs Node + submodule)
node --import ./tools/oracle/register.mjs tools/oracle/gen_shape_fixture.mjs
```

The differential suite checks the Rust code against fixtures recorded from the
real upstream JavaScript: 43,011 shape cases, 20,000 RNG draws, 110,080
generated tiles, and 155 whole-world scenarios (22,474 ops) covering belts,
machines, the hub and progression, compared exactly after every op.

## License

GPL-3.0-or-later. See [`LICENSE`](LICENSE) and [`docs/LICENSES.md`](docs/LICENSES.md).
This is an independent downstream source port; upstream copyright and
attribution are preserved via the retained submodule and its history.
