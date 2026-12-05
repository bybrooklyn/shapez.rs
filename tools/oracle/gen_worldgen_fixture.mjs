// Generates a differential-test fixture for world generation (lower/resource
// layer) by running the EXACT upstream algorithm from `map_chunk.js` in V8.
//
// The generation methods below are copied verbatim from
// src/js/game/map_chunk.js (@ fb1717a), with only these faithful adaptations:
//   * `this.lowerLayer[x][y]` is a flat 16x16 grid of item tokens;
//   * `this.root.shapeDefinitionMgr.*` calls are replaced by inline short-key
//     construction — getDefinitionFromSimpleShapes(subs) is a single uncolored
//     layer, and getShapeItemFromShortKey(k) is just k (verified against
//     shape_definition_manager.js);
//   * `globalConfig.mapChunkSize` is inlined as 16;
//   * the patch list keeps `pos` (null where upstream divides by zero), the
//     item token and the size, for the map overview.
// The RNG is the verbatim Alea (proven bit-exact in rng_oracle).
//
// Output: tests/fixtures/worldgen_oracle.json  (committed)
//   Each entry: { seed, cx, cy, tiles: { "x,y": "red" | "CuCuCuCu" | ... } }

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath } from "node:url";

const MAP_CHUNK_SIZE = 16;

// --- verbatim Alea (see gen_rng_fixture.mjs / upstream rng.ts) ---
class Alea {
    n = 0xefc8249d;
    c = 1;
    constructor(seed) {
        this.s0 = this.mash(" ");
        this.s1 = this.mash(" ");
        this.s2 = this.mash(" ");
        this.s0 -= this.mash(seed);
        if (this.s0 < 0) this.s0 += 1;
        this.s1 -= this.mash(seed);
        if (this.s1 < 0) this.s1 += 1;
        this.s2 -= this.mash(seed);
        if (this.s2 < 0) this.s2 += 1;
    }
    next() {
        const t = 2091639 * this.s0 + this.c * 2.3283064365386963e-10;
        this.s0 = this.s1;
        this.s1 = this.s2;
        return (this.s2 = t - (this.c = t | 0));
    }
    mash(data) {
        for (let i = 0; i < data.length; i++) {
            this.n += data.charCodeAt(i);
            let h = 0.02519603282416938 * this.n;
            this.n = h >>> 0;
            h -= this.n;
            h *= this.n;
            this.n = h >>> 0;
            h -= this.n;
            this.n += h * 0x100000000;
        }
        return (this.n >>> 0) * 2.3283064365386963e-10;
    }
    choice(array) {
        return array[this.nextIntRange(0, array.length)];
    }
    nextIntRange(min, max) {
        return Math.floor(this.next() * (max - min) + min);
    }
    nextRange(min, max) {
        return this.next() * (max - min) + min;
    }
}

const clamp = (v, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, v));

// enumColors / enumSubShape shortcodes (colors.js, shape_definition.js)
const COLOR_NAME = { red: "red", green: "green", blue: "blue" };
const SUB = { rect: "R", circle: "C", star: "S", windmill: "W" };

function simpleShapeKey(subs) {
    // single layer, uncolored ("u")
    return subs.map((s) => SUB[s] + "u").join("");
}

class MapChunk {
    constructor(seed, x, y) {
        this.seed = seed;
        this.x = x;
        this.y = y;
        this.lowerLayer = Array.from({ length: MAP_CHUNK_SIZE }, () => new Array(MAP_CHUNK_SIZE).fill(null));
        this.patches = [];
        this.generateLowerLayer();
    }

