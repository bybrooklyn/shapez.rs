// Generates the differential fixture for savegames: REAL upstream
// SavegameSerializer dumps of games in every state the port can reach, and
// games loaded back from those dumps (SavegameSerializer.deserialize plus the
// post-load hook), which then keep running.
//
// Each "save" op records upstream's dump (the plain data inside a savegame
// file); each "load" op replaces the game with a fresh one loaded from the
// last dump, so the state deltas after it show exactly what loading restores
// (and what it drops: processor charges, statistics, rounded floats).
//
// Output: tests/fixtures/save_oracle.json (committed; encodes upstream truth)
//
// Usage:
//   SHAPEZ_UPSTREAM=/path/to/upstream node --experimental-transform-types --no-warnings \
//        --import ./tools/oracle/world_register.mjs tools/oracle/gen_save_fixture.mjs

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath } from "node:url";

// Longer runs (not the committed fixture): FUZZ_COUNT scenarios of FUZZ_OPS
// ops each, seeds offset by FUZZ_SEED_OFFSET, FUZZ_ONLY=1 to leave out the
// scripted ones, FIXTURE_OUT for where to write.
const FUZZ_COUNT = Number(process.env.FUZZ_COUNT ?? 20);
const FUZZ_OPS = Number(process.env.FUZZ_OPS ?? 170);
const FUZZ_SEED_OFFSET = Number(process.env.FUZZ_SEED_OFFSET ?? 0);
const FUZZ_ONLY = process.env.FUZZ_ONLY === "1";

// GameTime.deserialize reads the real clock to keep realtimeSeconds; a fixed
// clock keeps the fixture reproducible (nothing else in the simulation reads it).
globalThis.performance.now = () => 0;

const { runScenario, mulberry32 } = await import("./scenario_runner.mjs");

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");

const P = (o = {}) => ({
    seed: 1234,
    tickRate: 60,
    improvements: { belt: 1, miner: 1, processors: 1, painting: 1 },
    goals: true,
    ...o,
});
const place = (building, x, y, rotation, variant = "default") => ({ op: "place", building, variant, x, y, rotation });
const run = (building, x0, y0, dx, dy, n, rotation, variant = "default") =>
    Array.from({ length: n }, (_, i) => place(building, x0 + dx * i, y0 + dy * i, rotation, variant));
const tick = n => ({ op: "tick", n });
const advance = ms => ({ op: "advance", ms });
const insert = (x, y, item) => ({ op: "insert", x, y, item });
const remove = (x, y) => ({ op: "remove", x, y });
const deliverGoal = (n = 1) => ({ op: "deliverGoal", n });
const unlock = upgrade => ({ op: "unlock", upgrade });
const setLevel = level => ({ op: "setLevel", level });
const save = { op: "save" };
const load = { op: "load" };
const saveLoad = [save, load];
const FRAMES = [16.6, 16.7, 16.7, 33.4, 8.3, 16.6, 100, 16.7, 6.9, 1000, 16.6, 41.2];
const frames = n => Array.from({ length: n }, (_, i) => advance(FRAMES[i % FRAMES.length]));
const rep = (arr, n) => Array.from({ length: n }, (_, i) => arr[i % arr.length]);

const scripted = [];

// A fresh game: just the hub. Save, load, save again (the second dump must
// equal the first apart from time).
scripted.push({ name: "new_game", params: P(), ops: [save, load, tick(30), save, load, save] });

// Miners on the shape patch (x=1..3, y=-10..-8 for seed 1234) feeding the
// hub's top side through belts, a tunnel and a balancer; saved mid-flight
// over and over.
scripted.push({
    name: "miners_to_hub",
    params: P(),
    ops: [
        place("miner", 1, -9, 180),
        place("miner", 2, -9, 180),
        place("miner", 3, -9, 90, "chainable"),
        place("miner", 3, -10, 180, "chainable"),
        ...run("belt", 1, -8, 0, 1, 2, 180),
        ...run("belt", 2, -8, 0, 1, 2, 180),
        place("belt", 4, -9, 180),
        ...run("belt", 4, -8, 0, 1, 2, 180),
        place("underground_belt", 1, -6, 180),
        place("underground_belt", 1, -3, 0), // receiver (base rotation flipped)
        place("balancer", 3, -6, 180),
        ...run("belt", 2, -5, 0, 1, 3, 180),
        ...run("belt", 3, -5, 0, 1, 2, 180),
        ...run("belt", 4, -6, 0, 1, 2, 180),
        tick(200),
        ...saveLoad,
        tick(333),
        ...saveLoad,
        ...frames(40),
        save,
        tick(500),
        load, // back to the last save
        tick(900),
        ...saveLoad,
        tick(300),
    ],
});

