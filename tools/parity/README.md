# Visual parity with upstream

These scripts put shapez.rs and upstream shapez CE side by side on the same
savegame and diff the two screenshots, so drawing differences show up as
numbers and a heat map instead of guesses.

- `crates/app/examples/parity_shot.rs` writes a scene as a savegame in
  upstream's format and renders it offscreen the way the game draws it.
- `upstream_shot.mjs` loads that savegame in upstream's own desktop build
  (Electron, driven by Playwright), freezes it the moment it loads (no
  simulation ticks, the clock held), and takes a 1280x720 screenshot at
  device pixel ratio 1. Given a CSS selector it also prints the boxes, text
  and computed styles of the matching HUD elements, which is how HUD parts
  here are laid out from upstream's real CSS rather than by eye.
- `compare.py` counts the pixels that differ by more than 8/255 (two
  anti-aliasers never agree exactly), per region, and writes
  `diff-side.png`: upstream, ours, and the difference.
- `run.sh` does all three for each scene.

## Building upstream

Upstream's build tools are only needed on the machine that runs the
comparison, never for playing shapez.rs. In a checkout of shapez CE at the
submodule's commit:

```
npm ci                                   # needs Java for the atlas packer
npx gulp --cwd gulp serve.standalone     # dev build, served on :3005; keep running
(cd electron && npm ci && npx tsc)       # the desktop shell
```

The dev build matters: release builds re-compress the sprites lossily, while
shapez.rs draws from the original images.

## Running

```
UPSTREAM=/path/to/shapez-ce PLAYWRIGHT=/path/to/playwright/index.mjs \
  xvfb-run -a -s "-screen 0 1600x900x24" tools/parity/run.sh OUTDIR [SCENE...]
```

With `PARITY_SETTINGS=id=value,...` (for example
`theme=dark,disableTileGrid=true`), `parity_shot save` also writes those app
settings as `app_settings.bin` beside the savegame, so both games start with
them.

`PLAYWRIGHT` can be left out when `playwright` is installed where Node finds
it. Playwright only drives upstream's own Electron; no browser download is
needed. Python needs numpy and Pillow.

What can't match exactly, and isn't chased: text is rasterized by a different
engine (glyph edges differ by a few levels), animated GIFs and CSS
animations depend on wall-clock time, and `backdrop-filter` blurs aren't
drawn.

## Controls

`input_run.sh` feeds the same mouse and key scripts (`input/*.txt`) to both
games on a fresh savegame and compares the camera, the selected building,
the shop and every building placed:

```
UPSTREAM=... PLAYWRIGHT=... xvfb-run -a -s "-screen 0 1600x900x24" \
  tools/parity/input_run.sh OUTDIR [SCRIPT.txt...]
```

Upstream gets its input through Chromium (Playwright), shapez.rs through
`examples/input_replay`, which calls the game's input functions directly.
So this checks the game's handling of input, not the window layer's
translation of OS events (that is `tools/window/drive.sh`).

`MOUSE_X` and `MOUSE_Y` put the pointer at the same spot in both games
(upstream's default is 640,300; ours has no pointer unless they are set).

## Hover and press frames (`press/`)

`press/press.sh OUT NAME X Y` (main menu and the screens it opens; `CLICKS`
selects upstream's path there, `PRE` ours) and `press/gpress.sh OUT NAME X Y
SCENE` (in game; `PARITY_OPEN`, `PARITY_PLACE`) take the same frames from
both games: idle, 0/40/80/120/200 ms of hover, 0/40/80/120 ms of press,
held, and just after and 300 ms after dragging off. `press/sheet.py DIR OUT
x y w h [zoom]` lays them out CE | ours | diff, one row per frame;
`press/framediff.py DIR x y w h` prints each frame's difference;
`press/crop.py` compares two images. They expect the dev server on :3005 and
Xvfb on :99, like the rest of this folder.