    internalGeneratePatch(rng, patchSize, item, overrideX = null, overrideY = null) {
        let patchX = rng.nextIntRange(Math.ceil(patchSize / 2 + 3), MAP_CHUNK_SIZE - Math.ceil(patchSize / 2 + 3) - 1);
        let patchY = rng.nextIntRange(Math.ceil(patchSize / 2 + 3), MAP_CHUNK_SIZE - Math.ceil(patchSize / 2 + 3) - 1);
        if (overrideX !== null) patchX = overrideX;
        if (overrideY !== null) patchY = overrideY;

        const avgPos = { x: 0, y: 0 };
        let patchesDrawn = 0;
        const numCircles = patchSize;
        for (let i = 0; i <= numCircles; ++i) {
            const circleRadius = Math.min(1 + i, patchSize);
            const circleRadiusSquare = circleRadius * circleRadius;
            const circleOffsetRadius = (numCircles - i) / 2 + 2;
            const circleScaleX = rng.nextRange(0.9, 1.1);
            const circleScaleY = rng.nextRange(0.9, 1.1);
            const circleX = patchX + rng.nextIntRange(-circleOffsetRadius, circleOffsetRadius);
            const circleY = patchY + rng.nextIntRange(-circleOffsetRadius, circleOffsetRadius);
            for (let dx = -circleRadius * circleScaleX - 2; dx <= circleRadius * circleScaleX + 2; ++dx) {
                for (let dy = -circleRadius * circleScaleY - 2; dy <= circleRadius * circleScaleY + 2; ++dy) {
                    const x = Math.round(circleX + dx);
                    const y = Math.round(circleY + dy);
                    if (x >= 0 && x < MAP_CHUNK_SIZE && y >= 0 && y <= MAP_CHUNK_SIZE) {
                        const originalDx = dx / circleScaleX;
                        const originalDy = dy / circleScaleY;
                        if (originalDx * originalDx + originalDy * originalDy <= circleRadiusSquare) {
                            // Verbatim: y === MAP_CHUNK_SIZE writes a phantom
                            // slot past the column's end (JS arrays grow).
                            if (!this.lowerLayer[x][y]) {
                                this.lowerLayer[x][y] = item;
                                ++patchesDrawn;
                                avgPos.x += x;
                                avgPos.y += y;
                            }
                        }
                    }
                }
            }
        }
        const pos = patchesDrawn > 0 ? [avgPos.x / patchesDrawn, avgPos.y / patchesDrawn] : null;
        this.patches.push({ pos, item, size: patchSize });
    }

    internalGenerateColorPatch(rng, colorPatchSize, distanceToOriginInChunks) {
        let availableColors = ["red", "green"];
        if (distanceToOriginInChunks > 2) availableColors.push("blue");
        this.internalGeneratePatch(rng, colorPatchSize, COLOR_NAME[rng.choice(availableColors)]);
    }

    internalGenerateShapePatch(rng, shapePatchSize, distanceToOriginInChunks) {
        let subShapes = null;
        let weights = {
            rect: 100,
            circle: Math.round(50 + clamp(distanceToOriginInChunks * 2, 0, 50)),
            star: Math.round(20 + clamp(distanceToOriginInChunks, 0, 30)),
            windmill: Math.round(6 + clamp(distanceToOriginInChunks / 2, 0, 20)),
        };
        if (distanceToOriginInChunks < 7) {
            weights.star = 0;
            weights.windmill = 0;
        }
        if (distanceToOriginInChunks < 10) {
            const subShape = this.internalGenerateRandomSubShape(rng, weights);
            subShapes = [subShape, subShape, subShape, subShape];
        } else if (distanceToOriginInChunks < 15) {
            const subShapeA = this.internalGenerateRandomSubShape(rng, weights);
            const subShapeB = this.internalGenerateRandomSubShape(rng, weights);
            subShapes = [subShapeA, subShapeA, subShapeB, subShapeB];
        } else {
            subShapes = [
                this.internalGenerateRandomSubShape(rng, weights),
                this.internalGenerateRandomSubShape(rng, weights),
                this.internalGenerateRandomSubShape(rng, weights),
                this.internalGenerateRandomSubShape(rng, weights),
            ];
        }
        let windmillCount = 0;
        for (let i = 0; i < subShapes.length; ++i) {
            if (subShapes[i] === "windmill") ++windmillCount;
        }
        if (windmillCount > 1) {
            subShapes[0] = "rect";
            subShapes[1] = "rect";
        }
        this.internalGeneratePatch(rng, shapePatchSize, simpleShapeKey(subShapes));
    }

    internalGenerateRandomSubShape(rng, weights) {
        const sum = Object.values(weights).reduce((a, b) => a + b, 0);
        const chosenNumber = rng.nextIntRange(0, sum - 1);
        let accumulated = 0;
        for (const key in weights) {
            const weight = weights[key];
            if (accumulated + weight > chosenNumber) {
                return key;
            }
            accumulated += weight;
        }
        return "circle";
    }

