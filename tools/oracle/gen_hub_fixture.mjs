// Generates the differential fixture for the hub and everything around it:
// the hub building, balancers (incl. merger and splitter variants), trash,
// the story goals and rewards, freeplay goals, upgrade purchases and
// production statistics, by running REAL upstream code (HubGoals with the
// regular game mode's level and upgrade tables, ProductionAnalytics, the
// hub/balancer/trash buildings) through scripted and fuzzed scenarios.
// Format: see scenario_runner.mjs, plus `tables` (the level list, sampled
// upgrade tiers and freeplay goals for several seeds).
//
// Output: tests/fixtures/hub_oracle.json (committed; encodes upstream truth)
//
// Usage:
//   SHAPEZ_UPSTREAM=/path/to/upstream node --experimental-transform-types --no-warnings \
//        --import ./tools/oracle/world_register.mjs tools/oracle/gen_hub_fixture.mjs

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runScenario, mulberry32 } from "./scenario_runner.mjs";
import { createWorld } from "./world_harness.mjs";

// Longer runs (not the committed fixture): FUZZ_COUNT scenarios of FUZZ_OPS
// ops each, seeds offset by FUZZ_SEED_OFFSET, FUZZ_ONLY=1 to leave out the
// scripted ones, FIXTURE_OUT for where to write.
const FUZZ_COUNT = Number(process.env.FUZZ_COUNT ?? 30);
const FUZZ_OPS = Number(process.env.FUZZ_OPS ?? 160);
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
const advance = ms => ({ op: "advance", ms });
const insert = (x, y, item) => ({ op: "insert", x, y, item });
const remove = (x, y) => ({ op: "remove", x, y });
const deliver = (shape, n = 1) => ({ op: "deliver", shape, n });
const deliverGoal = (n = 1) => ({ op: "deliverGoal", n });
const unlock = upgrade => ({ op: "unlock", upgrade });
const setLevel = level => ({ op: "setLevel", level });
const FRAMES = [16.6, 16.7, 16.7, 33.4, 8.3, 16.6, 100, 16.7, 6.9, 1000, 16.6, 41.2];
const frames = n => Array.from({ length: n }, (_, i) => advance(FRAMES[i % FRAMES.length]));
const feed = (x, y, items, every) => items.flatMap(item => [insert(x, y, item), tick(every)]);
const rep = (arr, n) => Array.from({ length: n }, (_, i) => arr[i % arr.length]);
const steps = (count, n) => Array.from({ length: count }, () => tick(n));
const CU = "shape:CuCuCuCu";

const scripted = [];

// Level 1 by belt: 40 circles into the hub's bottom side; the level completes
// at 30 and the goal moves on. The hub can't be removed.
scripted.push({
    name: "hub_level1_by_belt",
    params: P(),
    ops: [...line(0, 5, 0, -1, 4, 0), ...feed(0, 5, rep([CU], 40), 30), ...steps(20, 30), remove(0, 0), remove(-2, -2)],
});

// All four sides at once (several items per tick into the hub).
scripted.push({
    name: "hub_four_sides",
    params: P({ improvements: imp({ belt: 3 }) }),
    ops: [
        ...line(-1, 5, 0, -1, 4, 0), // bottom, going up
        ...line(0, -6, 0, 1, 4, 180), // top, going down
        ...line(-6, 0, 1, 0, 4, 90), // left side, going right
        ...line(5, -1, -1, 0, 4, 270), // right side, going left
        ...rep([0], 30).flatMap(() => [
            insert(-1, 5, CU),
            insert(0, -6, CU),
            insert(-6, 0, CU),
            insert(5, -1, "shape:----CuCu"),
            tick(7),
        ]),
        ...steps(30, 10),
    ],
});

// Miners straight into the hub, watched long enough for many statistics
// slices (10 s each) to roll over.
scripted.push({
    name: "hub_miners_statistics",
    params: P(),
    ops: [
        place("miner", 1, -8, 180),
        ...line(1, -7, 0, 1, 5, 180),
        place("miner", 2, -8, 180),
        ...line(2, -7, 0, 1, 4, 180),
        place("belt", 2, -3, 270),
        ...frames(300),
        ...steps(40, 60),
        ...frames(200),
        ...steps(30, 120),
    ],
});

