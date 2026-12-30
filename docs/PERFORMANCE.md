# PERFORMANCE

Benchmark methodology and measurements (SPEC §26).

## The headless benchmark

`shapez --bench [SIDE] [TICKS]` builds a factory of SIDE x SIDE units with
no window and times TICKS logic ticks (`crates/sim/src/bench.rs`). Each unit
is a loop of 29 belts through a machine (a rotator, or every third a cutter
with a trash on its second output) and a tunnel, filled for 600 ticks; the
items then go round for ever, so every tick moves belts, tunnels, machines
and ejectors. Side 30 is 900 loops, 29,100 buildings, 13,500 items.

The same build runs on upstream itself, in Node, through the oracle's world
harness, so the two are timed on identical factories:

```
shapez --bench-ops 30 > ops.json
node --experimental-transform-types --no-warnings \
     --import ./tools/oracle/world_register.mjs \
     tools/bench/upstream_bench.mjs ops.json 600
```

Both print the buildings, belt paths and items at the end, which must
match. `shapez --bench` also prints a hash of the savegame dump
(`bench::state_hash`): an optimization must leave it unchanged.

Machine for the numbers below: 4-core Intel Xeon at 2.1 GHz (cloud),
release build, Node 22.

## Current measurements

3000 timed ticks after the build (`shapez --bench SIDE`, the default), ms a
tick; lower is better. Every row ends in the same buildings, belt paths and
items as upstream.

| Build | Side 10 (3,233 buildings) | Side 30 (29,100) | Side 60 (116,400) |
|---|---|---|---|
| upstream (Node) | 0.053 | 0.426 | 1.988 |
| shapez.rs, reference layout | 0.180 | 4.994 | 25.476 |
| shapez.rs, now | 0.008 | 0.115 | 0.733 |

State hashes, 3000 ticks: side 10 `1cdc60e7233e69ab`, side 30
`a1bfc83128c83b1c`, side 60 `37148d1afff7ca2a`. Building and filling side
30 takes 223 ms (upstream 1411 ms).

The reference layout was slower than upstream: every system walked every
entity through a `BTreeMap` (upstream keeps a list per component), so a tick
cost more the more buildings there were, whatever they were. A profile
(callgrind, side 10) put 60% of a tick in B-tree traversal.

## Optimization history

1. **Entity lists per component** (side 30: 4.642 to 0.160 ms a tick,
   29x; same state hashes). The entity manager keeps the entities in one
   array in uid order, finds them by uid through a hash map, and keeps a
   uid-sorted list of ids per component (upstream's per-system
   `allEntities`), so each system visits only its own entities. The
   differential tests check the lists against the entities after every op.
2. **No per-tick allocations or hashing in the loops** (side 30: 0.160 to
   0.083 ms a tick over 600 ticks; same hashes). Uids index an array of
   slots directly (uids count up from 10000), systems walk their
   component's list in place instead of copying it each tick, empty belt
   paths are skipped without being checked out, and the belt system no
   longer clones its path order every tick.

## Frame hitches

`frame_profile` (`crates/app/examples/frame_profile.rs`) plays the game at
1280x720 with no window and times every frame of a camera run: zoom out to
the map overview, settle, pan across it, zoom back in, then the pause menu
(its backdrop blur), the shop, and a frame under the frosted settings page's
wider blur. `PROFILE_FACTORY=30` puts the benchmark's
side-30 factory (29,098 buildings, items moving) under the camera, `--gpu`
also renders each frame on the GPU (here lavapipe, a software rasterizer:
the weak-GPU case), and `PROFILE_VERBOSE=1` prints every frame. It also
times three saves of the factory, each after the last file is written.

December 2026 passes, side 30, same machine within each row (CPU frame + draw unless noted):

| Hitch | Before | After | Fix |
|---|---|---|---|
| Tutorial GIF frame change | 3.4 ms, plus a 45 ms decode when shown | 0.4 ms | Frames decoded and scaled once, on a thread |
| Overview pan, worst frame | 10.2 ms (up to 18 aggregates, 4 MB, uploaded in a frame) | 4.0 ms (at most 3) | The aggregates just outside the view are made 2 a frame ahead of time |
| Zoom out, worst frame | 9.6 ms | 6.0 ms | Same |
| Autosave (in a frame) | 30-33 ms cold, 18-20 warm | 20-21 cold, 12-13 warm | Savegame keys borrowed, not allocated per field |
| Autosave, second pass | 18 / 13 / 12 ms (three saves) | 11 / 8 / 7 ms | The save tree is built with fields pushed onto preallocated objects and components moved into CE's order, not cloned (`to_dump` 10.0 to 4.1 ms); the file's text, compression and freeing the tree stay on the writer thread |
| Software GPU, pan frames over 16.7 ms | 49 of 240 | 0 of 240 | The above |
| Software GPU, pause menu frame | 53.6 ms | 42.9 ms, then 19.1 ms | Blur weights precomputed, two texels per linear sample; then blurred at half size |
| Software GPU, shop frame | 45.5 ms | 22.4 ms | Blurred at half size |
| Software GPU, frosted settings frame | 117.4 ms | 16.1 ms | Blurred at a quarter size |
| Software GPU, a menu's whole-frame blur | about 9 ms over the frame under it | about 8 ms | A last blur over the whole frame is scaled up straight onto the screen, without blending, and what follows is drawn there: one full-frame copy and one blended pass fewer (screenshots identical) |

