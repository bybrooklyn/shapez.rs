// Generates the differential fixture for the wires layer (systems/wire.js,
// wired_pins.js, constant_signal.js, lever.js, logic_gate.js,
// belt_reader.js and filter.js, with the quad painter's wire inputs and the
// storage's and hub's pins), by running REAL upstream code through scripted
// and fuzzed scenarios: wire shapes as neighbours come and go, networks
// across wires, tunnels and pins facing each other, both wire colours,
// conflicts, the stale networks between a change and the next recompute,
// every gate and virtual processor, the reader's throughput, the filter's
// queues, and savegames (in games with the hub, which savegames need).
// Format: see scenario_runner.mjs (ops "signal", "lever", "remove" with a layer).
//
// Output: tests/fixtures/wires_oracle.json (committed; encodes upstream truth)
//
// Usage:
//   SHAPEZ_UPSTREAM=/path/to/upstream node --experimental-transform-types --no-warnings \
//        --import ./tools/oracle/world_register.mjs tools/oracle/gen_wires_fixture.mjs

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runScenario, mulberry32 } from "./scenario_runner.mjs";

// Longer runs (not the committed fixture): FUZZ_COUNT scenarios of FUZZ_OPS
// ops each, seeds offset by FUZZ_SEED_OFFSET, FUZZ_ONLY=1 to leave out the
// scripted ones, FIXTURE_OUT for where to write.
const FUZZ_COUNT = Number(process.env.FUZZ_COUNT ?? 40);
const FUZZ_OPS = Number(process.env.FUZZ_OPS ?? 160);
const FUZZ_SEED_OFFSET = Number(process.env.FUZZ_SEED_OFFSET ?? 0);
const FUZZ_ONLY = process.env.FUZZ_ONLY === "1";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");

const imp = (o = {}) => ({ belt: 1, miner: 1, processors: 1, painting: 1, ...o });
const P = (o = {}) => ({ seed: 1234, tickRate: 60, improvements: imp(), goals: true, wires: true, ...o });

// Rotation 0 = facing up (y-), 90 = right, 180 = down, 270 = left.
const place = (building, x, y, rotation = 0, variant = "default") => ({ op: "place", building, variant, x, y, rotation });
const wire = (x, y, variant = "default") => place("wire", x, y, 0, variant);
const wires = (x0, y0, dx, dy, n, variant = "default") =>
    Array.from({ length: n }, (_, i) => wire(x0 + dx * i, y0 + dy * i, variant));
const belts = (x0, y0, dx, dy, n, rotation) =>
    Array.from({ length: n }, (_, i) => place("belt", x0 + dx * i, y0 + dy * i, rotation));
const tick = n => ({ op: "tick", n });
const insert = (x, y, item) => ({ op: "insert", x, y, item });
const remove = (x, y, layer = "regular") => ({ op: "remove", x, y, layer });
const signal = (x, y, item) => ({ op: "signal", x, y, item });
const lever = (x, y) => ({ op: "lever", x, y });
const save = () => ({ op: "save" });
const load = () => ({ op: "load" });
const ON = "boolean:1";
const OFF = "boolean:0";
const CU = "shape:CuCuCuCu";
const RU = "shape:RuRuRuRu";

const scripted = [];

// A lever drives a display through a wire line; a gap breaks it, a new wire
// mends it; the wire shapes follow their neighbours.
scripted.push({
    name: "lever_to_display",
    params: P(),
    ops: [
        place("lever", 10, 14),
        ...wires(10, 13, 0, -1, 4),
        place("display", 10, 9, 0),
        tick(2),
        lever(10, 14),
        tick(2),
        remove(10, 11, "wires"),
        tick(1),
        lever(10, 14),
        tick(1),
        wire(10, 11),
        wire(11, 11),
        wire(9, 11),
        tick(3),
        lever(10, 14),
        tick(1),
        remove(10, 12, "wires"),
        remove(10, 14),
        tick(2),
    ],
});

