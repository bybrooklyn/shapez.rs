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

- **Sprites, icons and UI pictures** — upstream's `res/` (GPL-3.0, part of
  shapez CE). The game loads them at run time from the submodule (or
  `$SHAPEZ_UPSTREAM`); none are copied into this repository.
- **Barlow Regular** (`crates/render/assets/fonts/Barlow-Regular.ttf`) —
  upstream's `GameFont.woff2`, converted to TTF. SIL Open Font License 1.1,
  © The Barlow Project Authors.
- **Shapez Arrows** (`crates/render/assets/fonts/ShapezArrows.ttf`) — the
  arrow and key-symbol glyphs of DejaVu Sans that Barlow lacks (built by
  `tools/fonts/make_fallback.py`), subset and renamed as the Bitstream Vera
  license asks for modified fonts. Bitstream Vera license (© 2003 Bitstream,
  Inc.; DejaVu changes public domain; Arev glyphs © 2006 Tavmjong Bah); the
  full license text is kept in the font's name table.
- Music, sounds and translations: not used yet.

## Rust dependencies

Runtime dependencies must be GPL-3.0-compatible. A `cargo-deny`/`cargo-about`
license audit will run in CI (SPEC §30).

Current dependencies (all permissive and GPL-3.0-compatible):

- `crates/sim`: none.
- `crates/save`: `miniz_oxide` (MIT/Zlib/Apache-2.0).
- `crates/render`: `wgpu` (MIT/Apache-2.0), `bytemuck` (Zlib/MIT/Apache-2.0),
  `png` (MIT/Apache-2.0), `gif` and its `weezl` (MIT/Apache-2.0), `tiny-skia` (BSD-3-Clause), `fontdue`
  (MIT/Apache-2.0/Zlib), `ttf-parser` (MIT/Apache-2.0), `zune-jpeg`
  (MIT/Apache-2.0/Zlib), `resvg` (Apache-2.0/MIT), `fontdb` (MIT),
  `rustybuzz` (MIT), `unicode-bidi` (MIT/Apache-2.0), `pollster`
  (Apache-2.0/MIT); build-time `wesl` (MIT/Apache-2.0). The system fonts
  used for other scripts are read from the user's machine, not shipped.
- `crates/app`: `winit` (Apache-2.0), `indexmap` (Apache-2.0/MIT), `arboard`
  (MIT/Apache-2.0), `rodio` (MIT/Apache-2.0), `sys-locale` (MIT/Apache-2.0),
  plus `wgpu`, `pollster` and `tiny-skia` above.
- Dev-only: `serde_json` (MIT/Apache-2.0) — used by the differential tests to
  read oracle fixtures; not linked into any shipped artifact.

## Development tools (not shipped)

`tools/parity/` compares screenshots with upstream's own build. It runs
upstream's npm toolchain (its `package.json`, GPL-3.0 game and assorted
permissive build tools) and its Electron shell (MIT), driven by Playwright
(Apache-2.0); `compare.py` uses numpy (BSD-3-Clause) and Pillow (MIT-CMU).
`tools/fonts/make_fallback.py` uses fontTools (MIT). None of these are
dependencies of the game.