const feedBusy = [
    insert(50, 6, "shape:CuCuCuCu"),
    insert(55, 6, "color:green"),
    insert(10, 6, "shape:CuCuCuCu"),
    insert(20, 6, "shape:RuCw--Cw:----Ru--"),
    insert(30, 6, "shape:SuSuSuSu"),
    insert(27, 2, "color:red"),
    insert(40, 6, "color:red"),
    insert(41, 6, "color:blue"),
    tick(20),
];

// Processors part-way through charges, a storage with items, and painters,
// saved while busy (upstream drops ongoing charges, the processor's buffered
// inputs and queued outputs on save; only nextOutputSlot persists).
scripted.push({
    name: "busy_processors",
    params: P({ tickRate: 120 }),
    ops: [
        ...run("belt", 10, 6, 0, -1, 3, 0),
        place("cutter", 10, 3, 0),
        ...run("belt", 10, 2, 0, -1, 2, 0),
        ...run("belt", 11, 2, 0, -1, 2, 0),
        place("storage", 10, -1, 0),
        ...run("belt", 20, 6, 0, -1, 3, 0),
        place("rotator", 20, 3, 0, "ccw"),
        ...run("belt", 20, 2, 0, -1, 2, 0),
        place("stacker", 20, 0, 0),
        place("belt", 21, 1, 0),
        ...run("belt", 20, -1, 0, -1, 2, 0),
        place("trash", 20, -3, 0),
        ...run("belt", 30, 6, 0, -1, 3, 0),
        ...run("belt", 27, 2, 1, 0, 3, 90),
        place("painter", 30, 3, 270),
        ...run("belt", 30, 1, 0, -1, 2, 0),
        place("trash", 30, -1, 0),
        place("painter", 33, 3, 0, "quad"),
        ...run("belt", 40, 6, 0, -1, 3, 0),
        ...run("belt", 41, 6, 0, -1, 3, 0),
        place("mixer", 40, 3, 0),
        ...run("belt", 40, 2, 0, -1, 2, 0),
        place("storage", 40, -1, 0),
        // Tunnels with items in flight (pendingItems).
        ...run("belt", 50, 6, 0, -1, 3, 0),
        place("underground_belt", 50, 3, 0),
        place("underground_belt", 50, -1, 180),
        place("belt", 50, -2, 0),
        place("storage", 50, -4, 0),
        ...run("belt", 55, 6, 0, -1, 3, 0),
        place("underground_belt", 55, 3, 0, "tier2"),
        place("underground_belt", 55, -4, 180, "tier2"),
        ...run("belt", 55, -5, 0, -1, 3, 0),
        ...rep(feedBusy, 9 * 150),
        ...saveLoad,
        tick(5),
        ...saveLoad,
        tick(400),
        ...saveLoad,
        ...rep(feedBusy, 9 * 40),
        save,
        ...rep(feedBusy, 9 * 10),
        load, // back to the last save
        ...rep(feedBusy, 9 * 20),
        ...saveLoad,
    ],
});

// Progress: story levels, rewards, upgrades bought, then freeplay.
scripted.push({
    name: "progress",
    params: P(),
    ops: [
        deliverGoal(30),
        tick(10),
        deliverGoal(40),
        ...saveLoad,
        deliverGoal(70),
        deliverGoal(100),
        unlock("belt"),
        unlock("miner"),
        ...saveLoad,
        setLevel(14),
        deliverGoal(500),
        tick(600),
        ...saveLoad,
        setLevel(26),
        deliverGoal(50000),
        ...saveLoad,
        setLevel(40),
        tick(700),
        ...saveLoad,
        unlock("processors"),
        unlock("painting"),
        ...saveLoad,
    ],
});

// Other tick rates (deltaMs changes; time and budgets after load).
for (const tickRate of [30, 144, 240]) {
    scripted.push({
        name: "tickrate_" + tickRate,
        params: P({ tickRate, seed: 54321 }),
        ops: [
            ...run("belt", -8, 4, 1, 0, 6, 90),
            place("storage", -2, 4, 90),
            ...rep([insert(-8, 4, "shape:CuCuCuCu"), ...frames(3)], 20),
            ...saveLoad,
            ...frames(30),
            ...saveLoad,
            tick(100),
        ],
    });
}

