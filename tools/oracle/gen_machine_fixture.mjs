// Generates the differential fixture for the game tick loop and the item
// machinery: item ejectors/acceptors, underground belts, storage output,
// miners and the basic item processors (cutter, rotator, stacker, mixer,
// painter), by running REAL upstream code through scripted and fuzzed
// scenarios. Format: see scenario_runner.mjs.
//
// Output: tests/fixtures/machine_oracle.json (committed; encodes upstream truth)
//
// Usage:
//   SHAPEZ_UPSTREAM=/path/to/upstream node --experimental-transform-types --no-warnings \
//        --import ./tools/oracle/world_register.mjs tools/oracle/gen_machine_fixture.mjs

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runScenario, mulberry32 } from "./scenario_runner.mjs";

// Longer runs (not the committed fixture): FUZZ_COUNT scenarios of FUZZ_OPS
// ops each, seeds offset by FUZZ_SEED_OFFSET, FUZZ_ONLY=1 to leave out the
// scripted ones, FIXTURE_OUT for where to write.
const FUZZ_COUNT = Number(process.env.FUZZ_COUNT ?? 40);
const FUZZ_OPS = Number(process.env.FUZZ_OPS ?? 150);
const FUZZ_SEED_OFFSET = Number(process.env.FUZZ_SEED_OFFSET ?? 0);
const FUZZ_ONLY = process.env.FUZZ_ONLY === "1";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");

const imp = (o = {}) => ({ belt: 1, miner: 1, processors: 1, painting: 1, ...o });
const P = (o = {}) => ({ seed: 1234, tickRate: 60, improvements: imp(), ...o });

// Rotation 0 = facing up (y-), 90 = right, 180 = down, 270 = left.
const place = (building, x, y, rotation, variant = "default") => ({ op: "place", building, variant, x, y, rotation });
const up = (x, yFrom, yTo) => {
    const ops = [];
    for (let y = yFrom; y >= yTo; --y) ops.push(place("belt", x, y, 0));
    return ops;
};
const right = (xFrom, xTo, y) => {
    const ops = [];
    for (let x = xFrom; x <= xTo; ++x) ops.push(place("belt", x, y, 90));
    return ops;
};
const down = (x, yFrom, yTo) => {
    const ops = [];
    for (let y = yFrom; y <= yTo; ++y) ops.push(place("belt", x, y, 180));
    return ops;
};
const tick = n => ({ op: "tick", n });
const advance = ms => ({ op: "advance", ms });
const insert = (x, y, item) => ({ op: "insert", x, y, item });
const remove = (x, y) => ({ op: "remove", x, y });
const clear = (x, y) => ({ op: "clear", x, y });
// Realistic frame times (ms), including hitches that hit the budget clamp.
const FRAMES = [16.6, 16.7, 16.7, 33.4, 8.3, 16.6, 100, 16.7, 6.9, 1000, 16.6, 41.2];
const frames = n => Array.from({ length: n }, (_, i) => advance(FRAMES[i % FRAMES.length]));
const feed = (x, y, items, every) => items.flatMap(item => [insert(x, y, item), tick(every)]);
const rep = (arr, n) => Array.from({ length: n }, (_, i) => arr[i % arr.length]);
// Many short steps, so transient states (items in tunnels, chain buffers,
// charges in flight) are compared along the way, not only at the end.
const steps = (count, n) => Array.from({ length: count }, () => tick(n));

const scripted = [];

// Miners on the shape patch at x=1..3, y=-10..-8 (seed 1234) into a storage.
scripted.push({
    name: "miner_belt_storage",
    params: P(),
    ops: [place("miner", 2, -8, 0), ...up(2, -9, -14), place("storage", 2, -16, 0), ...frames(240), tick(600)],
});

