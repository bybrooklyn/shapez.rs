// Generates the differential fixture for the world container, building
// placement and conveyor belts by running REAL upstream code (see
// world_harness.mjs / world_loader.mjs) through scripted and fuzzed scenarios.
//
// Output: tests/fixtures/belt_oracle.json  (committed; encodes upstream truth)
//
// Usage:
//   node --experimental-transform-types --no-warnings \
//        --import ./tools/oracle/world_register.mjs tools/oracle/gen_belt_fixture.mjs
//
// Each scenario has world parameters and a list of operations. Every operation
// carries upstream's result and a full snapshot of all belt paths (entity uids,
// items with their exact f64 nextDistance, spacingToFirstItem, totalLength,
// numCompressedItemsAfterFirstItem, bound acceptor target) and all entities
// (origin, rotation, building code, belt direction, storage contents). Chunk
// bookkeeping and lower-layer lookups through the map are recorded at the end.

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createWorld, snapshotChunks } from "./world_harness.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");

// Deterministic PRNG (mulberry32) so the fixture is reproducible.
function mulberry32(seed) {
    let a = seed >>> 0;
    return function () {
        a |= 0;
        a = (a + 0x6d2b79f5) | 0;
        let t = Math.imul(a ^ (a >>> 15), 1 | a);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

const ITEMS = [
    "shape:CuCuCuCu",
    "shape:RuRuRuRu",
    "shape:Sr------:--Cg----",
    "color:red",
    "color:blue",
    "boolean:1",
];

const ROTATIONS = [0, 90, 180, 270];

function runScenario(spec) {
    const world = createWorld(spec.params);
    const ops = [];
    for (const op of spec.ops) {
        let result;
        switch (op.op) {
            case "place":
                result = world.place(op.building, op.x, op.y, op.rotation);
                break;
            case "remove":
                result = world.remove(op.x, op.y);
                break;
            case "insert":
                result = world.insert(op.x, op.y, op.item);
                break;
            case "tick":
                for (let i = 0; i < op.n; ++i) {
                    world.tick();
                }
                result = null;
                break;
            default:
                throw new Error("unknown op " + op.op);
        }
        const state = world.snapshot();
        // The entity table only changes on place/remove; keep the fixture small.
        if (op.op !== "place" && op.op !== "remove") {
            delete state.entities;
        }
        ops.push({ ...op, result, state });
        // Run upstream's own (dev-only) integrity checker for information. It is
        // disabled during the run because release builds don't have it, and it
        // reports stale-but-harmless acceptor bindings that release keeps.
        for (const path of world.belt.beltPaths) {
            try {
                path.debug_checkIntegrity("oracle");
            } catch (err) {
                integrityReports.push(spec.name + " op#" + (ops.length - 1) + ": " + err.message);
                break;
            }
        }
    }
    const probes = [];
    for (const [x, y] of spec.lowerLayerProbes ?? []) {
        const item = world.root.map.getLowerLayerContentXY(x, y);
        probes.push({ x, y, item: item ? describeResource(item) : null });
    }
    return {
        name: spec.name,
        params: spec.params,
        ops,
        chunks: snapshotChunks(world.root),
        lowerLayerProbes: probes,
    };
}

function describeResource(item) {
    if (item.getItemType() === "shape") return "shape:" + item.definition.getHash();
    if (item.getItemType() === "color") return "color:" + item.color;
    return "?";
}

// ---------------------------------------------------------------- scripted

const P60 = { seed: 1234, beltBaseSpeed: 2, deltaSeconds: 1 / 60 };

function line(x0, y, n, rotation) {
    const ops = [];
    for (let i = 0; i < n; ++i) ops.push({ op: "place", building: "belt", x: x0 + i, y, rotation });
    return ops;
}

const scripted = [];

// Straight belt feeding a storage, continuous insertion, compression.
{
    const ops = [...line(0, 0, 6, 90), { op: "place", building: "storage", x: 7, y: 0, rotation: 90 }];
    for (let i = 0; i < 40; ++i) {
        ops.push({ op: "insert", x: 0, y: 0, item: ITEMS[0] });
        ops.push({ op: "tick", n: 7 });
    }
    ops.push({ op: "tick", n: 240 });
    scripted.push({ name: "straight_into_storage", params: P60, ops });
}

// Belt with no acceptor: items back up and compress; then drain into a storage.
{
    const ops = [...line(-3, 2, 5, 90)];
    for (let i = 0; i < 30; ++i) {
        ops.push({ op: "insert", x: -3, y: 2, item: ITEMS[i % 2] });
        ops.push({ op: "tick", n: 3 });
    }
    ops.push({ op: "tick", n: 120 });
    ops.push({ op: "place", building: "storage", x: 3, y: 2, rotation: 90 });
    ops.push({ op: "tick", n: 400 });
    scripted.push({ name: "backup_then_drain_mixed_types", params: P60, ops });
}

// Curves via auto-orientation: an L and a U shape.
{
    const ops = [
        ...line(0, 0, 4, 90),
        { op: "place", building: "belt", x: 4, y: 0, rotation: 180 },
        { op: "place", building: "belt", x: 4, y: 1, rotation: 180 },
        { op: "place", building: "belt", x: 4, y: 2, rotation: 180 },
        { op: "place", building: "belt", x: 4, y: 3, rotation: 270 },
        { op: "place", building: "belt", x: 3, y: 3, rotation: 270 },
        { op: "place", building: "belt", x: 2, y: 3, rotation: 270 },
    ];
    for (let i = 0; i < 25; ++i) {
        ops.push({ op: "insert", x: 0, y: 0, item: ITEMS[(i * 7) % ITEMS.length] });
        ops.push({ op: "tick", n: 11 });
    }
    ops.push({ op: "place", building: "storage", x: 1, y: 3, rotation: 270 });
    ops.push({ op: "tick", n: 500 });
    scripted.push({ name: "curves_auto_orientation", params: P60, ops });
}

// Closed loop (path accepts into itself), filled until it jams.
{
    const ops = [
        ...line(0, 0, 3, 90),
        { op: "place", building: "belt", x: 3, y: 0, rotation: 180 },
        { op: "place", building: "belt", x: 3, y: 1, rotation: 180 },
        { op: "place", building: "belt", x: 3, y: 2, rotation: 270 },
        { op: "place", building: "belt", x: 2, y: 2, rotation: 270 },
        { op: "place", building: "belt", x: 1, y: 2, rotation: 270 },
        { op: "place", building: "belt", x: 0, y: 2, rotation: 0 },
        { op: "place", building: "belt", x: 0, y: 1, rotation: 0 },
    ];
    for (let i = 0; i < 20; ++i) {
        ops.push({ op: "insert", x: 1, y: 0, item: ITEMS[i % 3] });
        ops.push({ op: "tick", n: 9 });
    }
    ops.push({ op: "tick", n: 300 });
    ops.push({ op: "remove", x: 3, y: 1 });
    ops.push({ op: "tick", n: 100 });
    scripted.push({ name: "loop_fill_and_break", params: P60, ops });
}

// Splits, start/end deletion and merges while items are on the belt.
{
    const ops = [...line(0, 5, 10, 90)];
    for (let i = 0; i < 12; ++i) {
        ops.push({ op: "insert", x: 0, y: 5, item: ITEMS[i % 4] });
        ops.push({ op: "tick", n: 13 });
    }
    ops.push({ op: "remove", x: 5, y: 5 }); // split into two
    ops.push({ op: "tick", n: 20 });
    ops.push({ op: "remove", x: 0, y: 5 }); // delete on start
    ops.push({ op: "remove", x: 9, y: 5 }); // delete on end
    ops.push({ op: "tick", n: 30 });
    ops.push({ op: "place", building: "belt", x: 5, y: 5, rotation: 90 }); // merge again
    ops.push({ op: "tick", n: 60 });
    ops.push({ op: "place", building: "belt", x: 3, y: 5, rotation: 0 }); // replace with rotated belt
    ops.push({ op: "tick", n: 60 });
    ops.push({ op: "place", building: "belt", x: 3, y: 5, rotation: 90 });
    ops.push({ op: "place", building: "storage", x: 10, y: 5, rotation: 90 });
    ops.push({ op: "tick", n: 400 });
    scripted.push({ name: "split_delete_merge_replace", params: P60, ops });
}

// Speed / tick-rate variants of a busy line.
for (const [name, beltBaseSpeed, deltaSeconds] of [
    ["speed_upgrade_1_5x_60hz", 3, 1 / 60],
    ["speed_7x_30hz", 14, 1 / 30],
    ["speed_1x_144hz", 2, 1 / 144],
    ["speed_puzzle_120hz", 6, 1 / 120],
]) {
    const ops = [...line(-20, -20, 12, 90), { op: "place", building: "storage", x: -7, y: -20, rotation: 90 }];
    for (let i = 0; i < 60; ++i) {
        ops.push({ op: "insert", x: -20, y: -20, item: ITEMS[0] });
        ops.push({ op: "tick", n: 1 + (i % 4) });
    }
    ops.push({ op: "tick", n: 600 });
    scripted.push({ name, params: { seed: 77, beltBaseSpeed, deltaSeconds }, ops });
}

// Storage capacity is upstream's 5000; type mismatch blocks the belt.
{
    const ops = [...line(30, 30, 3, 270)];
    ops.push({ op: "place", building: "storage", x: 28, y: 31, rotation: 270 });
    for (let i = 0; i < 10; ++i) {
        ops.push({ op: "insert", x: 32, y: 30, item: i < 4 ? "color:red" : "color:blue" });
        ops.push({ op: "tick", n: 25 });
    }
    ops.push({ op: "tick", n: 200 });
    scripted.push({ name: "storage_rejects_other_color", params: P60, ops });
}

// ------------------------------------------------------------------ fuzzed

function fuzzScenario(index) {
    const rand = mulberry32(0x5eed0000 + index);
    const pick = arr => arr[Math.floor(rand() * arr.length)];
    // Areas straddle chunk boundaries (chunks are 16 tiles; 0 and -16 are edges).
    const originX = pick([-4, 12, -20, 28]);
    const originY = pick([-4, 12, -20, 28]);
    const size = 6 + Math.floor(rand() * 4);
    const params = {
        seed: Math.floor(rand() * 100000),
        beltBaseSpeed: pick([2, 2, 3, 4, 6, 9]),
        deltaSeconds: 1 / pick([60, 60, 30, 120, 144]),
    };
    const ops = [];
    const numOps = 110;
    for (let i = 0; i < numOps; ++i) {
        const x = originX + Math.floor(rand() * size);
        const y = originY + Math.floor(rand() * size);
        const r = rand();
        if (r < 0.4) {
            ops.push({ op: "place", building: "belt", x, y, rotation: pick(ROTATIONS) });
        } else if (r < 0.43) {
            ops.push({ op: "place", building: "storage", x, y, rotation: pick(ROTATIONS) });
        } else if (r < 0.55) {
            ops.push({ op: "remove", x, y });
        } else if (r < 0.8) {
            ops.push({ op: "insert", x, y, item: pick(ITEMS) });
        } else {
            ops.push({ op: "tick", n: 1 + Math.floor(rand() * 40) });
        }
    }
    ops.push({ op: "tick", n: 200 });
    const lowerLayerProbes = [];
    for (let i = 0; i < 16; ++i) {
        lowerLayerProbes.push([originX - 40 + Math.floor(rand() * 80), originY - 40 + Math.floor(rand() * 80)]);
    }
    return { name: "fuzz_" + index, params, ops, lowerLayerProbes };
}

const fuzzed = [];
for (let i = 0; i < 40; ++i) {
    fuzzed.push(fuzzScenario(i));
}

// ------------------------------------------------------------------- write

const integrityReports = [];
const scenarios = [...scripted, ...fuzzed].map(runScenario);
let opCount = 0;
for (const s of scenarios) opCount += s.ops.length;

const out = {
    generator: "tools/oracle/gen_belt_fixture.mjs",
    upstream: "fb1717a6878466b7864dbf64934cf9200a6a06da",
    upstreamIntegrityReports: integrityReports,
    scenarios,
};
const outPath = pathResolve(repoRoot, "tests/fixtures/belt_oracle.json");
mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(outPath, JSON.stringify(out));
console.log(`wrote ${scenarios.length} scenarios, ${opCount} ops -> ${outPath}`);
console.log(`upstream integrity checker flagged ${integrityReports.length} op(s):`);
for (const r of integrityReports) console.log("  " + r);