Checked and fine: shaders and pipelines are made at start-up, not on first
use; the atlas wasn't reset once in the run; sound effects are decoded once
on a loader thread and music is read on its own thread; a sim tick is
0.13 ms. Blurs of 4 physical pixels and up run on a half-size copy of the
frame, and of 12 and up on a quarter-size one, then are scaled back up:
the shop's screenshot differs from the full-size blur by at most 4 of 255
in any channel. On a real GPU any of these is well under a millisecond; there a full-frame pass is mostly memory traffic, so the copy and blend saved are a larger share of a menu's blur than on lavapipe. `blur_bench` (`crates/app/examples/blur_bench.rs`) times a frame with and without the shop's blur and the frosted page's. Two saves started while the last one is still being
written contend for the allocator (70-150 ms); autosaves are two minutes
apart, so it doesn't arise in play.

## Resource use against CE

`tools/bench/resources/run.py` starts shapez.rs and CE's packaged Linux
build (Electron) on the same savegames at 1280x720 on one X display, and
reads startup time, memory (PSS, the whole process tree: CE is 7
processes) and CPU over 20 seconds after an 8 second settle. "Fresh" is a
new game; "bench" is `shapez --bench`'s side-30 factory (29,098 buildings,
items moving), written for both by `parity_shot save bench`. December 7
2026, a 4-core cloud machine, no sound device for either:

| | shapez.rs | CE 1.6.0 (Electron) |
|---|---|---|
| Download (Linux, gzip) | 26 MB, one file | 247 MB |
| On disk | 39 MB, one file | 415 MB, a folder |
| Start to the main menu | 0.39 s | 1.31 s |
| Start into the fresh game | 0.31 s | 1.89 s |
| Start into the bench factory | 0.59 s | 2.10 s |
| Memory, main menu | 261 MB | 436 MB |
| Memory, fresh game | 256 MB | 481 MB |
| Memory, bench factory | 312 MB | 621 MB |

This machine has no GPU, so both draw in software: shapez.rs through
lavapipe (Vulkan on the CPU), CE through Chromium's own. That makes the
CPU figures about drawing, not the game: in the bench factory shapez.rs
used 290% of a core at 60 frames a second and CE 97% at 60, in the main
menu 265% at 25 frames and CE 118% at 43. shapez.rs draws every pixel
through a GPU pipeline each frame, which a software driver does slowly; a
real GPU does it for almost no CPU. What the game itself costs a frame
(simulation and building the draw list) is 2 to 3 ms (`frame_profile`),
about 15% of one core at 60 frames. The memory figures also hold the
software driver's copies of the textures, which a GPU keeps in its own
memory, for both.

Measuring this found that where the screen doesn't hold frames back (vsync
off in the driver, a virtual display), shapez.rs drew as fast as it could
(86 frames a second in the fresh game), where a browser draws one per
refresh. A frame that comes back in under three quarters of a refresh now
waits out the rest of it (`Running::next_frame_at`; a display that reports
no rate counts as 60 Hz, as in a browser). With vsync working, as on a
normal desktop, nothing changes.

### Where shapez.rs's memory goes

Split from `/proc/PID/smaps` (PSS, averaged over 5 seconds after a 10
second settle, the same saves and display as above). "Driver" is lavapipe:
`libLLVM`, its Vulkan library and the GPU memory it keeps in ordinary RAM
(the sprite atlas alone is 4096 x 4096 with mipmaps, 89 MB). On a machine
with a GPU that part is the real driver's, and the textures sit in video
memory. "Game" is everything else: the heap, the binary's pages, the other
libraries.

| | before | after |
|---|---|---|
| Main menu, game / driver | 74 / 189 MB | 51 / 189 MB |
| Fresh game, game / driver | 84 / 175 MB | 61 / 175 MB |
| Bench factory, game / driver | 150 / 175 MB | 88 / 175 MB |
| Main menu, whole process | 263 MB | 241 MB |
| Fresh game, whole process | 258 MB | 236 MB |
| Bench factory, whole process | 325 MB | 263 MB |

The whole-process rows are the measure of the table above (PSS over 20
seconds after an 8 second settle), the builds before and after these
changes run back to back; CE takes 436, 481 and 621 MB there.

What changed:

- The sprites waiting for their first upload (padded, with every mip
  level) took about 30 MB at startup. They were freed after the upload, but
  glibc kept the heap. After a large upload the window now calls
  `malloc_trim`, so it goes back to the system.
- The low quality textures setting kept a full-size copy of every sprite
  it redraws (8 MB) for when the setting is switched. It now reads them
  again from the built-in resources when that happens.
- Every entity carried every component inline, 744 bytes, though most are
  belts. The four rarely used ones (storage, belt reader, filter, puzzle
  goal) are now boxed, which makes an entity 488 bytes: 7 MB less for the
  bench factory's 29,100 buildings. The ones the simulation reads every
  tick (processors, miners, tunnels) stay inline; boxing those too made an
  entity 256 bytes but the simulation about 10% slower.