// A miner ejecting straight into a storage acceptor (no belt), plus storage
// output onto a belt that leads into a second storage.
scripted.push({
    name: "miner_into_storage_then_storage_output",
    params: P({ tickRate: 120 }),
    ops: [
        place("storage", 1, -12, 0), // acceptors at (1,-11),(2,-11) from below
        place("miner", 1, -10, 0),
        place("miner", 2, -10, 0),
        tick(900),
        ...up(1, -13, -16), // storage ejects up from (1,-12) into (1,-13)
        place("storage", 1, -19, 0),
        tick(900),
        remove(2, -10),
        tick(300),
    ],
});

// Chainable miners in a row pass items along; the last one ejects to a belt.
scripted.push({
    name: "chained_miners",
    params: P({ improvements: imp({ miner: 3 }) }),
    ops: [
        place("miner", 1, -9, 90, "chainable"),
        place("miner", 2, -9, 90, "chainable"),
        place("miner", 3, -9, 90, "chainable"),
        ...right(4, 8, -9),
        place("storage", 9, -10, 90),
        tick(400),
        remove(2, -9),
        tick(200),
        place("miner", 2, -9, 90, "chainable"),
        tick(400),
        remove(5, -9),
        tick(300),
        place("belt", 5, -9, 90),
        tick(300),
    ],
});

// The mass selector's clear (B): a belt path drops all its items, a
// machine drops its inputs and charges, a miner its chain buffer, a
// storage keeps its contents.
scripted.push({
    name: "mass_select_clear",
    params: P(),
    ops: [
        ...up(30, 4, 1),
        place("cutter", 30, 0, 0),
        ...up(30, -1, -2),
        ...up(31, -1, -2), // no storage yet: the outputs back up into the cutter
        ...feed(30, 4, rep(["shape:CuCuCuCu", "shape:RuRgRbRw"], 8), 8),
        clear(30, 3),
        ...feed(30, 4, rep(["shape:CuCuCuCu", "shape:RuRgRbRw"], 16), 8),
        tick(200),
        clear(30, 0),
        tick(30),
        clear(30, -1),
        tick(30),
        place("storage", 30, -4, 0),
        tick(400),
        clear(30, -4),
        tick(100),
        place("miner", 40, -8, 90, "chainable"),
        place("miner", 41, -8, 90, "chainable"),
        ...right(42, 44, -8),
        tick(250),
        clear(41, -8),
        clear(42, -8),
        tick(200),
    ],
});

// Cutter (half and quad) fed from a belt.
scripted.push({
    name: "cutter_half",
    params: P(),
    ops: [
        ...up(0, 4, 1),
        place("cutter", 0, 0, 0), // tiles (0,0),(1,0); outputs to (0,-1),(1,-1)
        ...up(0, -1, -2),
        ...up(1, -1, -2),
        place("storage", 0, -4, 0),
        ...feed(0, 4, rep(["shape:CuCuCuCu", "shape:RuRgRbRw", "shape:Cu------", "shape:--Ru--Ru:CgCgCgCg"], 24), 30),
        tick(900),
    ],
});
scripted.push({
    name: "cutter_quad_one_output_blocked",
    params: P({ improvements: imp({ processors: 2.5, belt: 2 }) }),
    ops: [
        ...up(10, 4, 1),
        place("cutter", 10, 0, 0, "quad"), // tiles x=10..13
        ...up(10, -1, -3),
        ...up(11, -1, -3),
        ...up(12, -1, -3), // x=13 output has no belt: the quad blocks
        place("storage", 10, -5, 0),
        place("storage", 12, -5, 0),
        ...feed(10, 4, rep(["shape:CuCuCuCu", "shape:SrSgSbSy"], 16), 20),
        tick(400),
        ...up(13, -1, -3),
        tick(600),
    ],
});