    generateLowerLayer() {
        const rng = new Alea(this.x + "|" + this.y + "|" + this.seed);
        if (this.generatePredefined(rng)) return;
        const cx = this.x + 0.5;
        const cy = this.y + 0.5;
        const distanceToOriginInChunks = Math.round(Math.sqrt(cx * cx + cy * cy));
        this.generatePatches(rng, distanceToOriginInChunks);
    }

    generatePatches(rng, distanceToOriginInChunks) {
        const colorPatchChance = 0.9 - clamp(distanceToOriginInChunks / 25, 0, 1) * 0.5;
        if (rng.next() < colorPatchChance / 4) {
            const colorPatchSize = Math.max(2, Math.round(1 + clamp(distanceToOriginInChunks / 8, 0, 4)));
            this.internalGenerateColorPatch(rng, colorPatchSize, distanceToOriginInChunks);
        }
        const shapePatchChance = 0.9 - clamp(distanceToOriginInChunks / 25, 0, 1) * 0.5;
        if (rng.next() < shapePatchChance / 4) {
            const shapePatchSize = Math.max(2, Math.round(1 + clamp(distanceToOriginInChunks / 8, 0, 4)));
            this.internalGenerateShapePatch(rng, shapePatchSize, distanceToOriginInChunks);
        }
    }

    generatePredefined(rng) {
        if (this.x === 0 && this.y === 0) {
            this.internalGeneratePatch(rng, 2, "red", 7, 7);
            return true;
        }
        if (this.x === -1 && this.y === 0) {
            this.internalGeneratePatch(rng, 2, "CuCuCuCu", MAP_CHUNK_SIZE - 9, 7);
            return true;
        }
        if (this.x === 0 && this.y === -1) {
            this.internalGeneratePatch(rng, 2, "RuRuRuRu", 5, MAP_CHUNK_SIZE - 7);
            return true;
        }
        if (this.x === -1 && this.y === -1) {
            this.internalGeneratePatch(rng, 2, "green");
            return true;
        }
        if (this.x === 5 && this.y === -2) {
            this.internalGeneratePatch(rng, 2, "SuSuSuSu", 5, MAP_CHUNK_SIZE - 7);
            return true;
        }
        return false;
    }

    tiles() {
        const t = {};
        for (let x = 0; x < MAP_CHUNK_SIZE; x++) {
            for (let y = 0; y < MAP_CHUNK_SIZE; y++) {
                if (this.lowerLayer[x][y]) t[x + "," + y] = this.lowerLayer[x][y];
            }
        }
        return t;
    }
}

const entries = [];
const seeds = [1, 12345, 999, 777, 2024];
// Cover predefined chunks, near chunks (shape-only), mid and far chunks.
const chunks = [];
for (let cx = -3; cx <= 5; cx++) {
    for (let cy = -3; cy <= 5; cy++) {
        chunks.push([cx, cy]);
    }
}
// A few far chunks to exercise the >=15 mixed-shape branch.
for (const [cx, cy] of [[20, 0], [0, 18], [14, 14], [-16, -16], [30, -5]]) {
    chunks.push([cx, cy]);
}
// Far chunks have the largest patches, which can reach past the bottom row
// (upstream's phantom y === 16 slot, which shifts a patch's mean position).
for (let i = 0; i < 40; i++) {
    chunks.push([40 + i, -2 * i]);
}

for (const seed of seeds) {
    for (const [cx, cy] of chunks) {
        const chunk = new MapChunk(seed, cx, cy);
        entries.push({ seed, cx, cy, tiles: chunk.tiles(), patches: chunk.patches });
    }
}

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");
const outPath = pathResolve(repoRoot, "tests/fixtures/worldgen_oracle.json");
mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(
    outPath,
    JSON.stringify({
        _comment: "Generated by tools/oracle/gen_worldgen_fixture.mjs from upstream map_chunk.js @ fb1717a.",
        count: entries.length,
        entries,
    }) + "\n"
);
console.log(`Wrote ${entries.length} chunk entries to ${outPath}`);