// Constant signals into every gate, one value changed at a time; outputs to
// displays.
{
    const ops = [];
    const gates = [
        ["logic_gate", "default"],
        ["logic_gate", "or"],
        ["logic_gate", "xor"],
        ["comparator", "default"],
    ];
    gates.forEach(([b, v], i) => {
        const x = 10 + i * 4;
        ops.push(place("constant_signal", x - 1, 10, 90), place("constant_signal", x + 1, 10, 270));
        ops.push(place(b, x, 10, 0, v), wire(x, 9), place("display", x, 8));
    });
    // not, transistors (left + bottom inputs) and the analyzer (bottom input)
    ops.push(place("constant_signal", 30, 11, 0), place("logic_gate", 30, 10, 0, "not"), wire(30, 9));
    ops.push(place("constant_signal", 33, 10, 90), place("constant_signal", 34, 11, 0));
    ops.push(place("transistor", 34, 10, 0), wire(34, 9));
    ops.push(place("constant_signal", 37, 10, 90), place("constant_signal", 38, 11, 0));
    ops.push(place("transistor", 38, 10, 0, "mirrored"), wire(38, 9), wire(39, 10));
    ops.push(place("constant_signal", 42, 11, 0), place("analyzer", 42, 10, 0), wire(41, 10), wire(43, 10));
    ops.push(tick(2));
    const values = [ON, OFF, null, CU, RU, "color:red", "shape:Cu------", "color:white"];
    const sources = [
        [9, 10], [11, 10], [13, 10], [15, 10], [17, 10], [19, 10], [21, 10], [23, 10],
        [30, 11], [33, 10], [34, 11], [37, 10], [38, 11], [42, 11],
    ];
    let k = 0;
    for (let round = 0; round < 6; ++round) {
        for (const [x, y] of sources) {
            ops.push(signal(x, y, values[(k * 5 + round) % values.length]));
            ++k;
        }
        ops.push(tick(1));
    }
    scripted.push({ name: "gates_and_signals", params: P(), ops });
}

// Virtual processors on shape and colour signals.
{
    const ops = [];
    const procs = ["default", "rotator", "unstacker", "stacker", "painter"];
    procs.forEach((v, i) => {
        const x = 10 + i * 5;
        ops.push(place("constant_signal", x, 11, 0));
        if (v === "stacker" || v === "painter") {
            ops.push(place("constant_signal", x + 1, 10, 270));
        }
        ops.push(place("virtual_processor", x, 10, 0, v));
        ops.push(wire(x, 9), wire(x - 1, 10));
        if (v !== "stacker" && v !== "painter") {
            ops.push(wire(x + 1, 10));
        }
    });
    ops.push(tick(1));
    const shapes = [CU, "shape:CuRuSuWu", "shape:Cu------:--Ru----", "shape:CrCgCbCy", null, "color:red", ON];
    let k = 0;
    for (let round = 0; round < 7; ++round) {
        procs.forEach((v, i) => {
            const x = 10 + i * 5;
            ops.push(signal(x, 11, shapes[(k + round) % shapes.length]));
            if (v === "stacker") ops.push(signal(x + 1, 10, shapes[(k + 2) % shapes.length]));
            if (v === "painter") ops.push(signal(x + 1, 10, ["color:blue", "color:yellow", CU, null][round % 4]));
            ++k;
        });
        ops.push(tick(1));
    }
    scripted.push({ name: "virtual_processors", params: P(), ops });
}

// Two providers on one network: equal values, then a conflict, which a gate
// reading it passes on as nothing.
scripted.push({
    name: "conflicts",
    params: P(),
    ops: [
        place("constant_signal", 10, 12, 0),
        place("constant_signal", 12, 12, 0),
        ...wires(10, 11, 1, 0, 3),
        place("logic_gate", 11, 10, 0, "not"),
        wire(11, 9),
        signal(10, 12, ON),
        signal(12, 12, ON),
        tick(1),
        signal(12, 12, OFF),
        tick(1),
        signal(12, 12, null),
        tick(1),
        signal(10, 12, CU),
        signal(12, 12, CU),
        tick(1),
        signal(12, 12, RU),
        tick(2),
    ],
});