// Story progression by direct delivery, through the throughput level (14)
// and into freeplay; rewards accumulate.
{
    const ops = [];
    for (let level = 1; level <= 13; ++level) {
        ops.push(deliverGoal(level < 6 ? 40 : 200));
        ops.push(deliverGoal(5000));
    }
    // Level 14 wants 8 shapes per second over the last finished slice.
    // First too few, then enough. (At 30 ticks/s, 180 ticks = 6 s: at most
    // one slice rollover per wait, at least one per two waits.)
    ops.push(deliverGoal(50), advance(1000), ...steps(1, 180), deliverGoal(1), ...steps(1, 180), deliverGoal(1));
    ops.push(...steps(1, 360), deliverGoal(100), ...steps(1, 180), deliverGoal(1), ...steps(1, 180), deliverGoal(1));
    for (let level = 15; level <= 26; ++level) {
        ops.push(deliverGoal(50000));
    }
    // Freeplay: throughput goals with seeded random shapes.
    for (let k = 0; k < 6; ++k) {
        ops.push(deliverGoal(60), ...steps(1, 180), deliverGoal(1), ...steps(1, 180), deliverGoal(1));
    }
    scripted.push({ name: "story_and_freeplay_by_delivery", params: P({ tickRate: 30 }), ops });
}

// Freeplay jumps (deep levels: more layers, uncolored, missing quadrants).
for (const seed of [1234, 0, 99999]) {
    const ops = [];
    for (const level of [27, 28, 40, 50, 51, 74, 75, 76, 77, 99, 100, 101, 150, 200, 500, 777, 1000]) {
        ops.push(setLevel(level), deliverGoal(3));
    }
    scripted.push({ name: "freeplay_jumps_" + seed, params: P({ seed }), ops });
}

// Upgrades: buying needs the stored shapes, takes them, raises the level
// and the speed. A belt shows the effect of the belt upgrade.
scripted.push({
    name: "upgrades_buy",
    params: P(),
    ops: [
        unlock("belt"),
        deliver("CuCuCuCu", 29),
        unlock("belt"),
        deliver("CuCuCuCu", 1),
        unlock("belt"),
        unlock("belt"),
        ...line(4, 4, 1, 0, 6, 90),
        place("storage", 10, 3, 90),
        ...feed(4, 4, rep([CU], 6), 15),
        deliver("CuCuCuCu", 200),
        deliver("--CuCu--", 1300),
        unlock("belt"),
        unlock("belt"),
        ...feed(4, 4, rep([CU], 6), 15),
        deliver("RuRuRuRu", 300),
        unlock("miner"),
        deliver("SuSuSuSu", 500),
        unlock("processors"),
        deliver("RbRb----", 600),
        unlock("painting"),
        unlock("painting"),
        steps(1, 600)[0],
    ],
});

// Balancer: one belt in, alternates over two outputs.
const SHAPES = ["shape:CuCuCuCu", "shape:RuRuRuRu", "shape:SuSuSuSu", "shape:WuWuWuWu", "shape:Cu------"];
scripted.push({
    name: "balancer_split",
    params: P(),
    ops: [
        ...line(6, 8, 0, -1, 3, 0),
        place("balancer", 6, 5, 0),
        ...line(6, 4, 0, -1, 3, 0),
        ...line(7, 4, 0, -1, 3, 0),
        place("storage", 6, 0, 0),
        ...feed(6, 8, rep(SHAPES, 30), 9),
        ...steps(20, 30),
    ],
});

// Balancer: two belts in (both inputs), outputs blocked on one side.
scripted.push({
    name: "balancer_two_in_one_blocked",
    params: P({ tickRate: 144 }),
    ops: [
        ...line(6, 8, 0, -1, 3, 0),
        ...line(7, 8, 0, -1, 3, 0),
        place("balancer", 6, 5, 0),
        ...line(6, 4, 0, -1, 2, 0),
        ...feed(6, 8, rep(SHAPES, 20), 7).flatMap((op, i) => (i % 2 ? [op] : [op, insert(7, 8, "color:red")])),
        ...steps(30, 30),
    ],
});

