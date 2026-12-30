// Generates the differential fixture for blueprints (game/blueprint.ts with
// the mass selector's copy and cut and the blueprint placer's click), by
// running REAL upstream code through scripted and fuzzed scenarios: the
// selection order, the blueprint origin, rotations, what fits where (and
// what replaces belts), the immutable placement that keeps the copied belt
// directions, the cost in blueprint shapes, the free paste after a cut, and
// the simulation running on afterwards.
// Format: see scenario_runner.mjs (op "blueprint").
//
// Output: tests/fixtures/blueprint_oracle.json (committed; encodes upstream truth)
//
// Usage:
//   SHAPEZ_UPSTREAM=/path/to/upstream node --experimental-transform-types --no-warnings \
//        --import ./tools/oracle/world_register.mjs tools/oracle/gen_blueprint_fixture.mjs

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runScenario, mulberry32 } from "./scenario_runner.mjs";

// Longer runs (not the committed fixture): FUZZ_COUNT scenarios of FUZZ_OPS
// ops each, seeds offset by FUZZ_SEED_OFFSET, FUZZ_ONLY=1 to leave out the
// scripted ones, FIXTURE_OUT for where to write.
const FUZZ_COUNT = Number(process.env.FUZZ_COUNT ?? 24);
const FUZZ_OPS = Number(process.env.FUZZ_OPS ?? 140);
const FUZZ_SEED_OFFSET = Number(process.env.FUZZ_SEED_OFFSET ?? 0);
const FUZZ_ONLY = process.env.FUZZ_ONLY === "1";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");

const imp = (o = {}) => ({ belt: 1, miner: 1, processors: 1, painting: 1, ...o });
const P = (o = {}) => ({ seed: 1234, tickRate: 60, improvements: imp(), goals: true, ...o });

// Rotation 0 = facing up (y-), 90 = right, 180 = down, 270 = left.
// The hub covers x = -2..1, y = -2..1.
const place = (building, x, y, rotation, variant = "default") => ({ op: "place", building, variant, x, y, rotation });
const line = (x0, y0, dx, dy, n, rotation) =>
    Array.from({ length: n }, (_, i) => place("belt", x0 + dx * i, y0 + dy * i, rotation));
const tick = n => ({ op: "tick", n });
const insert = (x, y, item) => ({ op: "insert", x, y, item });
const remove = (x, y) => ({ op: "remove", x, y });
const deliver = (shape, n = 1) => ({ op: "deliver", shape, n });
const blueprint = (from, at, rotate = 0, cut = false) => ({ op: "blueprint", from, cut, rotate, at });
const BP = "CbCbCbRb:CwCwCwCw";
const CU = "shape:CuCuCuCu";

const scripted = [];

// A belt line feeding a cutter: copying costs shapes, an unaffordable click
// does nothing, overlapping pastes place only what fits, a blocked one
// places nothing and costs nothing.
scripted.push({
    name: "copy_cost_and_overlap",
    params: P(),
    ops: [
        ...line(10, 10, 1, 0, 4, 90),
        place("cutter", 14, 10, 90),
        blueprint([10, 10, 15, 10], [[10, 20]]),
        deliver(BP, 30),
        blueprint([10, 10, 15, 10], [[10, 20], [12, 20], [10, 20], [40, 40]]),
        deliver(BP, 200),
        blueprint([10, 10, 15, 10], [[10, 30], [11, 30], [10, 30]]),
        insert(10, 30, CU),
        insert(10, 10, CU),
        tick(200),
    ],
});

// A cut is free to paste once, then costs; the cut buildings are gone.
scripted.push({
    name: "cut_paste_free_once",
    params: P(),
    ops: [
        ...line(5, 8, 0, 1, 5, 180),
        place("storage", 5, 13, 180),
        insert(5, 8, CU),
        tick(20),
        blueprint([5, 8, 6, 14], [[20, 8], [30, 8]], 0, true),
        deliver(BP, 100),
        blueprint([20, 8, 21, 14], [[40, 8]], 0, true),
        blueprint([40, 8, 41, 14], [[50, 8], [60, 8]]),
        tick(60),
    ],
});

// Rotations both ways with buildings of every size and their variants.
{
    const ops = [
        deliver(BP, 5000),
        place("cutter", 10, 10, 0),
        place("stacker", 13, 10, 90),
        place("painter", 10, 13, 180, "double"),
        place("painter", 14, 14, 270, "mirrored"),
        place("storage", 17, 10, 0),
        place("balancer", 17, 13, 90),
        place("balancer", 18, 15, 0, "merger"),
        place("balancer", 19, 15, 0, "splitter-inverse"),
        place("underground_belt", 10, 17, 90),
        place("underground_belt", 13, 17, 90),
        place("underground_belt", 15, 17, 0, "tier2"),
        place("mixer", 16, 17, 180),
        place("rotator", 19, 17, 90, "ccw"),
        place("trash", 20, 10, 0),
        ...line(11, 18, 0, 1, 2, 180),
    ];
    let y = 30;
    for (const rotate of [1, 2, 3, -1, -2, -3, 4]) {
        ops.push(blueprint([10, 10, 20, 19], [[15, y]], rotate));
        y += 16;
    }
    ops.push(tick(30));
    scripted.push({ name: "rotations_all_sizes", params: P(), ops });
}