Of the game's 51 MB on the menu, about 16 MB is the binary's own pages
(the built-in pictures, sounds and translations as they're read) and
about 28 MB of the heap is lavapipe's own device setup, so what the game
itself allocates is roughly 10 MB.

### December 30: memory next to Shapez.rust

Four points at 1280x720 on one X display, nothing else running, with
Flyns157/Shapez.rust 0.8.0 (commit e142bbf, built with its own release
profile) at the same points: the main menu, a new game, and its own square
factories of 9,936 and 99,936 buildings. Each opened from its main menu with
the mouse. PSS of the whole process 9 seconds later, medians of three runs
of Shapez.rust and of two or three of ours ("before" is 98f20c7, "after"
this branch with all of round four up to e4beb0e). This machine has no
graphics card, so both draw through lavapipe.

| Whole process | Before | After | Shapez.rust |
|---|---|---|---|
| Main menu | 249 MB | 188 MB | 437 MB |
| New game | 262 MB | 191 MB | 453 MB |
| 9,936 buildings | 291 MB | 195 MB | 632 MB |
| 99,936 buildings | 388 MB | 226 MB | 694 MB |

Most of ours is the software driver: about 75 MB of its libraries and 68 MB
of "video memory" kept in RAM (114 before). Without those two:

| Without the driver's libraries and video memory | Before | After | Shapez.rust |
|---|---|---|---|
| Main menu | 60 MB | 46 MB | 255 MB |
| New game | 75 MB | 49 MB | 271 MB |
| 9,936 buildings | 103 MB | 53 MB | 432 MB |
| 99,936 buildings | 200 MB | 84 MB | 493 MB |

Of the 49 MB of a new game, about 18 are lavapipe's own setup on the heap,
12 the program's pages, 8 the system's libraries, and the rest the game's
data, fonts and sounds. A real card's driver has its own share in place of
lavapipe's; that isn't measured here. What the game asks a card for is
(counted by a Vulkan layer that makes any driver look like a card with
memory of its own):

| Asked of a graphics card | Before | After | Shapez.rust |
|---|---|---|---|
| On the card | 128 MB | 58.5 MB | 128 MB |
| In the computer's memory | 32 MB | 8 MB | 64 MB |

In a browser tab (Chrome for Testing 161, WebGL 2), the module's own memory,
which a page never gives back, and the tab's process, medians of two runs.
The factory is opened from each game's own save; ours from an older text
save, as a player's first visit after the update would, takes 149 / 290 MB.

| Module / tab | Before | After | Shapez.rust |
|---|---|---|---|
| Main menu | 66 / 183 MB | 32 / 132 MB | 68 / 294 MB |
| New game | 89 / 228 MB | 31 / 160 MB | 99 / 339 MB |
| 99,936 buildings | 359 / 475 MB | 58 / 185 MB | 181 / 416 MB |

The browser's graphics process takes 238 to 251 MB for ours at all three,
256 to 283 for Shapez.rust.

What changed:

- **Map chunks:** 16 bytes a tile for two layers, allocated for chunks
  nobody built in, were 16.7 KB a chunk. Now 4 bytes a tile, allocated when
  something stands there, and the resources one byte: about 1 KB for most.
- **The sprite texture** starts at 4096x2048 and doubles when it fills,
  where it was 4096x4096 from the start; wgpu takes memory from the driver
  in 16 MB blocks, not 128 MB; and the blur's textures go 10 seconds after
  the last blurred menu.
- **Starting** sends the sprites to the card a couple of megabytes at a
  time, never all at once (peak heap 78 to 51 MB before they came packed),
  and in a page cuts them out of their picture as they go.
- **Opening a game** drops what the menu had in the texture, which doubled
  it for good (43 MB) on the way into every game. On OpenGL and WebGL the
  old texture stayed as well, held by the framebuffer wgpu copies through.
- **Freed memory** goes back to the system from every thread's part of the
  heap: `malloc_trim` leaves the free end of all but the main one.
- **Tutorial animations** keep only the pixels that change from frame to
  frame: 0.5 to 4 MB where they took 14 to 42 (2 to 12 from 58 to 167 at
  2560x1440).
- **In the browser** a picture fetched after the start is held while it is
  decoded, and not for the rest of the visit.

What it cost: against duet/round-four without these commits (790a73b), ticks
are the same or a little quicker (`--bench`, two rounds of nine: 0.283 and
0.275 ms without, 0.275 and 0.273 with) and starting is faster (menu 0.19 to
0.16 s, the 99,936-building factory 0.37 to 0.34 s). Frames take what they
did in every part of `frame_profile --gpu` but one: the first time the map
overview fills the texture and it doubles, a single frame takes about 48 ms
where the slowest took 12 to 24. That copy is lavapipe's work here; a card
does it itself, which isn't measured.

The simulation alone, 99,936 buildings with nothing drawn, takes 38 MB, from
about 160 at 98f20c7: 80 bytes a building since 01e30b2, and the rest its
belts' items, tables and map. Shapez.rust's takes 43 (39 of it the
factory's).

## December 27: the browser download and weaker machines

Measured on a 4-core cloud machine (Xeon, 2.1 GHz) with no GPU.

The simulation, re-measured at the start of the pass (unchanged by it; same
state hashes as above): side 10 0.008 ms a tick, side 30 0.123, side 60
0.696.

| | Before | After |
|---|---|---|
| Browser module (`shapez_web_bg.wasm`) | 30.9 MB | 17.6 MB |
| The same, gzip -9 (what a server sends) | 22.3 MB | 9.3 MB |
| Download before the menu at 20 Mbit/s | about 9 s | about 4 s |
| Chromium's JS heap at the menu | 69 MB | 55 MB |
| Linux with no Vulkan driver | doesn't start ("no GPU adapter") | plays on OpenGL |

The module shrank by leaving out the tutorial animations and the
buildings' pictures (13 MB), which are fetched as files once the game has
started. On this machine (pages served locally) the page reaches its first
frame in about 730 ms either way, as the download itself is instant here.
`wasm-opt -O2` (Binaryen) would take another 1.8 MB off the module (6%) for
a minute and a half of build time and a new build tool; not done.

On a software GPU, which stands in for a weak one: `frame_profile --gpu`
with lavapipe, side 30 (the GPU time includes reading each frame back,
which a window doesn't do), and a window on the side-30 save under Xvfb.

| | Median frame | Frames over 16.7 ms |
|---|---|---|
| Zoom out to the overview | 13.6 ms | 25 of 69 |
| Pan across the overview | 16.9 ms | 133 of 240 |
| Zoom back in | 11.3 ms | 1 of 93 |
| Pause menu (backdrop blur) | 24.8 ms | 60 of 90 |
| Shop | 30.0 ms | 60 of 60 |
| Frosted settings | 18.5 ms | 60 of 60 |
| A window playing the factory (600 frames, Vulkan) | about 19 ms (52 a second) | |
| The same on OpenGL | about 20 ms | |

The game's own work in those frames is 1 to 3 ms; the rest is the software
renderer. `frame_profile` now also prints how many screens of pixels the
sprites cover: 2.3 to 4.2 a frame, so overdraw isn't what's slow there; the
blurs are separate passes it doesn't count.

## December 27, second pass: weak GPUs and huge factories

Same machine. "Before" is the end of the first pass above.

Menus over a still game, on the software GPU (`frame_profile --gpu`,
side 30, median frame, frames over 16.7 ms): the pause menu freezes the
game under it, so the blurred frame under the menu is now kept and blurred
again only around sprites that change (over a new game, the tutorial's
bobbing arrow). The pixels are the same (`kept_backdrop` compares every
frame with a fresh blur).

| | Before | After |
|---|---|---|
| Pause menu | 24.5 ms (60 of 90) | 11.4 ms (4 of 90) |
| Shop | 29.5 ms (60 of 60) | 14.6 ms (26 of 60) |
| Frosted settings | 17.8 ms (60 of 60) | 8.3 ms (3 of 60) |

Factories far bigger than 30x30, `shapez --bench SIDE 1000` (the
simulation; peak memory includes the end's state hash, which builds the
whole save tree as an autosave does):

| Side | Buildings | Items | Build | Tick | Peak memory |
|---|---|---|---|---|---|
| 60 | 116,400 | 49,200 | 1.0 s | 0.62 ms | 235 MB |
| 100 | 323,333 | 136,667 | 3.1 s | 1.72 ms | 641 MB |
| 150 | 727,500 | 307,500 | 8.4 s | 4.16 ms | 1.43 GB |

The tick grows in step with the factory (about 5.5 ns a building). Frames
didn't: two things walked the whole factory every frame. The interactive
tutorial (levels 1 to 3 and 21) counted miners and processors over every
entity, and every belt item on the map was placed and then culled. Now the
tutorial reads the per-component lists and only belt paths passing
through the view are drawn (pixel-identical: the parity scenes render the
same before and after). `frame_profile` on the CPU, side 100, median frame:

| | Before | After |
|---|---|---|
| Pause menu | 13.8 ms | 2.5 ms |
| Shop | 17.3 ms | 4.2 ms |
| Settling over the overview | 19.8 ms | 8.5 ms |
| Zoomed in, p95 | 17.8 ms | 4.7 ms |
| Frames over 16.7 ms | 279 of 672 | 0 of 672 |

Left as they are: saving a 100x100 factory still holds one frame for
100 to 200 ms (`World::to_dump` builds the save tree on the main thread,
87 ms at side 100, mostly allocation; the text and the file are written
on another thread); mimalloc made it no faster and used more memory. The
overview's pans on the software GPU stay at about 13.5 ms of drawing (2.4
screens of pixels); reading the atlas once a pixel instead of twice (with
explicit derivatives) was slower on lavapipe and was dropped.

## December 28: in the browser

Chrome 153 on the same machine, through the page's `bench` (see the
README): the simulation runs as fast in the page as on the desktop and
ends in the same state hashes.

| Side | Buildings | Tick (page) | Tick (desktop) | Save's work in the frame, before | After |
|---|---|---|---|---|---|
| 10 | 3,233 | 0.012 ms | 0.008 ms | 16 ms | 5 ms |
| 30 | 29,100 | 0.105 ms | 0.122 ms | 83 ms | 17 ms |
| 60 | 116,400 | 0.590 ms | 0.708 ms | 318 ms | 64 ms |
| 100 | 323,333 | 1.394 ms | 1.72 ms | 858 ms | 180 ms |

A page has no threads, so its save builds the savegame's tree and writes
its text inside one frame (the desktop writes the text on another thread).
The text was the larger part: JSON numbers were each formatted as a float
into a new string. Whole numbers and four-place fractions now go straight
into one buffer as digits (the same bytes; a test checks 1.4 million
numbers against the old way). On the desktop the text of a 100x100
factory went from 587 to 144 ms, off the main thread.

Frames in the page can't be judged on this machine: with a software GPU,
Chrome's GPU process sets the pace (the menu at 50 ms a frame through
llvmpipe, 117 ms through SwiftShader's WebGPU), while the game's own code
sits idle 84 to 95% of each frame.

## December 28: saving and memory on huge factories

A save no longer builds the whole game as one tree of values. Each
building and belt path is made into its value, written as its line of the
file and dropped before the next, and on the desktop the buildings are
split between the CPU's cores (the text is the same, byte for byte; a test
compares it with the tree's). At 100x100 (323,331 buildings, `PROFILE_FACTORY=100
frame_profile`):

| | Before | After |
|---|---|---|
| The frame that saves (three saves) | 185 / 100 / 93 ms | 82 / 96 / 86 ms |
| Work left to the writer thread | 144 ms of text, then freeing the tree | writing the file |
| Peak memory of the run | 747 MB | 467 MB |

The cores help less than they might here (4 cores, 2.4 times faster than
one), as building small values is mostly allocation.

Memory without a save (`mem_profile`): 805 bytes a building, 248 MB at
100x100 and 557 MB at 150x150. Most of it is the building itself (488
bytes, as each carries room for every component). Moving the processor,
extractor and tunnel parts out to their own allocations took it to 582
bytes, but ticks got 4 to 12% slower, so it stays as it is.

The overview's pans on the software GPU, measured again on December 28:
median 13.7 ms, 3 to 8 frames of 240 over 16.7 ms; the build from before
the second pass gives 16 of 240 the same day, so the "about half over" of
December 27 was a busier machine as much as the drawing.

## December 30: saves

A save used to write the game's text in the frame that saves and leave a
file of about 180 bytes a building. Now the frame only copies what a save
keeps into columns of bytes, split between the CPU's cores, and the writer
thread compresses and writes them; a load reads them straight into the
game and makes the map's chunks on every core (that was most of what was
left of loading). See ARCHITECTURE.md, "Save pipeline".

`examples/race` on 4 cores, medians of eighteen saves and thirty loads,
six runs each (100x100: six and ten), on top of the round's tick and
drawing work up to d0164fe. "Before" is commit 98f20c7. The rival is
Flyns157/Shapez.rust 0.8.0, measured the same day with the same harness on another machine of
the same kind (where "before" came out within 15% of here).

| Their 99,936-building factory | Before | After | Rival |
|---|---|---|---|
| Pause (the frame that saves) | 19.6 ms | 3.4 ms | 8 ms |
| All of a save's work | 37 ms | 12 ms | 93 ms |
| Loading its own file | 314 ms | 50 ms | 153 ms |
| File | 17.8 MB | 13 kB | 0.5 MB |

| Other factories | Buildings | Pause | All its work | Loading | File |
|---|---|---|---|---|---|
| Theirs, small | 9,936 | 2.8 to 1.0 ms | 5.7 to 4.5 ms | 34 to 6 ms | 1.7 MB to 2.6 kB |
| Everything at random | 91,701 | 22.9 to 4.2 ms | 39 to 54 ms | 335 to 63 ms | 17.7 MB to 382 kB |
| Every belt moving (`busy100000`) | 99,960 | 24 to 3.3 ms | 43 to 8 ms | 306 to 38 ms | 19.5 MB to 7.9 kB |
| Ours, 100x100 | 323,333 | 67 to 6.6 ms | 112 to 15 ms | 941 to 132 ms | 53 MB to 31 kB |

"Everything at random" (`messy` in `tests/save_compact.rs`: every kind of
building anywhere, wandering belts, 60 sorts of items) is as hard to
compress as a factory gets; the neat ones are nearly all repetition. Its
save is the one case that does more work than before, off the frame.

In a page (Chrome 161, `bench`), which has no threads, a save's pause and
the rest of its work, done in steps of about 0.2 ms over the next frames:

| Side | Buildings | Pause, before | After | The rest | Loading |
|---|---|---|---|---|---|
| 30 | 29,100 | 17 ms | 2 to 4 ms | 1 to 3 ms | 15 to 27 ms |
| 60 | 116,400 | 64 ms | 6 ms (the first 11 to 14) | 3 ms | 60 ms |
| 100 | 323,333 | 180 ms | 15 ms | 8 ms | 170 ms |

Where the time goes now: the pause is mostly walking the entities in
memory (80 ns each on one core), and a load is mostly first touches of new
memory, so both shrink with `Entity` and `MapChunk`. The tick work of
the same day keeps more of a machine in its table rows, which costs loads:
alone, the saves loaded their factory in 39 ms. The machine also varies by
up to a quarter from one hour to the next.

## December 30: drawing, raced against the other Rust port

Both games in their own windows, on the same factory (56,160 buildings
packed tight) and the same nine views, vsync off: `tools/race/draw.sh`
(see `tools/race/README.md`). This machine has no graphics card, so the
frames were drawn in software and the whole frame is mostly that; it says
how much there is to draw, not how fast a card draws it. Median of a frame
in ms at 1280x720, best of three runs taken in turn:

| View | Before | Now | Rival | Slowest 1%: before / now / rival | Processor: before / now / rival |
|---|---|---|---|---|---|
| factory | 31.0 | 16.3 | 66.5 | 38.6 / 20.4 / 74.6 | 10.4 / 5.7 / 21.8 |
| factory, panning | 31.7 | 15.9 | 65.2 | 36.9 / 21.1 / 70.0 | 11.5 / 5.7 / 23.2 |
| zoomed out | 37.8 | 21.7 | 74.3 | 46.9 / 30.2 / 78.5 | 13.5 / 8.8 / 24.8 |
| zoomed out, panning | 38.5 | 20.2 | 78.3 | 46.3 / 24.9 / 83.4 | 14.4 / 7.3 / 29.9 |
| map overview | 19.8 | 11.8 | 50.1 | 27.8 / 15.8 / 54.2 | 10.6 / 4.6 / 18.3 |
| map overview, panning | 20.3 | 11.9 | 49.4 | 26.8 / 16.5 / 54.4 | 10.8 / 4.7 / 17.8 |
| shop | 51.0 | 28.9 | 76.7 | 58.5 / 35.8 / 82.9 | 12.9 / 10.3 / 24.4 |
| statistics | 55.4 | 29.6 | 78.1 | 60.8 / 37.6 / 86.7 | 13.7 / 11.0 / 24.3 |
| pause menu | 16.3 | 11.9 | 72.5 | 24.5 / 21.5 / 79.0 | 6.0 / 3.6 / 21.3 |

"Processor" is what every thread of the game spent on a frame, without the
software drawing. What changed on our side:

- **The buildings in view are worked out once.** Each frame looked at every
  building of every chunk in view (looking up its sprite by name, ten passes
  for the few with something moving on them) and at every belt path of the
  map. Now each chunk's fixed part is kept until something is built or
  turned in it (`render/scene_cache.rs`; chunks carry a stamp that changes
  with their buildings). Building the draw list went from 1.4 to 0.15 ms in
  the factory, 2.0 to 0.25 zoomed out and 4.3 to 0.1 on the overview
  (`view_cost`).
- **One atlas read a pixel, not two.** The sprite shader read the atlas both
  smoothly and crisply and kept one. Two pipelines now, switched where the
  list switches (once, or a dozen times on the overview).
- **The background is the clear color** where it fills the frame, not a
  sprite as large as the window.
- **Nothing is blurred under a dialog.** The shop and the statistics blur
  the running game behind them, and their sheet hides half of it. That half
  is no longer drawn or blurred (`the_blur_left_out_under_a_dialog_never_shows`
  compares every pixel).

24 screens (`parity_shot`: zooms, themes, wires, dialogs) and the nine
views' draw lists are byte for byte what they were, so the comparison with
upstream in PARITY.md stands. Ticks, state hashes and memory are unchanged;
a new game's first 60 frames take 1.8 s instead of 2.7.

What is left: about 85% of the main thread's time in these views is the
factory's ticks. Over all threads we spend 2 to 6 times less than the rival,
but it spreads its work: its main thread is busy 2.2 to 4.2 ms a frame here
and ours 3.0 to 7.1, ticks included (1.1 paused). On a fast graphics card
that is where we could still be behind, in the frames that hold a tick, and
it is the ticks that would have to give. The shop and the statistics remain
the dearest views.

## December 30: starting up, and the browser build, against Shapez.rust

Raced against the other Rust port, Flyns157/Shapez.rust 0.8.0 (Bevy), on
the same 4-core cloud machine: its own release packages, both sites served
the same way (gzip -6, no cache, a new browser each run, taking turns).
Everything is drawn by a software GPU here (llvmpipe), so times that
include drawing are longer than on a real one. Times are what the screen
shows: the menu is there when its play button is, a game when its toolbar
is. Medians, the builds taking turns; the machine is noisy, so differences
under a tenth mean nothing.

| Chrome 161, WebGL 2 | Before | After | Shapez.rust |
|---|---|---|---|
| Game module, compressed | 9.4 MB | **3.4 MB** | 13.3 MB |
| All downloaded by an idle menu, without music | 24.9 MB | **8.4 MB** | 14.4 MB |
| To the menu, local (7 runs) | 0.97 s | **0.63 s** | 1.44 s |
| To the menu at 20 Mbit/s, 40 ms away (3 runs) | 5.1 s | **2.1 s** | 7.3 s |
| New game, from the click that starts it (7 runs) | 0.75 s | **0.46 s** | 0.90 s |

Shapez.rust's new game takes a second click, in a dialog; the time is from
that one.

| Desktop | Before | After | Shapez.rust |
|---|---|---|---|
| Launch to the menu (11 runs) | 0.46 s | **0.24 s** | 0.31 s |
| A save of 9,936 buildings, from the click (17 runs) | 0.40 s | 0.24 s | 0.25 s |
| A save of 99,936 buildings, from the click (11 runs) | 0.57 s | **0.36 s** | 0.42 s |

Upstream fades a page out for 0.2 s before the next one starts, and so does
shapez.rs; Shapez.rust switches at once. The save is read on a thread
during that fade. The small save is level: another 15 runs had it at 0.26 s
and Shapez.rust at 0.24 s, and with the fade it can't go under about
0.23 s (0.03 s of it is the test's finger on the button). The large one was
ahead in each of three rounds. Without the drawing, 60 times a second, the
fade's frames take under 1 ms and start at most 4 ms late while the large
save is read, and the game is up 0.20 s after the button is let go with the
small one and 0.21 to 0.24 s with the large.

The same factories through both games' own code in a page (3 runs; the
simulation and the save's text are not this section's work):

| | 9,936 buildings: before | After | Shapez.rust | 99,936: before | After | Shapez.rust |
|---|---|---|---|---|---|---|
| Tick | 0.067 ms | 0.074 ms | **0.018 ms** | 1.8 ms | 1.5 ms | **0.35 ms** |
| Save, holding the page | 9.6 ms | 2.5, then 6 ms | 12 ms | 92 ms | **28, then 31 ms** | 173 ms |
| Save's size | 1.8 MB | 1.8 MB | **0.06 MB** | 18.2 MB | 18.2 MB | **0.5 MB** |
| Load | 26 ms | 25 ms | **22 ms** | 241 ms | 233 ms | 239 ms |
| Page's memory | 71 MB | 65 MB | **25 MB** | 635 MB | 498 MB | **239 MB** |

The tick's code is the same before and after; the difference is noise. The
second hold of a save is the browser copying the bytes for IndexedDB, after
the frame is shown. Both games can save the large factory in a browser:
Shapez.rust in `localStorage`, which holds about 5 MB for a site, shapez.rs
in IndexedDB, which has no such limit.

What changed:

- **Pictures** are cropped, shrunk and packed ahead of time into one
  lossless WebP (`res/sprites.pack`) instead of 235 PNGs decoded at each
  start, and go to the GPU a shelf at a time.
- **The browser module** is built for size (the `browser` profile) and
  holds only what the first screen needs; the rest is fetched after it, or
  when asked for (`FETCHED_ON_THE_WEB` in `render/build.rs`).
- **The GPU and the pictures** are set up at the same time; pipelines only
  blurred backdrops use, and the desktop's sound device, wait until after
  the first frame. Drivers are asked for the list of other GPUs only when
  the game isn't on a graphics card.
- **A new game in a page** waited 350 ms for the tutorial animation to be
  decoded whole; it's now made a frame at a time as it plays.
- **Entering a game** no longer fades in or slides its toolbar up:
  upstream's `InGameState` has no fade-in and its first slide happens
  behind the loading page.
- **Browser saves** go to the database once a frame, all together.

`examples/load_time.rs` in `crates/render` times the pictures alone.

## December 30: round four, the combined build against Shapez.rust

Everything of round four together (ticks, saves, memory, drawing, the
browser build; commit d0a33ba), raced against Flyns157/Shapez.rust 0.8.0
(e142bbf) on one 4-core cloud machine, one measurement at a time, the two
taking turns. Medians of three runs of `race run FILE 600` on each side
(`/mnt/project-files/shapez-rs/race`): a minute of game to fill the
factory, 600 timed ticks, three saves and the loads of what was saved.

| Simulation and saves | shapez.rs | Shapez.rust |
|---|---|---|
| Tick, their factory (99,936) | 0.31 ms | 0.30 ms |
| Tick, their factory (9,936) | 0.021 ms | 0.020 ms |
| Tick, busy factory (99,960) | **0.10 ms** | 0.12 ms |
| Save: the game held, their factory / busy / messy | **2.5 / 2.3 / 3.3 ms** | 7.2 / 4.9 / 6.4 ms |
| Save: all the work | **11 / 6 / 52 ms** | 95 / 82 / 110 ms |
| Save's size | **13 kB / 8 kB / 382 kB** | 0.5 / 0.3 / 1.1 MB |
| Load of that save | **34 / 30 / 49 ms** | 150 / 133 / 177 ms |
| Memory of the run (RSS, no drawing) | **271 / 350 / 352 MB** | 320 / 384 / 408 MB |

"Messy" is 91,701 buildings of every kind placed at random with 60 sorts of
items (`messy100000.json`); Shapez.rust drops three of its building kinds
and the items in transit when it imports it, so its ticks there aren't
comparable and are left out. On the small busy factory the rival holds the
game 0.5 ms to our 0.8 for a save.

The simulation alone compiled to WebAssembly and run by V8 (the engine of
Chrome), each side's factory built into the module, 1,200 ticks timed after
the minute (`wb3.sh`, medians of four):

| WebAssembly | shapez.rs | Shapez.rust |
|---|---|---|
| Tick, their factory | 0.34 ms | **0.30 ms** |
| Tick, busy factory | 0.12 ms | 0.12 ms |
| Live heap after the minute, their factory / busy | 38 / 24 MB | 36 / 26 MB |

The rest, from the sections above on the same build's parts: the whole
desktop process at 99,936 buildings 235 MB to 694, the browser module with
that factory from its own save 76 MB to 181, the download 3.4 MB to 13.3,
the menu in Chrome 0.63 s to 1.44, a frame of the factory drawn in software
16 ms to 67.

What round four changed in the simulation:

- **Entities are 80 bytes**, not 304: miners and underground belts live in
  dense tables like ejectors, and the wire layer's components in one box
  that belts never have. A 100k factory's live heap went from 113 to 85 MB
  before the map's own diet (see above) and to 38 with it; loading went
  from 50 to 34 ms.
- **No allocation per item made**: the statistics' shape keys are written
  on the stack, and cutting and stacking build their layers in place.
- Belt paths sleep and are woken by the machine they wait on, belt items
  are a ring buffer, ejector slots and charge outputs are kept in place,
  and an ejector skips a sleeping belt that already refused it.

Where we are still behind: V8 runs the rival's ticks on its own factory
about a tenth faster than ours. Natively the two are level there.

## December 30: round five, the rows still behind

On `duet/round-five`, after round four's table above (same machine, same
harness, medians):

- **A small game's save** held the frame 0.75 ms on the busy 9,960-building
  factory, against Shapez.rust's 0.5. Making the buildings' and the paths'
  blocks in one go (the helper threads start once, not twice) and writing
  the file's head in the background brought it to 0.50 to 0.60 ms (best
  0.37); the big factories' pauses are unchanged.
- **Ticks on the rival's factory**: machines and storages walked the
  ejector table up to their own row every tick; they now keep the row,
  with the table's generation. 0.31 to 0.29 ms natively, 0.34 to 0.33 in
  V8 (WebAssembly built as the browser build is), where Shapez.rust takes
  0.29 to 0.30. Letting an ejector whose every slot is jammed behind a
  sleeping belt skip its turn was tried and dropped: on that factory only
  a third of the ejectors are jammed so, and it gained nothing measurable.
- **The first zoom out to the map overview** grows the picture texture.
  The copy into the taller texture is now done 512 rows a frame from when
  seven eighths are in use, and what is written meanwhile goes to both.
  On the software GPU that frame went from 63 to 52 ms; the rest is wgpu
  clearing the new texture before the first copy into it (a frame with an
  8-row copy takes as long), which a graphics card does in well under a
  millisecond. Without giving memory back, that clear can't be spread.
- **Opening a small save on the desktop**: reading and loading the 9,936
  building save takes 4.6 ms (Shapez.rust 15.4); the rest of the 0.24 s
  from the click is upstream's 0.2 s fade, which shapez.rs keeps and
  Shapez.rust doesn't have.

## December 30: round six, machines that sleep

On `duet/round-six-sleep`, after round five (same machine, same harness,
medians of alternating runs):

- **Machines and storages sleep** when their step could change nothing
  until something is done to them: a machine holding finished items its
  ejector has no free slot for, whose charge waits for them, that can't
  start another and reads no wires; a storage with nothing to put out or
  no free slot to put it in, its overlay and pins already as the step
  leaves them. The tick passes them by. They wake when their ejector frees
  a slot, when they are handed an item, when buildings of their kind are
  placed or removed (the table's generation moves) and when contents are
  cleared; a loaded save starts with all of them awake. Unlike round
  five's try, which still read every ejector and only skipped jammed
  slots, this skips the whole machine in the processor and storage steps
  and wakes it by event, not by checking each tick.
- **Ticks on the rival's factory**: 0.30 to 0.24 ms natively (Shapez.rust
  0.30); in V8, 0.32 to 0.28, against Shapez.rust's 0.28 (ten alternating
  runs each: 0.278 against 0.284). On the busy factory 0.10 to 0.09
  natively and 0.11 to 0.10 in V8 (Shapez.rust 0.11). The messy factory,
  saves, loads, memory and the browser build's live heap (38 MB) are
  unchanged.
- **Checks**: `tests/dormancy.rs` runs factories with sleeping machines
  beside the same factories with every machine woken before each tick,
  through belts backing up and freeing, buildings placed and deleted at
  random (machines, storages, tunnels, wires, filters, levers, signals),
  blueprints pasted, upgrades and saving and loading the sleeping factory,
  and they stay identical; taking out any one of the three wakes makes it
  fail. Longer runs recorded from the original (the generators in
  tools/oracle now take `FUZZ_COUNT`, `FUZZ_OPS`, `FUZZ_SEED_OFFSET`,
  `FUZZ_ONLY` and `FIXTURE_OUT`; 690 random factories, 334,000 operations,
  1.2 million ticks, 2,700 saves) all match, through
  `long_runs_match_upstream`. Code that changes a machine, storage or
  ejector by hand between ticks calls `World::machine_wake_all` after.

## Smoothness: why upstream felt more fluid

Upstream advances the game by the time `requestAnimationFrame` hands it,
which a browser takes from the display's refresh: on a 60 Hz screen every
frame is 16.67 ms. shapez.rs read the clock when each frame started, which
wobbles by a millisecond or two with what the last frame cost and when the
GPU freed a buffer, though the screen still showed one frame per refresh.
The camera runs at 240 fixed steps a second and the factory at 60 ticks, so
a 15.4 ms frame took three camera steps and maybe no tick and the next
17.9 ms one took five and two ticks: panning, zooming and belts shuddered
with no frame dropped. `app/src/pacer.rs` now rounds frame times to whole
refreshes (the display's reported rate, or an estimate where it reports
none, as in a browser), carrying what it rounds off into the next frame so
the game keeps real time; a hitch or frames not tied to the refresh pass
through as measured. Its tests show a frame time wobbling by 1.8 ms taking
three to five camera steps a frame before and four every frame after.
