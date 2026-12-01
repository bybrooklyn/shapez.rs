# LICENSES

## Project

shapez.rs is licensed under **GPL-3.0-or-later** (`LICENSE`, copied from
upstream). It is an independent downstream source port of shapez Community
Edition and retains upstream's license and attribution.

## Upstream

- **shapez Community Edition** — GPL-3.0. Source:
  https://github.com/tobspr-games/shapez-community-edition, pinned at
  `fb1717a6878466b7864dbf64934cf9200a6a06da` (submodule
  `upstream/shapez-community-edition/`). Original: shapez.io by tobspr Games.
  Copyright and contributor attribution are preserved via the retained submodule
  (its `LICENSE` and full git history).

## Assets

An asset-license inventory (sprites, icons, fonts, music, SFX, translations)
will be maintained here as assets are imported through the pipeline (SPEC §22,
§32). Separately licensed fonts/music/art will be itemized with their terms
before redistribution. **Status: not yet started** — no assets have been
imported into the Rust build.

## Rust dependencies

Runtime dependencies must be GPL-3.0-compatible. A `cargo-deny`/`cargo-about`
license audit will run in CI (SPEC §30).

Current dependencies:

- Runtime: *(none yet)* — `crates/sim` has no runtime dependencies.
- Dev-only: `serde_json` (MIT/Apache-2.0) — used by the differential test to
  read oracle fixtures; not linked into any shipped artifact.