// Three rotator variants in series.
scripted.push({
    name: "rotators_in_series",
    params: P({ tickRate: 30 }),
    ops: [
        ...up(20, 6, 4),
        place("rotator", 20, 3, 0),
        ...up(20, 2, 2),
        place("rotator", 20, 1, 0, "ccw"),
        ...up(20, 0, 0),
        place("rotator", 20, -1, 0, "rotate180"),
        ...up(20, -2, -3),
        place("storage", 20, -5, 0),
        ...feed(20, 6, rep(["shape:CrRgSbWu", "shape:Cu------", "shape:--Ru--Ru"], 18), 25),
        tick(600),
    ],
});

// Stacker with two inputs, and a mixer with color inputs.
scripted.push({
    name: "stacker_and_mixer",
    params: P(),
    ops: [
        ...up(30, 4, 1),
        ...up(31, 4, 1),
        place("stacker", 30, 0, 0),
        ...up(30, -1, -2),
        place("storage", 30, -4, 0),
        ...up(40, 4, 1),
        ...up(41, 4, 1),
        place("mixer", 40, 0, 0),
        ...up(40, -1, -2),
        place("storage", 40, -4, 0),
        ...rep(
            [
                insert(30, 4, "shape:Cu------"),
                insert(31, 4, "shape:--Ru----"),
                insert(40, 4, "color:red"),
                insert(41, 4, "color:green"),
                tick(13),
                insert(30, 4, "shape:CuCuCuCu"),
                insert(31, 4, "shape:CuCuCuCu:RuRuRuRu"),
                insert(40, 4, "color:blue"),
                insert(41, 4, "color:blue"),
                tick(29),
            ],
            200
        ),
        tick(1200),
    ],
});

// Painters: regular, mirrored and double.
scripted.push({
    name: "painters",
    params: P({ improvements: imp({ painting: 2 }) }),
    ops: [
        // Regular painter at (50,0): shape from the left, color from above.
        ...right(46, 49, 0),
        ...down(51, -3, -1),
        place("painter", 50, 0, 0),
        ...right(52, 54, 0),
        place("storage", 55, 0, 90),
        // Mirrored at (50,10): color from below.
        ...right(46, 49, 10),
        place("belt", 51, 13, 0),
        place("belt", 51, 12, 0),
        place("belt", 51, 11, 0),
        place("painter", 50, 10, 0, "mirrored"),
        ...right(52, 54, 10),
        place("storage", 55, 10, 90),
        // Double at (50,20): two shapes from the left, color from above.
        ...right(46, 49, 20),
        ...right(46, 49, 21),
        ...down(51, 17, 19),
        place("painter", 50, 20, 0, "double"),
        ...right(52, 54, 20),
        place("storage", 55, 20, 90),
        ...rep(
            [
                insert(46, 0, "shape:CuCuCuCu"),
                insert(51, -3, "color:red"),
                insert(46, 10, "shape:RuRu----"),
                insert(51, 13, "color:cyan"),
                insert(46, 20, "shape:SuSuSuSu"),
                insert(46, 21, "shape:WuWuWuWu:Cu------"),
                insert(51, 17, "color:yellow"),
                tick(37),
            ],
            150
        ),
        tick(1500),
    ],
});

// Quad painter: without wires it only takes the shape and never paints.
scripted.push({
    name: "quad_painter_without_wires",
    params: P(),
    ops: [
        ...up(60, 4, 1),
        place("painter", 60, 0, 0, "quad"),
        ...feed(60, 4, rep(["shape:CuCuCuCu"], 6), 20),
        tick(300),
    ],
});