// Tunnels, both wire colours (which don't join each other) and pins that
// face each other directly.
scripted.push({
    name: "tunnels_and_colours",
    params: P(),
    ops: [
        place("constant_signal", 10, 10, 90),
        ...wires(11, 10, 1, 0, 2),
        place("wire_tunnel", 13, 10),
        ...wires(14, 10, 1, 0, 2),
        place("display", 16, 10),
        place("constant_signal", 13, 7, 180),
        wire(13, 8, "second"),
        wire(13, 9, "second"),
        wire(13, 11, "second"),
        wire(13, 12, "second"),
        place("display", 13, 13),
        wire(12, 11, "second"),
        wire(12, 9),
        place("constant_signal", 20, 10, 90),
        place("display", 21, 10),
        place("lever", 21, 11),
        place("logic_gate", 21, 9, 180, "not"),
        signal(10, 10, ON),
        signal(13, 7, CU),
        signal(20, 10, "color:green"),
        tick(2),
        remove(13, 10, "wires"),
        tick(1),
        place("wire_tunnel", 13, 10),
        tick(1),
        remove(13, 9, "wires"),
        wire(13, 9),
        tick(2),
        save(),
        load(),
        tick(2),
    ],
});

// The belt reader counts throughput and reports the last item; the filter
// sends matching items straight on and the rest to the side, queueing two of
// each.
scripted.push({
    name: "reader_and_filter",
    params: P(),
    ops: [
        ...belts(10, 15, 0, -1, 3, 0),
        place("reader", 10, 12, 0),
        ...belts(10, 11, 0, -1, 3, 0),
        wire(11, 12),
        wire(9, 12),
        place("display", 12, 12),
        place("filter", 10, 8, 0),
        place("constant_signal", 9, 8, 90),
        ...belts(10, 7, 0, -1, 3, 0),
        ...belts(11, 7, 0, -1, 2, 0),
        signal(9, 8, CU),
        ...Array.from({ length: 6 }, (_, i) => [insert(10, 15, i % 3 ? CU : RU), tick(20)]).flat(),
        tick(400),
        signal(9, 8, ON),
        insert(10, 15, RU),
        insert(10, 15, CU),
        tick(60),
        signal(9, 8, null),
        insert(10, 15, CU),
        tick(60),
        remove(11, 6),
        ...Array.from({ length: 8 }, () => [insert(10, 15, RU), tick(15)]).flat(),
        tick(200),
        save(),
        load(),
        tick(30),
        { op: "clear", x: 10, y: 8 },
        { op: "clear", x: 10, y: 12 },
        tick(700),
    ],
});

// A miner feeds a reader and a filter for a long run: the reader's
// throughput every ten seconds, the filter's queues filling while an output
// is blocked, one tick at a time.
{
    const steps = n => Array.from({ length: n }, () => tick(1));
    scripted.push({
        name: "reader_filter_miner_feed",
        params: P(),
        ops: [
            place("miner", 2, -9, 0),
            place("miner", 2, -8, 0),
            place("belt", 2, -10, 0),
            place("reader", 2, -11, 0),
            ...belts(2, -12, 0, -1, 2, 0),
            place("filter", 2, -14, 0),
            place("constant_signal", 1, -14, 90),
            ...belts(2, -15, 0, -1, 2, 0),
            place("trash", 2, -17, 0),
            place("belt", 4, -14, 90),
            place("trash", 5, -14, 0),
            wire(3, -11),
            place("display", 4, -11),
            wire(1, -11),
            place("logic_gate", 0, -11, 90, "not"),
            signal(1, -14, CU),
            tick(30),
            ...steps(40),
            tick(700),
            signal(1, -14, ON),
            tick(700),
            signal(1, -14, CU),
            ...steps(40),
            remove(5, -14),
            ...steps(60),
            tick(300),
            remove(2, -17),
            signal(1, -14, ON),
            ...steps(60),
            save(),
            load(),
            ...steps(20),
            place("trash", 5, -14, 0),
            ...steps(30),
            { op: "clear", x: 2, y: -14 },
            ...steps(10),
            tick(1300),
        ],
    });
}

// The quad painter's wire inputs, the storage's and hub's pins (a game with
// the hub).
scripted.push({
    name: "quad_painter_storage_hub",
    params: P(),
    ops: [
        place("painter", 10, 10, 0, "quad"),
        place("constant_signal", 10, 12, 0),
        place("lever", 11, 12),
        place("constant_signal", 12, 12, 0),
        signal(10, 12, ON),
        signal(12, 12, CU),
        ...belts(9, 10, 1, 0, 1, 90),
        ...belts(8, 10, 1, 0, 1, 90),
        ...belts(10, 14, 0, 1, 0, 0),
        tick(2),
        insert(8, 10, CU),
        tick(200),
        lever(11, 12),
        insert(8, 10, CU),
        tick(200),
        place("storage", 20, 10, 0),
        wire(21, 11),
        wire(19, 11),
        place("display", 22, 11),
        ...belts(20, 9, 0, -1, 1, 180),
        ...belts(20, 8, 0, -1, 1, 180),
        insert(20, 8, RU),
        tick(60),
        wire(-3, 0),
        place("display", -4, 0),
        tick(30),
    ],
});

