# shapez.rs — Project Charter

> This is the authoritative project specification, preserved verbatim from the
> task brief. It governs all work. See `CLAUDE.md` for the quick operating
> guide and `ROADMAP.md`/`PARITY.md` for current status.

## 1. Project authorization and purpose

shapez.rs is a faithful, GPL-3.0-licensed Rust source port of shapez Community
Edition. Upstream: https://github.com/tobspr-games/shapez-community-edition
(original: https://github.com/tobspr-games/shapez.io). This is an authorized
open-source downstream fork and technological rewrite under the GPL.

The objective is to preserve the original game while replacing its JavaScript,
TypeScript, Electron, HTML, CSS and browser-oriented runtime with a
predominantly Rust implementation. This is **not** a spiritual successor or an
original factory game. The identity, mechanics, progression, appearance, audio,
terminology, content, controls and experience of shapez are intentional
requirements. Preserve copyright notices, attribution, license files and
corresponding source availability. Do not redirect toward an original game or
redesign it. If a specific asset/service presents a licensing or technical
obstacle, document it and continue with the rest.

## 2. Primary objectives

Behavioral parity with upstream; pixel-perfect visuals where achievable;
compatibility with unmodded saves; full base game; full Puzzle DLC gameplay +
tooling (subject to asset/service access); native desktop; browser via WASM;
mobile where practical; a fully Rust UI; a minimal custom runtime; extreme
sim/render performance; minimal memory, startup latency and binary size;
embedded redistributable assets; FOSS, GPL-3.0. No JS game runtime, no Electron,
no embedded browser/WebView, no general-purpose engine. It should feel like
shapez, not a Rust demo resembling shapez.

## 3. Non-goals

No JS-mod compatibility, no embedded JS engine, no mod.io, no replacement
modding API, no reusable engine, no editor for other games, no new mechanics, no
visual reimagining, no multiplayer, no monetization/ads/mandatory accounts, no
Steam requirement for the standalone base game, no telemetry/analytics. Modded
saves must not be silently corrupted; detect unsupported mod dependencies and
explain clearly when a save can't be safely imported.

## 4. Engineering priorities (in order)

1. Correctness. 2. Upstream fidelity. 3. Save compatibility. 4. Stability.
5. Simulation performance. 6. Rendering performance. 7. Memory efficiency.
8. Maintainability/simplicity. 9. Executable/download size. 10. Compile speed.

Never sacrifice gameplay, correctness, visual fidelity or runtime performance
for a smaller binary. No arbitrary size or dependency-count targets; use
high-quality deps when they materially help, avoid ones that don't.

## 5. Repository strategy

Fork upstream and preserve git ancestry, attribution and licensing. Keep a
pinned upstream reference as a submodule at `upstream/shapez-community-edition/`.
Record the exact reference commit. Keep the original implementation accessible
for inspection, behavioral comparison, asset extraction, save analysis,
differential testing, screenshots, regression investigation and benchmarking.
The final Rust runtime must not depend on the JS implementation. Do not delete
the only accessible upstream copy or make uncontrolled changes to it.

## 6. Upstream as the specification

Upstream is authoritative for behavior. Before porting a subsystem: locate its
upstream implementation; identify dependencies; understand observable behavior;
determine serialization requirements; identify interactions; document edge
cases; implement the Rust equivalent; compare against upstream; add regression
tests. Internal architecture need not match; observable behavior must. Replace
algorithms/data structures/rendering when that preserves compatibility. Do not
mechanically translate JS if a better native Rust architecture exists.

## 7. Technology stack

Required: Rust (stable), Cargo, wgpu, WESL shaders, WebAssembly for browser,
GPL-compatible deps. Recommended where appropriate: winit; Rayon or a small
scheduler; Serde; bytemuck; wasm-bindgen/web-sys; a cross-platform audio
backend; text shaping/rasterization; Criterion; property testing; compression
libraries. No Bevy/Unity/Godot/Unreal; no React/Svelte/Vue for game UI. Compile
WESL→WGSL at build time; embed shaders; no runtime shader-linking system.

## 8. Architecture

Build a minimal specialized application, not a generic engine. Maintain a clear
distinction between: authoritative simulation state; rendering state; UI state;
input/commands; persistent state; platform services. The simulation runs
independently of renderer, audio, OS window and browser. Headless simulation is
first-class. Use the minimum architecture needed; separate subsystems by genuine
responsibility, not hypothetical future use.

## 9. Complete gameplay fidelity

Implement every non-modding gameplay feature in the pinned upstream: procedural
world gen; infinite maps; chunk management; resource deposits; shape/color
extraction; belts, underground belts, belt planning; splitters/mergers; miners;
cutters; rotators; stackers; painters; color mixers; storage; trash; hub
deliveries; building variants; orientation/placement; processing times;
upgrade-dependent speeds; unlocks; delivery objectives; level progression;
freeplay; blueprints; copy/paste; mass selection; bulk deletion; map markers;
statistics; production monitoring; wire layers; logic gates; constant signals;
wire tunnels; readers; displays; filters; virtual processors; transistors;
analyzers; comparators; sandbox; tutorials; achievements (where local); settings
and accessibility. Generate an authoritative inventory from upstream; anything
upstream has in scope is required.

## 10. Shape representation

Shape processing is performance-critical. Design a compact canonical
representation preserving every valid upstream shape: multiple layers; quadrant
occupancy; primitives; colors; rotation; cutting; stacking; painting; parsing;
serialization; equality/hashing; canonicalization; wire signal representations.
Investigate packed integers, interning, compact ids. Never use a packed form
that can't represent every legal shape. Prefer predictable cheap ops over
allocation-heavy object graphs; avoid a heap object per shape on a conveyor.
Preserve upstream shape ids/text encodings at compatibility boundaries.
Exhaustive/property tests; differential tests against upstream.

## 11. Simulation architecture

Authoritative, deterministic, fixed-timestep simulation. Tick rate, timing,
system ordering and numerical semantics derive from upstream — do not pick a
different tick rate. Preserve: processing timing; belt timing; item transfer
order; splitter selection; backpressure; storage behavior; wire propagation;
logic update order; upgrade multipliers; delivery timing; RNG; procedural gen.
Independent of render frame rate. Avoid per-tick heap allocations, excessive
dynamic dispatch, pointer-heavy structures, unnecessary hashing, per-entity
mutexes, full-world scans per tick, event allocations, cloning, unpredictable
iteration order. Investigate dense storage, SoA layouts, generational ids,
compact indices, spatial partitioning, active-system lists, dirty tracking,
incremental topology, specialized building storage, cache-efficient batching,
scratch reuse. Don't blindly add a generic ECS; measure first.

## 12. Conveyor optimization

Scale to huge factories. Investigate connected belt paths, segment simulation,
gap-based item storage, relative offsets, ring buffers, compact item ids,
event-driven/batched movement, incremental topology rebuild, efficient blocked
paths. Where behavior permits, move item sequences by a shared offset and
process only boundary interactions — preserving exact spacing, transfer timing,
intersections, splitters/mergers, underground connections, full/empty belts,
cycles, backpressure, construction/deletion, upgrade speed changes and rendered
item positions. Build a simple reference implementation first; continuously
compare the optimized version against it. Never accept faster-but-wrong.

## 13. Multithreading and determinism

Native: multithreaded sim. Browser: reliable single-threaded fallback (don't
require SharedArrayBuffer/cross-origin isolation to play). WASM threads optional
when available. Parallelism must stay deterministic: core count must not change
outcomes. Investigate parallelizing independent factories, disconnected graphs,
world gen, independent workloads, render prep, asset decode, serialization. Use
explicit barriers; apply order-sensitive mutations in stable order; no global
locks; don't parallelize tiny workloads. Test 1/2/N threads, native and
single-threaded WASM.

## 14. World generation and spatial organization

Faithfully reproduce upstream world gen: existing seeds generate equivalent
worlds (resource patch positions, shape/color resources, hub placement, chunk
boundaries, etc.). Reproduce JS numerical behavior explicitly; do not substitute
Rust's default RNG. Sparse storage, lazy chunk gen where compatible. Simulation
independent of camera visibility; off-screen factories keep running; culling is
never simulation culling. Spatial indexing for placement, occupancy, queries,
selection, rendering, chunk lookups, blueprints.

## 15. Rendering

Custom 2D renderer with wgpu + WESL, specific to shapez (not a scene graph).
Preserve art style, sprites, animations, shape rendering, palette, background,
grid, resource appearance, wire rendering, placement previews, selection
overlays, camera behavior, zoom, minimap, transitions, effects, order, texture
filtering. Reuse original assets where licensing permits. Efficient sprite
batching, instancing, atlases, frustum culling, visible-chunk enumeration,
dynamic/persistent GPU buffers, state sorting, shape caches, text, UI clipping.
Consider procedural shape rendering for exact fidelity + perf. Low draw
calls/CPU overhead; no per-building draw call or buffer; don't re-upload
unchanged world data per frame; cached chunk geometry + dirty regions. Correct
high-DPI and fractional scaling; interpolation for smooth movement; responsive
at high refresh rates.

## 16. Shaders

WESL source, organized by rendering responsibility (sprites, shapes, conveyor
animation, wires, resources, overlays, text, UI). Share common defs; compile and
validate variants at build time; embed compiled sources. Support native wgpu +
browser WebGPU; evaluate WebGL2 fallback via wgpu (don't claim support
untested). Avoid unnecessary compute/advanced features/post-processing — 2D
rendering should be very cheap.

## 17. User interface

Reimplement the full shapez UI in Rust through the same graphics stack (no
embedded browser, no separate HTML app). Preserve menus, buttons, icons, fonts,
typography, spacing, colors, borders, HUD positioning, tooltips, dialogs,
popovers, animations, loading screens, settings, pause menus, save management,
upgrade/statistics/puzzle interfaces, tutorials, keyboard navigation, input
bindings. Proper text shaping, Unicode, localization, clipping, scrolling, text
input. Preserve localization resources/translations. A small game-specific UI
system is fine; avoid a general CSS/HTML layout engine unless warranted. Use
upstream screenshots/stylesheet measurements as references; account for font
rasterization differences without intentional redesign.

## 18. Input and controls

Reproduce upstream controls: keyboard, mouse, scroll, trackpad, configurable
keybindings, dragging, camera movement, rotation, placement, belt planning,
selection, blueprint manipulation, hotkeys, clipboard, focus. Touch/mobile via
adapted controls without changing desktop gameplay/presentation. Responsive
input independent of sim load; handle high polling-rate mice and high refresh
displays.

## 19. Save compatibility

Unmodded saves must work. Study the full upstream save pipeline: containers,
compression, version ids, checksums, metadata, serialized entities, shape
encodings, entity ids, world seeds, progression, settings, blueprints, puzzle
data, migration routines, historical versions. Support every historical version
the pinned upstream supports. Where practical, keep bidirectional compatibility.
Separate internal optimized representations from external save representations;
internal optimizations must not change save semantics. Implement atomic writes,
autosaving, backups, corruption detection, recovery, import/export, clear errors,
protection against malformed/malicious saves. Never silently discard unknown
data; don't overwrite imported originals without intent. Test new/early/mid/late/
huge factories, complex circuits, puzzles, historical versions; automated
round-trip tests.

## 20. Puzzle DLC

Port complete upstream Puzzle DLC functionality available for lawful reuse:
gameplay, puzzle-specific buildings/restrictions, objectives, completion
detection, editor, testing, creation, local storage, import/export, UI, bundled
content. Separate local functionality from proprietary services; don't assume
puzzle servers exist; don't impersonate official services, fabricate auth, or
bypass access restrictions. Where a service is unavailable, implement documented
local equivalents or a clearly independent compatible service. Preserve as much
as possible without an account or network.

## 21. Audio

Preserve the original audio experience; reuse original music/SFX where licensing
permits. Music, SFX, UI sounds, building sounds, volume, mute, transitions,
platform audio lifecycle, browser audio activation. Compressed formats; avoid
decoding the whole soundtrack into memory; stream/incrementally decode embedded
music. Native game needs no external audio files or media player.

## 22. Asset pipeline

Reproducible pipeline importing/processing upstream resources: sprites, icons,
textures, fonts, audio, translations, progression data, puzzle resources,
shaders, game data. Preserve source assets/attribution. Generate atlases/packed
resources at build. Embedded resource archive with random access without full
decompression. Choose compression by measurement. Don't recompress compressed
assets. Native executable includes everything for offline play. Runtime-writable
saves/config/UGC are external, not embedded. Don't extract the whole game to a
temp dir on startup.

## 23. Native distribution

One self-contained executable per native target. No need to install Node,
Electron, Java, Python, FFmpeg, a Rust toolchain, or separate assets. Targets:
Windows x86-64/ARM64, Linux x86-64/ARM64, macOS x86-64/ARM64. Native wgpu
backends; Wayland + X11 on Linux; platform save/config locations; app
bundles/signing where required; portable builds where possible.

## 24. WebAssembly distribution

First-class, not a degraded demo. Same Rust sim+render architecture. Minimal JS
glue only for init, canvas, browser APIs, audio activation, file import/export,
capability detection, storage, workers. All gameplay/sim/render/UI in Rust.
WebGPU primary; investigate WebGL2 fallback. Persistent storage via IndexedDB/
OPFS. Import native saves; export browser saves; full play without an account;
static hosting; responsive canvas; high-DPI; focus/suspension handling; touch;
offline after caching. Minimize compressed payload. No backend server required.

## 25. Additional platforms

Architect for Android/iOS via the shared Rust codebase; respect platform
packaging/lifecycle/storage/graphics/input/signing. No separate gameplay
implementations for mobile. Consider more OSes/arches when deps support them.
Don't claim support for untested platforms.

## 26. Performance engineering

Make shapez.rs as fast as reasonably achievable; don't stop at an arbitrary
multiplier. Reproducible baselines vs upstream. Measure sim ticks/s, per-tick
time, max factory size, conveyor/machine/wire throughput, frame time +
percentiles, GPU/CPU utilization, memory, startup, save load/write, exe size,
WASM size. Representative workloads from tiny to millions of elements. Measure
single- and multi-threaded separately. Profile with flamegraphs, perf counters,
allocation profiling, GPU timing. Optimize measured bottlenecks. Investigate
cache locality, SIMD, branch prediction, data layout, bandwidth, batching,
scheduling, allocation elimination, incremental computation, algorithmic
complexity, CPU/GPU sync. Don't use unsafe just because it looks faster; justify
and test unsafe. Never fabricate benchmarks.

## 27. Binary-size optimization

After correctness+perf: LTO, dead-code elimination, feature pruning, symbol
stripping, asset compression, dedup, build-time codegen, ICF, codegen-units,
PGO, BOLT, WASM tooling. Compare release configs empirically. Don't use
size-oriented settings that substantially reduce sim perf; don't use packers for
vanity numbers. Keep usable debug info in separate dev artifacts. Keep portable
builds separate from CPU-specific experimental builds.

## 28. Testing and differential verification

Central, not cleanup. Keep upstream JS as a behavioral oracle (running JS for
differential tests does not ship a JS runtime). Harnesses that: create
equivalent upstream+Rust states; apply identical commands; run N ticks; export
normalized state; compare observable behavior. Deterministic seeds, reproducible
input. Compare entity state, item positions, machine timers, production counts,
hub deliveries, shape transforms, wire values, progression, blueprint behavior,
saves. Tests for algorithms, subsystem interactions, save migration, randomized
factories, determinism, thread-count independence, platform consistency,
malformed input, resource lifetimes, GPU validation, UI. Fuzz save parsing and
shape encodings. Keep a simple reference implementation for heavily optimized
subsystems.

## 29. Visual regression testing

Screenshot comparison harness. Reference screenshots from pinned upstream;
equivalent shapez.rs screenshots at controlled resolution, DPI, camera, zoom,
state, language, UI state, animation timing. Compare via pixel diff + perceptual
metrics; account for font/rasterization differences. Cover main menu, settings,
early/late factories, every building type + variants, wire layers, shape
previews, upgrades, statistics, blueprints, puzzles, tutorials, multiple zooms.
Verify continuously.

## 30. Continuous integration

Automated CI across platforms: fmt, clippy, unit/integration/differential tests,
save-compat tests, shader validation, native + WASM builds, browser smoke tests,
dependency license audit, release artifacts. Headless where practical; real GPU
rendering on appropriate runners. Track perf regressions. Report platform
failures accurately; don't mark platforms supported solely because
cross-compilation succeeds.

## 31. Code quality

Idiomatic, understandable Rust; simple over clever. Avoid unnecessary
traits/generics/factories/indirection/async/inheritance-like designs,
duplication, premature abstraction, DI frameworks, placeholders, dead code,
excessive logging, unjustified cloning, giant mixed-responsibility functions.
Descriptive names. Comments for non-obvious behavior, upstream-compat
requirements, perf decisions, math, safety invariants, architectural
constraints. Don't restate code or optimize for line count.

## 32. Licensing and distribution policy

GPL-3.0. Preserve upstream copyright/attribution. Identify as an independent
downstream source port. Maintain an asset-license inventory; respect separately
licensed fonts/music/art/third-party components; ensure corresponding source is
available. Free to download/build/modify/distribute. No ads, microtransactions,
subscriptions, mandatory launcher/accounts, or artificial gameplay restrictions.

## 33. Documentation

README.md (purpose, attribution, features, platforms, build/install, save
compat, licensing, limitations); docs/ARCHITECTURE.md; docs/PARITY.md (feature
matrix: upstream feature, upstream source, Rust location, status, behavioral +
visual verification, discrepancies, tests); docs/PERFORMANCE.md; docs/ROADMAP.md;
docs/LICENSES.md. Documentation is not a substitute for implementation.

## 34. Development phases

- **Phase 0 — Upstream audit & foundation:** fork + preserve history, pin
  reference, inspect all source/assets/build tooling, inventory subsystems,
  investigate licensing, analyze saves, identify sim ordering, baseline
  benchmarks, parity tracking, initialize Rust app + build infra.
- **Phase 1 — Headless simulation:** shape representation; world gen; chunk +
  entity storage; building placement; conveyors; basic machine processing;
  deterministic sim; differential testing.
- **Phase 2 — Rendering & interaction:** wgpu init; WESL compilation; asset
  loading; camera; sprite batching; shape rendering; world interaction;
  placement previews; core UI.
- **Phase 3 — Complete base gameplay:** all buildings + variants; progression;
  upgrades; hub objectives; blueprints; statistics; wires; tutorials; UI.
- **Phase 4 — Save compatibility:** full parsing; historical migrations; export;
  autosave; recovery; large real saves. (Save tests start earlier.)
- **Phase 5 — Puzzle functionality:** gameplay; editing; persistence; local
  content; external-service resolution; verify vs upstream.
- **Phase 6 — Platform completion:** Windows/Linux/macOS/WASM/mobile; platform
  input/storage; audio lifecycle; packaging. (Build native + WASM throughout.)
- **Phase 7 — Optimization:** profile; optimize conveyors/machines/wires/memory;
  deterministic parallelism; rendering; startup; assets; binary size; benchmark
  vs upstream. (Measurement starts earlier.)
- **Phase 8 — Final parity & release:** complete parity matrix; verify all
  functionality; visual comparisons; test platforms; eliminate regressions;
  licensing/attribution; self-contained artifacts; reproducible build docs.

## 35. Rules for autonomous development

Work proactively; make ordinary engineering decisions; don't repeatedly ask
about established requirements. Don't stop after scaffolding, a plan or a PoC;
don't replace hard features with placeholders; don't reinterpret requested
features as optional; don't declare features done because modules exist; don't
silently change scope. On a blocker: investigate the cause, consult upstream +
docs, attempt solutions, document unresolved issues accurately, continue with
other independent work. Read source rather than guess; run builds/tests; inspect
failures; fix regressions; profile real workloads; keep a working build. Make
meaningful commits at milestones without rewriting history. At session end,
preserve exact progress in the roadmap and parity matrix.

## 36. Definition of done

In-scope base game + Puzzle DLC implemented; save compatibility verified;
gameplay matches upstream; visuals match within documented tolerances; assets +
translations preserved where licensed; fully playable without upstream JS;
native builds free of Electron/browser; browser runs the same Rust
implementation; deterministic sim; multithreaded correctness; thoroughly
measured + optimized performance; large factories reliable; self-contained
native distributions; static-hostable browser build; platform claims backed by
testing; licensing/attribution complete; no required feature behind a
TODO/placeholder; all known discrepancies documented.

## 37. Final directive

Build shapez, in Rust. Preserve what makes shapez shapez. Replace the
implementation, not the game. Upstream source = specification, Rust = primary
language, wgpu = renderer, WESL = shaders, WASM = browser target. Make the
runtime specialized, compact, elegant, deterministic, reliable and extremely
fast. The expected result is a complete game, not a proposal for one.