// Underground belts: both tiers, smart placement removing belts and tunnels,
// a full tunnel, and removing the receiver mid-flight.
scripted.push({
    name: "underground_belts",
    params: P(),
    ops: [
        ...right(-30, -26, 20),
        place("underground_belt", -25, 20, 90),
        ...right(-24, -22, 20), // obsolete belts, removed by smart placement
        place("underground_belt", -21, 20, 270), // receiver (base rotation flipped)
        ...right(-20, -18, 20),
        place("storage", -17, 20, 90),
        ...feed(-30, 20, rep(["shape:CuCuCuCu"], 40), 6),
        ...steps(40, 7),
        remove(-21, 20),
        tick(60),
        place("underground_belt", -21, 20, 270),
        ...steps(30, 7),
        // Tier 2 over 8 tiles with a double tunnel in between (removed).
        ...right(-30, -27, 30),
        place("underground_belt", -26, 30, 90, "tier2"),
        place("underground_belt", -24, 30, 90, "tier2"),
        place("underground_belt", -23, 30, 270, "tier2"),
        place("underground_belt", -18, 30, 270, "tier2"),
        ...right(-17, -16, 30),
        ...feed(-30, 30, rep(["shape:SuSuSuSu"], 50), 4),
        ...steps(40, 10),
        place("storage", -15, 30, 90),
        ...steps(60, 10),
    ],
});

// Five chained miners (10 items/s, more than a belt carries) feeding a
// full-range tunnel whose exit is blocked at first, so the receiver's queue
// fills to its limit; then a belt and storage drain it.
for (const [name, variant, tickRate, improvements] of [
    ["tunnel_backpressure", "default", 60, imp({ miner: 5 })],
    ["tunnel_backpressure_tier2_144hz", "tier2", 144, imp({ miner: 5, belt: 2 })],
]) {
    const range = variant === "tier2" ? 9 : 5;
    const exitY = -13 - range;
    scripted.push({
        name,
        params: P({ tickRate, improvements }),
        ops: [
            ...[-6, -7, -8, -9, -10].map(y => place("miner", 5, y, 0, "chainable")),
            ...up(5, -11, -12),
            place("underground_belt", 5, -13, 0, variant),
            place("underground_belt", 5, exitY, 180, variant), // becomes the receiver
            ...steps(60, 10),
            place("belt", 5, exitY - 1, 0),
            place("storage", 5, exitY - 3, 0),
            ...steps(60, 10),
            remove(5, -13),
            ...steps(20, 10),
        ],
    });
}

// A long chain of chainable miners whose last miner is blocked at first, so
// the chain buffers fill to their limit; then the exit is opened.
scripted.push({
    name: "miner_chain_buffers",
    params: P({ improvements: imp({ miner: 4 }) }),
    ops: [
        place("miner", 5, -7, 0, "chainable"),
        place("miner", 5, -8, 0, "chainable"),
        place("miner", 5, -9, 0, "chainable"),
        place("miner", 5, -10, 0, "chainable"),
        place("storage", 4, -13, 0), // blocks nothing yet: (5,-11) is empty
        ...steps(40, 15),
        ...up(5, -11, -11),
        ...steps(40, 15),
        remove(5, -8),
        ...steps(10, 15),
        place("miner", 5, -8, 0, "chainable"),
        ...steps(20, 15),
    ],
});

// Tick-rate and upgrade variations of a miner -> cutter -> rotator line, driven
// by real frame times through GameTime.performTicks.
for (const [name, tickRate, improvements] of [
    ["line_30hz", 30, imp()],
    ["line_144hz_upgraded", 144, imp({ belt: 2.5, miner: 4, processors: 3 })],
    ["line_240hz", 240, imp({ belt: 5.5, miner: 1.5, processors: 6.5 })],
    ["line_10hz", 10, imp({ belt: 3 })],
]) {
    scripted.push({
        name,
        params: P({ tickRate, improvements }),
        ops: [
            place("miner", 2, -8, 0),
            ...up(2, -9, -11),
            place("cutter", 2, -12, 0),
            ...up(2, -13, -13),
            place("rotator", 2, -14, 0),
            ...up(2, -15, -16),
            place("storage", 2, -18, 0),
            ...up(3, -13, -16),
            place("storage", 4, -18, 0), // not connected: (3,-17) is empty
            ...frames(300),
            { op: "improve", key: "belt", value: improvements.belt * 2 },
            { op: "improve", key: "processors", value: improvements.processors + 1 },
            ...frames(300),
        ],
    });
}