// ------------------------------------------------------------------- fuzz

const BUILDINGS = [
    // [building, variant, weight]
    ["wire", "default", 20],
    ["wire", "second", 6],
    ["wire_tunnel", "default", 3],
    ["constant_signal", "default", 5],
    ["lever", "default", 3],
    ["display", "default", 2],
    ["logic_gate", "default", 2],
    ["logic_gate", "not", 2],
    ["logic_gate", "xor", 1],
    ["logic_gate", "or", 1],
    ["virtual_processor", "default", 1],
    ["virtual_processor", "rotator", 1],
    ["virtual_processor", "unstacker", 1],
    ["virtual_processor", "stacker", 1],
    ["virtual_processor", "painter", 1],
    ["transistor", "default", 1],
    ["transistor", "mirrored", 1],
    ["analyzer", "default", 1],
    ["comparator", "default", 1],
    ["belt", "default", 6],
    ["reader", "default", 2],
    ["filter", "default", 2],
    ["painter", "quad", 1],
    ["storage", "default", 1],
];
const BUILDING_WEIGHT = BUILDINGS.reduce((a, b) => a + b[2], 0);
const SIGNALS = [ON, OFF, null, CU, RU, "shape:Cu------", "shape:CuRu----:Sb------", "color:red", "color:white", "color:uncolored"];
const ITEMS = [CU, RU, "shape:Cu------", "color:red", "color:blue"];

function fuzzScenario(index) {
    const rand = mulberry32(0x31e50000 + FUZZ_SEED_OFFSET + index);
    const pick = arr => arr[Math.floor(rand() * arr.length)];
    const pickBuilding = () => {
        let r = rand() * BUILDING_WEIGHT;
        for (const b of BUILDINGS) {
            if ((r -= b[2]) < 0) return b;
        }
        return BUILDINGS[0];
    };
    const size = 7 + Math.floor(rand() * 4);
    const [ox, oy] = pick([[4, 4], [-12, 3], [6, -14]]);
    const params = P({ seed: pick([1234, 7]), tickRate: pick([60, 30, 144]) });
    const ops = [];
    const tile = () => [ox + Math.floor(rand() * size), oy + Math.floor(rand() * size)];
    let saved = false;
    for (let i = 0; i < FUZZ_OPS; ++i) {
        const [x, y] = tile();
        const r = rand();
        if (r < 0.5) {
            const [building, variant] = pickBuilding();
            ops.push(place(building, x, y, pick([0, 90, 180, 270]), variant));
        } else if (r < 0.56) {
            ops.push(remove(x, y, pick(["regular", "wires", "wires"])));
        } else if (r < 0.68) {
            ops.push(signal(x, y, pick(SIGNALS)));
        } else if (r < 0.72) {
            ops.push(lever(x, y));
        } else if (r < 0.8) {
            ops.push(insert(x, y, pick(ITEMS)));
        } else if (r < 0.97) {
            ops.push(tick(1 + Math.floor(rand() * 30)));
        } else if (!saved) {
            ops.push(save(), load());
            saved = true;
        } else {
            ops.push({ op: "clear", x, y });
        }
    }
    ops.push(tick(120));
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
    generator: "tools/oracle/gen_wires_fixture.mjs",
    upstream: "fb1717a6878466b7864dbf64934cf9200a6a06da",
    upstreamIntegrityReports: integrityReports,
    scenarios,
};
const outPath = process.env.FIXTURE_OUT ?? pathResolve(repoRoot, "tests/fixtures/wires_oracle.json");
mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(outPath, JSON.stringify(out));
console.log(`wrote ${scenarios.length} scenarios, ${opCount} ops -> ${outPath}`);
console.log(`upstream integrity checker flagged ${integrityReports.length} op(s):`);
for (const r of integrityReports) console.log("  " + r);
