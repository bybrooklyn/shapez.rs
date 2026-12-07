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

| Build | Side 10 (3,233 buildings) | Side 30 (29,100 buildings) |
|---|---|---|
| upstream (Node) | 0.046 ms a tick | 0.338 ms a tick |
| shapez.rs, reference layout | 0.189 ms a tick | 4.642 ms a tick |
| shapez.rs, entity lists per component | 0.009 ms a tick | 0.160 ms a tick |

State hash, 600 timed ticks: side 10 `09602ddbfe9d5ba8`, side 30
`2c0754a715cdfdfe`.

The reference layout was slower than upstream: every system walks every
entity through a `BTreeMap` (upstream keeps a list per component), so a tick
costs more the more buildings there are, whatever they are. A profile
(callgrind, side 10) puts 60% of a tick in B-tree traversal.

## Optimization history

1. **Entity lists per component** (side 30: 4.642 to 0.160 ms a tick,
   29x; same state hashes). The entity manager keeps the entities in one
   array in uid order, finds them by uid through a hash map, and keeps a
   uid-sorted list of ids per component (upstream's per-system
   `allEntities`), so each system visits only its own entities. The
   differential tests check the lists against the entities after every op.
