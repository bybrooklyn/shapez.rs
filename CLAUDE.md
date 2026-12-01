# CLAUDE.md — shapez.rs

A faithful, GPL-3.0 **Rust source port of shapez Community Edition**. This is a
port, not a new game: the identity, mechanics, progression, look, audio,
terminology and controls of shapez are hard requirements. Replace the
implementation, not the game.

The full project charter (objectives, non-goals, phase plan, definition of done)
is the governing specification and lives in **`docs/SPEC.md`**. Read it. This
file is the quick operating guide.

## Ground truth

- **Upstream = the spec.** `upstream/shapez-community-edition/` is a git
  submodule pinned at commit `fb1717a6878466b7864dbf64934cf9200a6a06da`. When
  porting any subsystem, read its upstream implementation first; never invent
  behavior the source already defines. Observable behavior must match; internal
  architecture need not.
- **Save version is 1010.** This CE fork refuses older versions (no migration
  chain in `savegame.js`), which bounds save-compat scope — but still never
  silently corrupt or discard data.
- The upstream JS is a **behavioral oracle** for differential tests (run via
  Node in `tools/oracle/`). We never ship a JS runtime, Electron, a WebView, or
  a general-purpose game engine (no Bevy/Unity/Godot).

## Engineering priority order

correctness > upstream fidelity > save compat > stability > sim perf >
render perf > memory > maintainability > binary size > compile speed.

## Layout

- `crates/sim/` — headless, deterministic simulation + data model. **No GPU,
  audio, windowing or platform deps** (`unsafe` is forbidden here). This is the
  foundation; headless simulation is first-class.
- `tools/oracle/` — Node harness that runs real upstream logic to produce
  committed differential fixtures in `tests/fixtures/`.
- `docs/` — `SPEC.md` (charter), `ROADMAP.md` + `PARITY.md` (the resume points —
  update them every session), `ARCHITECTURE.md`, `PERFORMANCE.md`, `LICENSES.md`.
- Future crates: `render` (wgpu + WESL), `app` (binary), `platform`, `web`.

## Working rules (from the charter)

- Work proactively; don't stop at scaffolding, a plan, or a proof of concept,
  and don't downgrade requested features to placeholders.
- Every ported subsystem gets a differential and/or property test against
  upstream before it's called done.
- Keep a working build at all times. Run `cargo test` + `cargo clippy`.
- At session end, record exact progress in `docs/ROADMAP.md` and `docs/PARITY.md`
  so the next session resumes without re-deriving.
- Commit per change; push when it works (global rule).

## Attribution (commits / PRs)

Co-Authored-By: Claude Opus 4.8 <noreply@anthropic.com>
