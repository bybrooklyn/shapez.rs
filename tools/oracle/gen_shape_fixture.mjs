// Generates a differential-test fixture for shape operations by running the
// REAL upstream `ShapeDefinition` logic (see loader.mjs) over a deterministic,
// seeded set of random shapes and operations.
//
// Output: tests/fixtures/shape_oracle.json  (committed; encodes upstream truth)
//
// Usage:
//   node --import ./tools/oracle/register.mjs tools/oracle/gen_shape_fixture.mjs
//
// Each fixture entry is { op, args..., expect } where `expect` is upstream's
// canonical short key (getHash) or a sentinel ("INVALID" / "EMPTY").

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// `assert` is a global in upstream (window.assert); provide it for Node.
globalThis.assert = (cond, ...msg) => {
    if (!cond) throw new Error("assert failed: " + msg.join(" "));
};

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");
// The pinned upstream checkout: the submodule by default, or SHAPEZ_UPSTREAM
// when the checkout lives elsewhere (e.g. a filesystem without symlinks).
const upstreamRoot = process.env.SHAPEZ_UPSTREAM ?? pathResolve(repoRoot, "upstream/shapez-community-edition");
const shapeModUrl = pathToFileURL(pathResolve(upstreamRoot, "src/js/game/shape_definition.js")).href;
const colorsModUrl = pathToFileURL(pathResolve(upstreamRoot, "src/js/game/colors.js")).href;

const { ShapeDefinition } = await import(shapeModUrl);
const { enumColors, enumColorToShortcode } = await import(colorsModUrl);

const SUB_CODES = ["R", "C", "S", "W"];
const COLOR_CODES = Object.values(enumColorToShortcode); // r g b y p c w u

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
const rand = mulberry32(12345);
const pick = (arr) => arr[Math.floor(rand() * arr.length)];
const randInt = (n) => Math.floor(rand() * n);

// Build a random *valid* short key: 1..4 layers, each layer has >=1 filled quad.
function randomKey() {
    const numLayers = 1 + randInt(4);
    const layers = [];
    for (let l = 0; l < numLayers; l++) {
        let text = "";
        let anyFilled = false;
        for (let q = 0; q < 4; q++) {
            // ~65% chance filled
            if (rand() < 0.65) {
                text += pick(SUB_CODES) + pick(COLOR_CODES);
                anyFilled = true;
            } else {
                text += "--";
            }
        }
        if (!anyFilled) {
            // Force one filled quad.
            const q = randInt(4);
            const code = pick(SUB_CODES) + pick(COLOR_CODES);
            text = text.slice(0, q * 2) + code + text.slice(q * 2 + 2);
        }
        layers.push(text);
    }
    return layers.join(":");
}

const hashOf = (def) => (def.isEntirelyEmpty() ? "EMPTY" : def.getHash());

const entries = [];

// 1) Roundtrip hash + rotations + paints + cuts for many random keys.
const COLOR_NAMES = Object.keys(enumColors);
for (let i = 0; i < 4000; i++) {
    const key = randomKey();
    const def = ShapeDefinition.fromShortKey(key);

    entries.push({ op: "hash", key, expect: def.getHash() });
    entries.push({ op: "valid", key, expect: "true" });
    entries.push({ op: "rotate_cw", key, expect: hashOf(def.cloneRotateCW()) });
    entries.push({ op: "rotate_ccw", key, expect: hashOf(def.cloneRotateCCW()) });
    entries.push({ op: "rotate_180", key, expect: hashOf(def.cloneRotate180()) });

    // A random cut (subset of quadrants).
    const quads = [0, 1, 2, 3].filter(() => rand() < 0.5);
    entries.push({
        op: "cut",
        key,
        quads,
        expect: hashOf(def.cloneFilteredByQuadrants(quads)),
    });

    // Standard cutter halves.
    entries.push({ op: "cut", key, quads: [0, 1], expect: hashOf(def.cloneFilteredByQuadrants([0, 1])) });
    entries.push({ op: "cut", key, quads: [2, 3], expect: hashOf(def.cloneFilteredByQuadrants([2, 3])) });

    // Paint with a random color.
    const color = pick(COLOR_NAMES);
    entries.push({ op: "paint", key, color, expect: hashOf(def.cloneAndPaintWith(color)) });

    // Paint with 4 colors.
    const c4 = [pick(COLOR_NAMES), pick(COLOR_NAMES), pick(COLOR_NAMES), pick(COLOR_NAMES)];
    entries.push({ op: "paint4", key, colors: c4, expect: hashOf(def.cloneAndPaintWith4Colors(c4)) });
}

// 2) Stacking: random pairs.
for (let i = 0; i < 3000; i++) {
    const bottom = randomKey();
    const top = randomKey();
    const defB = ShapeDefinition.fromShortKey(bottom);
    const defT = ShapeDefinition.fromShortKey(top);
    entries.push({ op: "stack", bottom, top, expect: hashOf(defB.cloneAndStackWith(defT)) });
}

// 3) Explicit invalid keys (isValidShortKey must agree).
const invalids = [
    "",
    "CuCuCu",
    "CuCuCuCuX",
    "XuCuCuCu",
    "CxCuCuCu",
    "C-CuCuCu",
    "--------",
    "CuCuCuCu:--------",
    "CuCuCuCu:CuCuCuCu:CuCuCuCu:CuCuCuCu:CuCuCuCu",
    ":",
    "Cu Cu Cu",
];
for (const key of invalids) {
    entries.push({ op: "valid", key, expect: ShapeDefinition.isValidShortKey(key) ? "true" : "false" });
}

const outPath = pathResolve(repoRoot, "tests/fixtures/shape_oracle.json");
mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(
    outPath,
    JSON.stringify(
        {
            _comment:
                "Generated by tools/oracle/gen_shape_fixture.mjs from upstream shape_definition.js @ fb1717a. Do not edit by hand.",
            upstream_commit: "fb1717a6878466b7864dbf64934cf9200a6a06da",
            count: entries.length,
            entries,
        },
        null,
        0
    ) + "\n"
);
console.log(`Wrote ${entries.length} oracle entries to ${outPath}`);