// ------------------------------------------------------------------ fuzzed

const ITEMS = [
    "shape:CuCuCuCu",
    "shape:RuRgRbRw",
    "shape:Sr------:--Cg----",
    "shape:--Wy--Wy",
    "color:red",
    "color:green",
    "color:blue",
    "color:white",
];
const BUILDINGS = [
    ["belt", "default", 30],
    ["miner", "default", 5],
    ["miner", "chainable", 5],
    ["cutter", "default", 4],
    ["cutter", "quad", 2],
    ["rotator", "default", 3],
    ["rotator", "ccw", 2],
    ["rotator", "rotate180", 2],
    ["stacker", "default", 3],
    ["mixer", "default", 3],
    ["painter", "default", 3],
    ["painter", "mirrored", 2],
    ["painter", "double", 2],
    ["painter", "quad", 1],
    ["underground_belt", "default", 5],
    ["underground_belt", "tier2", 3],
    ["storage", "default", 3],
];
const BUILDING_WEIGHT = BUILDINGS.reduce((a, b) => a + b[2], 0);
// Areas over resource patches (seed 1234) and over empty ground.
const AREAS = [
    [0, -11],
    [4, -11],
    [-10, -10],
    [3, 4],
    [-13, 2],
    [14, 14],
];

function fuzzScenario(index) {
    const rand = mulberry32(0xa11ce000 + FUZZ_SEED_OFFSET + index);
    const pick = arr => arr[Math.floor(rand() * arr.length)];
    const pickBuilding = () => {
        let r = rand() * BUILDING_WEIGHT;
        for (const b of BUILDINGS) {
            if ((r -= b[2]) < 0) return b;
        }
        return BUILDINGS[0];
    };
    const [ox, oy] = pick(AREAS);
    const size = 7 + Math.floor(rand() * 4);
    const params = P({
        tickRate: pick([60, 60, 60, 30, 120, 144, 240]),
        improvements: imp({
            belt: pick([1, 1, 1.5, 3]),
            miner: pick([1, 1, 2, 5]),
            processors: pick([1, 1, 1.5, 4]),
            painting: pick([1, 2]),
        }),
    });
    const ops = [];
    for (let i = 0; i < FUZZ_OPS; ++i) {
        const x = ox + Math.floor(rand() * size);
        const y = oy + Math.floor(rand() * size);
        const r = rand();
        if (r < 0.45) {
            const [building, variant] = pickBuilding();
            ops.push(place(building, x, y, pick([0, 90, 180, 270]), variant));
        } else if (r < 0.55) {
            ops.push(remove(x, y));
        } else if (r < 0.75) {
            ops.push(insert(x, y, pick(ITEMS)));
        } else if (r < 0.9) {
            ops.push(tick(1 + Math.floor(rand() * 60)));
        } else {
            ops.push(advance(pick(FRAMES)));
        }
    }
    ops.push(tick(600));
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
for (const s of scenarios) {
    opCount += s.ops.length;
    for (const op of s.ops) if (op.op === "tick" || op.op === "advance") tickCount += op.result;
}

const out = {
    generator: "tools/oracle/gen_machine_fixture.mjs",
    upstream: "fb1717a6878466b7864dbf64934cf9200a6a06da",
    upstreamIntegrityReports: integrityReports,
    scenarios,
};
const outPath = process.env.FIXTURE_OUT ?? pathResolve(repoRoot, "tests/fixtures/machine_oracle.json");
mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(outPath, JSON.stringify(out));
console.log(`wrote ${scenarios.length} scenarios, ${opCount} ops, ${tickCount} ticks -> ${outPath}`);
console.log(`upstream integrity checker flagged ${integrityReports.length} op(s):`);
for (const r of integrityReports.slice(0, 20)) console.log("  " + r);
