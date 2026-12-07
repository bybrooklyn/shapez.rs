// Times upstream shapez CE on the same factory as `shapez --bench`.
//
//   shapez --bench-ops 30 > /tmp/ops.json
//   node --experimental-transform-types --no-warnings \
//        --import ./tools/oracle/world_register.mjs \
//        tools/bench/upstream_bench.mjs /tmp/ops.json [TICKS]
//
// It applies the ops (the building placer's clicks, then the fill ticks)
// to upstream's own world (tools/oracle/world_harness.mjs), then times
// TICKS more logic ticks, and prints what `shapez --bench` prints so the
// two can be compared line by line.

import { readFileSync } from "node:fs";
import { createWorld } from "../oracle/world_harness.mjs";

const [opsPath, ticksArg] = process.argv.slice(2);
if (!opsPath) {
    console.error("usage: upstream_bench.mjs OPS.json [TICKS]");
    process.exit(2);
}
const ticks = Number(ticksArg ?? 3000);
const ops = JSON.parse(readFileSync(opsPath, "utf8"));
const world = createWorld({ seed: 1234, tickRate: 60 });

let start = performance.now();
for (const op of ops) {
    switch (op.op) {
        case "place":
            world.place(op.building, op.variant ?? "default", op.x, op.y, op.rotation);
            break;
        case "insert":
            world.insert(op.x, op.y, op.item);
            break;
        case "tick":
            for (let i = 0; i < op.n; ++i) world.tick();
            break;
        default:
            throw new Error("unknown op " + op.op);
    }
}
const buildMs = performance.now() - start;

start = performance.now();
for (let i = 0; i < ticks; ++i) world.tick();
const msPerTick = (performance.now() - start) / Math.max(ticks, 1);

const root = world.root;
const paths = root.systemMgr.systems.belt.beltPaths;
const items = paths.reduce((n, p) => n + p.items.length, 0);
const entities = root.entityMgr.entities.size ?? root.entityMgr.entities.length;
const side = Math.round(Math.sqrt(ops.filter(o => o.op === "place" && o.building !== "belt" && o.building !== "underground_belt" && o.building !== "trash").length));
const tps = 1000 / msPerTick;
console.log(`side ${side} (${side * side} loops): ${entities} buildings, ${paths.length} belt paths, ${items} items`);
console.log(`build and fill: ${buildMs.toFixed(0)} ms`);
console.log(
    `${ticks} ticks: ${msPerTick.toFixed(3)} ms a tick, ${tps.toFixed(0)} ticks a second (${(tps / 60).toFixed(1)}x real time at 60 ticks a second)`
);