// Merger and splitter variants, all rotations, into trash and storage.
for (const [variant, rotation] of [
    ["merger", 0],
    ["merger-inverse", 90],
    ["splitter", 180],
    ["splitter-inverse", 270],
    ["merger", 270],
    ["splitter", 0],
]) {
    // Build a small cross around (10, 10) whose arms point the right way for
    // the rotation: input from behind and the side, output ahead and side.
    const dirs = { 0: [0, -1], 90: [1, 0], 180: [0, 1], 270: [-1, 0] };
    const [fx, fy] = dirs[rotation];
    const [rx, ry] = dirs[(rotation + 90) % 360];
    const cx = 10;
    const cy = 10;
    const ops = [
        place("balancer", cx, cy, rotation, variant),
        // behind, flowing in
        place("belt", cx - fx, cy - fy, rotation),
        place("belt", cx - 2 * fx, cy - 2 * fy, rotation),
        // ahead, flowing out
        place("belt", cx + fx, cy + fy, rotation),
        place("belt", cx + 2 * fx, cy + 2 * fy, rotation),
        place("trash", cx + 3 * fx, cy + 3 * fy, 0),
        // sides: one flowing in, one flowing out (whichever the variant uses)
        place("belt", cx + rx, cy + ry, (rotation + 90) % 360),
        place("belt", cx - rx, cy - ry, (rotation + 90) % 360),
        place("belt", cx - 2 * rx, cy - 2 * ry, (rotation + 90) % 360),
        place("storage", cx + 2 * rx, cy + 2 * ry, (rotation + 90) % 360),
    ];
    for (let i = 0; i < 24; ++i) {
        ops.push(insert(cx - 2 * fx, cy - 2 * fy, SHAPES[i % SHAPES.length]));
        if (i % 2) ops.push(insert(cx - 2 * rx, cy - 2 * ry, "color:green"));
        ops.push(tick(11));
    }
    ops.push(...steps(20, 30));
    scripted.push({ name: `balancer_${variant}_${rotation}`, params: P(), ops });
}

// Trash: fed from all four sides, and taking a cutter's output.
scripted.push({
    name: "trash_all_sides_and_cutter",
    params: P(),
    ops: [
        place("trash", 12, -12, 90),
        ...line(12, -8, 0, -1, 3, 0),
        ...line(12, -16, 0, 1, 3, 180),
        ...line(8, -12, 1, 0, 3, 90),
        ...line(16, -12, -1, 0, 3, 270),
        ...rep([0], 20).flatMap(() => [
            insert(12, -8, CU),
            insert(12, -16, "color:blue"),
            insert(8, -12, "shape:RuRuRuRu"),
            insert(16, -12, "boolean:1"),
            tick(13),
        ]),
        ...line(20, -8, 0, -1, 2, 0),
        place("cutter", 20, -10, 0),
        place("trash", 20, -11, 0),
        place("trash", 21, -11, 0),
        ...feed(20, -8, rep([CU], 12), 30),
        ...steps(20, 30),
        remove(12, -12),
        ...steps(5, 30),
    ],
});

// Balancer feeding the hub, removed and replaced while busy.
scripted.push({
    name: "balancer_into_hub_rebuild",
    params: P({ tickRate: 240 }),
    ops: [
        ...line(-1, 6, 0, -1, 3, 0),
        place("balancer", -1, 3, 0),
        ...line(-1, 2, 0, -1, 1, 0),
        ...line(0, 2, 0, -1, 1, 0),
        ...feed(-1, 6, rep([CU, "shape:----CuCu"], 30), 20),
        remove(-1, 3),
        ...steps(4, 20),
        place("balancer", -1, 3, 0, "merger"),
        ...feed(-1, 6, rep([CU], 20), 20),
        ...steps(20, 30),
    ],
});

// ------------------------------------------------------------------- fuzz

const BUILDINGS = [
    // [building, variant, weight]
    ["belt", "default", 12],
    ["balancer", "default", 3],
    ["balancer", "merger", 2],
    ["balancer", "merger-inverse", 2],
    ["balancer", "splitter", 2],
    ["balancer", "splitter-inverse", 2],
    ["trash", "default", 2],
    ["cutter", "default", 1],
    ["rotator", "default", 1],
    ["storage", "default", 1],
    ["miner", "default", 1],
];
const BUILDING_WEIGHT = BUILDINGS.reduce((a, b) => a + b[2], 0);
const ITEMS = [...SHAPES, "shape:RuCw--Cw:----Ru--", "color:red", "color:yellow", "boolean:0"];
const UPGRADES = ["belt", "miner", "processors", "painting"];