// ------------------------------------------------------------------- fuzz

const BUILDINGS = [
    // [building, variant, weight]
    ["belt", "default", 30],
    ["miner", "default", 5],
    ["miner", "chainable", 4],
    ["cutter", "default", 3],
    ["cutter", "quad", 2],
    ["rotator", "default", 2],
    ["rotator", "ccw", 1],
    ["rotator", "rotate180", 1],
    ["stacker", "default", 2],
    ["mixer", "default", 2],
    ["painter", "default", 2],
    ["painter", "mirrored", 1],
    ["painter", "double", 1],
    ["painter", "quad", 1],
    ["underground_belt", "default", 4],
    ["underground_belt", "tier2", 2],
    ["storage", "default", 3],
    ["balancer", "default", 2],
    ["balancer", "merger", 1],
    ["balancer", "merger-inverse", 1],
    ["balancer", "splitter", 1],
    ["balancer", "splitter-inverse", 1],
    ["trash", "default", 2],
];
const BUILDING_WEIGHT = BUILDINGS.reduce((a, b) => a + b[2], 0);
const ITEMS = [
    "shape:CuCuCuCu",
    "shape:RuRuRuRu",
    "shape:SrSgSbSy",
    "shape:RuCw--Cw:----Ru--",
    "shape:Cu------",
    "color:red",
    "color:blue",
    "color:white",
    "boolean:1",
];
const UPGRADES = ["belt", "miner", "processors", "painting"];
// Around the hub, over the shape patch, over the color patch, open ground.
const AREAS = [
    [-6, -6],
    [0, -11],
    [-10, -10],
    [3, 4],
];

function fuzzScenario(index) {
    const rand = mulberry32(0x5a7e0000 + FUZZ_SEED_OFFSET + index);
    const pick = arr => arr[Math.floor(rand() * arr.length)];
    const pickBuilding = () => {
        let r = rand() * BUILDING_WEIGHT;
        for (const b of BUILDINGS) {
            if ((r -= b[2]) < 0) return b;
        }
        return BUILDINGS[0];
    };
    const [ox, oy] = pick(AREAS);
    const size = 8 + Math.floor(rand() * 4);
    const params = P({ seed: pick([1234, 1234, 7]), tickRate: pick([60, 60, 30, 120, 144]) });
    const ops = [];
    let saved = false;
    for (let i = 0; i < FUZZ_OPS; ++i) {
        const x = ox + Math.floor(rand() * size);
        const y = oy + Math.floor(rand() * size);
        const r = rand();
        if (r < 0.4) {
            const [building, variant] = pickBuilding();
            ops.push(place(building, x, y, pick([0, 90, 180, 270]), variant));
        } else if (r < 0.47) {
            ops.push(remove(x, y));
        } else if (r < 0.66) {
            ops.push(insert(x, y, pick(ITEMS)));
        } else if (r < 0.79) {
            ops.push(tick(1 + Math.floor(rand() * 60)));
        } else if (r < 0.86) {
            ops.push(advance(pick(FRAMES)));
        } else if (r < 0.89) {
            ops.push(deliverGoal(1 + Math.floor(rand() * 60)));
        } else if (r < 0.91) {
            ops.push(unlock(pick(UPGRADES)));
        } else if (r < 0.96 || !saved) {
            ops.push(save);
            saved = true;
        } else {
            ops.push(load);
        }
    }
    ops.push(tick(400), save, load, tick(400));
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
let tickCount = 0;
let saves = 0;
let loads = 0;
for (const s of scenarios) {
    opCount += s.ops.length;
    for (const op of s.ops) {
        if (op.op === "tick" || op.op === "advance") tickCount += op.result;
        if (op.op === "save") saves += 1;
        if (op.op === "load") loads += 1;
    }
}

const out = {
    generator: "tools/oracle/gen_save_fixture.mjs",
    upstream: "fb1717a6878466b7864dbf64934cf9200a6a06da",
    upstreamIntegrityReports: integrityReports,
    scenarios,
};
const outPath = process.env.FIXTURE_OUT ?? pathResolve(repoRoot, "tests/fixtures/save_oracle.json");
mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(outPath, JSON.stringify(out));
console.log(
    `wrote ${scenarios.length} scenarios, ${opCount} ops, ${tickCount} ticks, ${saves} saves, ${loads} loads -> ${outPath}`
);
console.log(`upstream integrity checker flagged ${integrityReports.length} op(s):`);
for (const r of integrityReports.slice(0, 20)) console.log("  " + r);
