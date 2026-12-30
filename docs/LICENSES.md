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
  (its `LICENSE` and full git history). The submodule is only needed to
  record test fixtures; building and playing use the copies below.

## Assets

- **Sprites, UI pictures, sound effects and translations** — copied from
  upstream at the pinned commit into `crates/render/assets/` (`res/`,
  `res_raw/sprites`, `res_raw/sounds/sfx`, `translations/`, same paths as in
  CE) and built into the binary. They are part of shapez CE and under its
  GPL-3.0; CE gives them no separate terms. Only the files the game loads
  are copied (the PNG, GIF and SVG pictures, the WAV effects and the YAML
  strings), about 21 MB. `crates/render/res/sprites.pack` is the same
  sprites cropped, scaled and packed into one WebP
  (`tools/assets/sprites.sh`). The browser build leaves most of them out
  of its module and serves them as files next to the page.
- **The browser tab's icon** (`tools/web/favicon.png`) — upstream's
  `electron/favicon.png`, the game's icon, under the same GPL-3.0.
- **Music** (`crates/render/assets/res_raw/sounds/music`, 116 MB) — by
  Peppsen for tobspr Games, committed to the GPL-3.0 repository by tobspr
  himself (2020 to 2021) and shipped by CE, with no separate terms in either
  repository. Kept as CE's desktop build ships it: MP3 at 256 kbps stereo,
  44.1 kHz. `theme-full.mp3` is CE's file unchanged; `puzzle-full.mp3`
  (from a 320 kbps original) and `menu.mp3` (from `menu.wav`) are encoded
  with CE's own settings, without the volume CE bakes in (the game applies
  it). Read from disk, not built into the program.
- **Barlow Regular** (`crates/render/assets/fonts/Barlow-Regular.ttf`) —
  upstream's `GameFont.woff2`, converted to TTF. SIL Open Font License 1.1,
  © The Barlow Project Authors.
- **The browser's fallback fonts** (`crates/render/assets/fonts/fallback/`)
  — Google's Noto Sans, Noto Sans Arabic, Noto Sans Hebrew, Noto Sans Math
  (© 2010-2012 Google) and Noto Sans CJK JP, KR, SC and TC (© 2014-2021
  Adobe, Reserved Font Name "Source"), cut down by
  `tools/web/subset_fonts.py` to the characters the translations use. SIL
  Open Font License 1.1, its text in `OFL.txt` beside them (also copied next
  to the page). Only the browser build uses them; the desktop draws those
  characters with the computer's own fonts, as a browser does.
- **Shapez Arrows** (`crates/render/assets/fonts/ShapezArrows.ttf`) — the
  arrow and key-symbol glyphs of DejaVu Sans that Barlow lacks (built by
  `tools/fonts/make_fallback.py`), subset and renamed as the Bitstream Vera
  license asks for modified fonts. Bitstream Vera license (© 2003 Bitstream,
  Inc.; DejaVu changes public domain; Arev glyphs © 2006 Tavmjong Bah); the
  full license text is kept in the font's name table.

## Rust dependencies

Runtime dependencies must be GPL-3.0-compatible. A `cargo-deny`/`cargo-about`
license audit will run in CI (SPEC §30).

Current dependencies (all permissive and GPL-3.0-compatible):

- `crates/sim`: none.
- `crates/save`: `miniz_oxide` (MIT/Zlib/Apache-2.0), `web-time`
  (MIT/Apache-2.0); in the browser build `web-sys` and `js-sys`
  (MIT/Apache-2.0).
- `crates/render`: `wgpu` (MIT/Apache-2.0), `bytemuck` (Zlib/MIT/Apache-2.0),
  `png` (MIT/Apache-2.0), `gif` and its `weezl` (MIT/Apache-2.0), `tiny-skia` (BSD-3-Clause), `fontdue`
  (MIT/Apache-2.0/Zlib), `ttf-parser` (MIT/Apache-2.0), `zune-jpeg`
  (MIT/Apache-2.0/Zlib), `resvg` (Apache-2.0/MIT), `fontdb` (MIT),
  `rustybuzz` (MIT), `unicode-bidi` (MIT/Apache-2.0), `pollster`
  (Apache-2.0/MIT); build-time `wesl` (MIT/Apache-2.0). The system fonts
  used for other scripts are read from the user's machine, not shipped.
- `crates/app`: `winit` (Apache-2.0), `indexmap` (Apache-2.0/MIT), `arboard`
  (MIT/Apache-2.0), `rodio` (MIT/Apache-2.0), `sys-locale` (MIT/Apache-2.0),
  `rfd` (MIT; the import and download file dialogs), `gilrs` (Apache-2.0/MIT;
  controllers, with the SDL_GameControllerDB list it ships, zlib), `ureq`
  (MIT/Apache-2.0; the puzzle API) with `rustls` (Apache-2.0/ISC/MIT),
  its crypto `aws-lc-rs` and `aws-lc-sys` (ISC, Apache-2.0, MIT and
  BSD-3-Clause; this said `ring` before, which isn't used) and
  `webpki-roots` (CDLA-Permissive-2.0, Mozilla's CA list), plus `wgpu`, `pollster`
  and `tiny-skia` above; `web-time` (MIT/Apache-2.0). The browser build
  (`crates/web`) leaves out `arboard`, `rfd`, `ureq` and `pollster` and adds
  `wasm-bindgen`, `wasm-bindgen-futures`, `web-sys` and `js-sys`
  (MIT/Apache-2.0). `crates/app/src/changelog_data.rs` is upstream's
  `src/js/changelog.js` as data (GPL-3.0, generated by
  `tools/assets/changelog.mjs`). `crates/app/src/api.rs` sends upstream's
  public puzzle API key, as `src/js/platform/api.js` does.
- Dev-only: `serde_json` (MIT/Apache-2.0) — used by the differential tests to
  read oracle fixtures; not linked into any shipped artifact.

## Development tools (not shipped)

`tools/parity/` compares screenshots with upstream's own build. It runs
upstream's npm toolchain (its `package.json`, GPL-3.0 game and assorted
permissive build tools) and its Electron shell (MIT), driven by Playwright
(Apache-2.0); `compare.py` uses numpy (BSD-3-Clause) and Pillow (MIT-CMU).
`tools/fonts/make_fallback.py` uses fontTools (MIT). None of these are
dependencies of the game.