// Pasting over belts replaces them; the copied belt directions stay as they
// were copied (an immutable operation) next to belts already there, which a
// placement by hand would have turned.
scripted.push({
    name: "replace_belts_keep_directions",
    params: P(),
    ops: [
        deliver(BP, 1000),
        ...line(10, 10, 1, 0, 3, 90),
        place("belt", 13, 10, 180),
        place("belt", 13, 11, 180),
        ...line(20, 12, 0, -1, 5, 0),
        ...line(18, 10, 1, 0, 2, 90),
        blueprint([10, 10, 13, 11], [[19, 10], [19, 8], [17, 11]]),
        insert(18, 10, CU),
        insert(10, 10, CU),
        tick(240),
        blueprint([10, 10, 13, 11], [[19, 9]], -1),
        tick(120),
    ],
});

// Miners copied onto and off ore; the hub is never in a selection.
scripted.push({
    name: "miners_and_hub",
    params: P(),
    ops: [
        deliver(BP, 1000),
        place("miner", -1, -9, 0),
        place("miner", 0, -9, 0),
        ...line(-1, -10, 1, 0, 3, 90),
        blueprint([-3, -10, 2, 2], [[1, -12], [30, 30]]),
        tick(300),
    ],
});

// ------------------------------------------------------------------- fuzz

const BUILDINGS = [
    // [building, variant, weight]
    ["belt", "default", 14],
    ["balancer", "default", 2],
    ["balancer", "merger", 2],
    ["balancer", "splitter-inverse", 2],
    ["underground_belt", "default", 2],
    ["underground_belt", "tier2", 1],
    ["trash", "default", 1],
    ["cutter", "default", 1],
    ["cutter", "quad", 1],
    ["rotator", "default", 1],
    ["stacker", "default", 1],
    ["painter", "default", 1],
    ["painter", "double", 1],
    ["mixer", "default", 1],
    ["storage", "default", 1],
    ["miner", "default", 1],
];
const BUILDING_WEIGHT = BUILDINGS.reduce((a, b) => a + b[2], 0);
const ITEMS = [CU, "shape:RuRuRuRu", "shape:Cu------", "color:red", "color:blue"];

function fuzzScenario(index) {
    const rand = mulberry32(0x5b1e0000 + FUZZ_SEED_OFFSET + index);
    const pick = arr => arr[Math.floor(rand() * arr.length)];
    const pickBuilding = () => {
        let r = rand() * BUILDING_WEIGHT;
        for (const b of BUILDINGS) {
            if ((r -= b[2]) < 0) return b;
        }
        return BUILDINGS[0];
    };
    const [ox, oy] = pick([
        [4, 4],
        [-1, -11],
        [-12, 3],
    ]);
    const size = 10 + Math.floor(rand() * 4);
    const params = P({ seed: pick([1234, 7]), tickRate: pick([60, 30, 144]) });
    const ops = [deliver(BP, Math.floor(rand() * 400))];
    const tile = () => [ox + Math.floor(rand() * size), oy + Math.floor(rand() * size)];
    for (let i = 0; i < FUZZ_OPS; ++i) {
        const [x, y] = tile();
        const r = rand();
        if (r < 0.45) {
            const [building, variant] = pickBuilding();
            ops.push(place(building, x, y, pick([0, 90, 180, 270]), variant));
        } else if (r < 0.5) {
            ops.push(remove(x, y));
        } else if (r < 0.62) {
            ops.push(insert(x, y, pick(ITEMS)));
        } else if (r < 0.72) {
            ops.push(tick(1 + Math.floor(rand() * 40)));
        } else if (r < 0.95) {
            const [x1, y1] = tile();
            const at = Array.from({ length: 1 + Math.floor(rand() * 3) }, () => [
                ox - 6 + Math.floor(rand() * (size + 12)),
                oy - 6 + Math.floor(rand() * (size + 12)),
            ]);
            ops.push(blueprint([x, y, x1, y1], at, Math.floor(rand() * 7) - 3, rand() < 0.25));
        } else {
            ops.push(deliver(BP, 1 + Math.floor(rand() * 200)));
        }
    }
    ops.push(tick(300));
    return { name: "fuzz_" + index, params, ops };
}

const fuzzed = [];
for (let i = 0; i < FUZZ_COUNT; ++i) {
    fuzzed.push(fuzzScenario(i));
}

// ------------------------------------------------------------------- write

const integrityReports = [];
const scenarios = [...(FUZZ_ONLY ? [] : scripted), ...fuzzed].map(s => runScenario(s, integrityReports));
let opCount = 0;
for (const s of scenarios) opCount += s.ops.length;

const out = {
    generator: "tools/oracle/gen_blueprint_fixture.mjs",
    upstream: "fb1717a6878466b7864dbf64934cf9200a6a06da",
    upstreamIntegrityReports: integrityReports,
    scenarios,
};
const outPath = process.env.FIXTURE_OUT ?? pathResolve(repoRoot, "tests/fixtures/blueprint_oracle.json");
mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(outPath, JSON.stringify(out));
console.log(`wrote ${scenarios.length} scenarios, ${opCount} ops -> ${outPath}`);
console.log(`upstream integrity checker flagged ${integrityReports.length} op(s):`);
for (const r of integrityReports) console.log("  " + r);