function fuzzScenario(index) {
    const rand = mulberry32(0x40b00000 + FUZZ_SEED_OFFSET + index);
    const pick = arr => arr[Math.floor(rand() * arr.length)];
    const pickBuilding = () => {
        let r = rand() * BUILDING_WEIGHT;
        for (const b of BUILDINGS) {
            if ((r -= b[2]) < 0) return b;
        }
        return BUILDINGS[0];
    };
    // Around the hub, or over the shape patch north of it.
    const [ox, oy] = pick([
        [-6, -6],
        [-1, -11],
        [-7, -2],
    ]);
    const size = 9 + Math.floor(rand() * 4);
    const params = P({
        seed: pick([1234, 1234, 7, 54321]),
        tickRate: pick([60, 60, 30, 120, 144]),
        improvements: imp({
            belt: pick([1, 1, 2.5]),
            miner: pick([1, 3]),
            processors: pick([1, 2]),
        }),
    });
    const ops = [];
    for (let i = 0; i < FUZZ_OPS; ++i) {
        const x = ox + Math.floor(rand() * size);
        const y = oy + Math.floor(rand() * size);
        const r = rand();
        if (r < 0.42) {
            const [building, variant] = pickBuilding();
            ops.push(place(building, x, y, pick([0, 90, 180, 270]), variant));
        } else if (r < 0.5) {
            ops.push(remove(x, y));
        } else if (r < 0.7) {
            ops.push(insert(x, y, pick(ITEMS)));
        } else if (r < 0.82) {
            ops.push(tick(1 + Math.floor(rand() * 60)));
        } else if (r < 0.9) {
            ops.push(advance(pick(FRAMES)));
        } else if (r < 0.95) {
            ops.push(deliverGoal(1 + Math.floor(rand() * 60)));
        } else if (r < 0.98) {
            ops.push(unlock(pick(UPGRADES)));
        } else {
            ops.push(setLevel(1 + Math.floor(rand() * 40)));
        }
    }
    ops.push(tick(700));
    return { name: "fuzz_" + index, params, ops };
}

const fuzzed = [];
for (let i = 0; i < FUZZ_COUNT; ++i) {
    fuzzed.push(fuzzScenario(i));
}

// ------------------------------------------------------------------ tables

function tables() {
    const world = createWorld({ seed: 1234, goals: true });
    const mode = world.root.gameMode;
    const levels = mode.getLevelDefinitions().map(l => [l.shape, l.required, l.reward, l.throughputOnly ? 1 : 0]);
    const upgrades = {};
    const sampled = [];
    for (let i = 0; i < 999; ++i) if (i < 40 || i % 37 === 0 || i > 990) sampled.push(i);
    for (const [id, tiers] of Object.entries(mode.getUpgrades())) {
        upgrades[id] = {
            count: tiers.length,
            tiers: sampled.map(i => [
                i,
                tiers[i].improvement,
                tiers[i].excludePrevious ? 1 : 0,
                tiers[i].required.map(r => [r.shape, r.amount]),
            ]),
        };
    }
    const freeplay = {};
    for (const seed of [0, 1, 1234, 42424, 99999]) {
        const w = createWorld({ seed, goals: true });
        const rows = [];
        for (let level = 27; level <= 420; ++level) {
            w.setLevel(level);
            const g = w.root.hubGoals.currentGoal;
            rows.push([level, g.definition.getHash(), g.required]);
        }
        freeplay[seed] = rows;
    }
    return { levels, upgrades, freeplay };
}

// ------------------------------------------------------------------- write

const integrityReports = [];
const scenarios = [...(FUZZ_ONLY ? [] : scripted), ...fuzzed].map(s => runScenario(s, integrityReports));
let opCount = 0;
let tickCount = 0;
for (const s of scenarios) {
    opCount += s.ops.length;
    for (const op of s.ops) if (op.op === "tick" || op.op === "advance") tickCount += op.result;
}

const out = {
    generator: "tools/oracle/gen_hub_fixture.mjs",
    upstream: "fb1717a6878466b7864dbf64934cf9200a6a06da",
    upstreamIntegrityReports: integrityReports,
    tables: tables(),
    scenarios,
};
const outPath = process.env.FIXTURE_OUT ?? pathResolve(repoRoot, "tests/fixtures/hub_oracle.json");
mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(outPath, JSON.stringify(out));
console.log(`wrote ${scenarios.length} scenarios, ${opCount} ops, ${tickCount} ticks -> ${outPath}`);
console.log(`upstream integrity checker flagged ${integrityReports.length} op(s):`);
for (const r of integrityReports.slice(0, 20)) console.log("  " + r);
