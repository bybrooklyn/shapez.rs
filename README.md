# shapez.rs

A port of [shapez Community Edition](https://github.com/tobspr-games/shapez-community-edition)
(originally [shapez.io](https://github.com/tobspr-games/shapez.io) by tobspr
Games) from JavaScript and Electron to Rust. It draws with wgpu and WESL
shaders and runs on the desktop and in the browser. It aims to play, look and
sound the same as CE, and to open CE's saves.

## Status

The story mode is playable, with CE's menus, savegame list, settings,
keybindings, statistics, shop, tutorial, wires, sound and music. The Puzzle
DLC's modes are in, and its online puzzles come from CE's puzzle server,
though that hasn't been tried against the live server yet.

The simulation and save format are checked against CE's own JavaScript (see
Tests below). Anything that still differs from CE is listed in
[docs/PARITY.md](docs/PARITY.md). Speed and memory numbers are in
[docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Saves

shapez.rs reads and writes CE's save version 1010. Its own games are stored
as `savegame-{id}.shapez` in `~/.config/shapez.rs/saves` on Linux, with
backups: compressed files (3 to 400 kB for the biggest factories tried), in
blocks that each carry a checksum. Files from before December 30, 2026 were
readable text; they still open, and `--text` (below) writes any save that
way, which the game imports. CE's `.bin` saves open, import and export.

## Building

```sh
# play (opens the newest save, or a new game; --new starts a fresh one)
cargo run --release -p shapez-app

# simulation benchmark without a window
cargo run --release -p shapez-app -- --bench 30

# repair a damaged save (writes NAME-repaired.shapez next to it)
cargo run --release -p shapez-app -- --repair path/to/savegame.shapez

# write a save out as readable text (NAME-text.shapez next to it)
cargo run --release -p shapez-app -- --text path/to/savegame.shapez
```

On Linux, controller support needs libudev's headers to build
(`libudev-dev` on Debian and Ubuntu, `systemd-devel` on Fedora). The game's
pictures, sounds and translations live in `crates/render/assets` (copied
from CE) and are built into `target/release/shapez`, so that one file runs
from anywhere.

The music is in the repository too (`crates/render/assets/res_raw/sounds/music`,
116 MB, the same quality CE's desktop build ships) but isn't built into the
program, which would make it four times bigger. Run from the checkout and it
plays; if you move the program elsewhere, put those files in a `music`
folder next to it.

It draws with Vulkan, Direct3D 12, Metal or OpenGL, whichever the machine
has, and falls back to a software renderer (slow, but it runs) when there's
no GPU driver. If the chosen driver misbehaves, `WGPU_BACKEND=gl` (or
`vulkan`, `dx12`, `metal`) picks another, and `WGPU_POWER_PREF=low` the
integrated GPU on a laptop with two.

## Browser

```sh
rustup target add wasm32-unknown-unknown
tools/web/build.sh
```

The script tells you which `wasm-bindgen-cli` version to install if you
don't have it, and needs Python 3. It builds with the `browser` profile
(`Cargo.toml`), which keeps the module small, into `target/web`; serve that folder over HTTP and
open it. It uses WebGPU where the browser has it and WebGL 2 otherwise.
Saves and settings go in the page's IndexedDB, and saves from older builds
that used `localStorage` are moved over on first start. Sound starts after
the first key press or click, since browsers block it before that. The
music is copied next to the page (`target/web/music`, 116 MB) and streamed
by the browser's own audio player, so it isn't built into the module.

The game saves itself when the tab is hidden, closed or reloaded. A browser
may cut off a save that is still being written as the page closes, so
whatever hasn't finished is also copied into `localStorage` at that moment
and put back on the next visit.

Only what the first screen needs is in the module: 8.7 MB, 3.4 MB
compressed. The menu's video, the sound effects, the other languages, the
tutorial animations and the buildings' pictures are copied next to the page
(`target/web/res`) and fetched once the game has started, so a first visit
downloads about 8.4 MB in all before any music.

It has been played in Chrome 161 on both WebGPU and WebGL 2 and in
WebKitGTK 2.52 (Safari's engine, WebGL 2): level 1 played through to
level 2, belts, saving on hide, reload and close, resizing, music, sound
effects, WASD and the wheel (December 28; starting, belts, sound, saving
and coming back again on December 30). Touch was tried in Chrome on a
landscape window at 2x: taps press buttons, a finger lays belts or pans,
and two pinch to zoom. Firefox hasn't been tried. A browser with neither
WebGPU nor WebGL 2 gets a page saying so and what to try.

A page can't use the computer's fonts, so Russian, Greek, Arabic, Hebrew,
Chinese, Japanese and Korean text is drawn with cut-down Noto fonts: the
small ones are in the module, and the Chinese, Japanese and Korean ones
(about 630 kB each, in `target/web/fonts`) are fetched only when a text
needs one.

Hosting it takes only static files (about 150 MB with the music; the
largest is 79 MB). Serve `.wasm` as `application/wasm` (otherwise it still
loads, a little slower) and compress it (gzip: 8.7 MB to
3.4 MB). WebGPU needs HTTPS (or localhost); over plain HTTP the game uses
WebGL 2. No special headers are needed, and the paths are relative, so it
works from any folder of a site.

The page can also run the headless benchmark: in the browser's console,
`(await import("./shapez_web.js")).bench(30, 3000)` builds the factory,
times the ticks and a save's work, and prints the same state hash as
`shapez --bench 30 3000`.

`.github/workflows/pages.yml` publishes this build on GitHub Pages. It only
runs when started by hand from the Actions tab, after Pages' source is set
to GitHub Actions in the repository settings.

## Controllers

Xbox, PlayStation and Steam Deck controls work. The left stick moves the map
and the right stick moves the pointer. A clicks (hold it to lay belts), B
deletes or stops placing, X rotates, Y picks the building under the pointer,
the triggers zoom, the bumpers cycle buildings and variants, and Start
pauses. The full list is at the top of `crates/app/src/gamepad.rs`.

## Tests

```sh
cargo test
```

Most of the suite compares the Rust code with fixtures recorded from CE's
JavaScript, in `tests/fixtures`: shapes, the random number generator, world
generation, belts, machines, the hub, blueprints, wires, unlocks, saves,
settings and translations. The tests don't need CE's code. Recording a
fixture again does, along with Node:

```sh
git submodule update --init
node --import ./tools/oracle/register.mjs tools/oracle/gen_shape_fixture.mjs
```

## Layout

```
crates/sim/     the simulation and data model, no GPU or platform code
crates/save/    save files and the save folder
crates/render/  the wgpu renderer and shaders
crates/app/     the game itself (binary `shapez`)
crates/web/     the browser build
upstream/       CE, pinned as a submodule (only for recording fixtures)
tools/oracle/   runs CE's code in Node to record test fixtures
tests/fixtures/ the recorded fixtures
docs/           spec, roadmap, parity list, architecture, performance, licenses
```

## License

GPL-3.0-or-later. See [LICENSE](LICENSE), and
[docs/LICENSES.md](docs/LICENSES.md) for the assets.
