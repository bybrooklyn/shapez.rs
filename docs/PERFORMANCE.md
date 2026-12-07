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
| shapez.rs, reference layout | BEFORE10 | BEFORE30 | BEFORE60 |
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
