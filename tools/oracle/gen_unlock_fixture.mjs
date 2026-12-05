// Generates the differential fixture for which buildings and variants the
// toolbar and placer offer: MetaBuilding.getIsUnlocked(root) and
// getAvailableVariants(root) from REAL upstream code, for the reward set
// after each story level and for random reward sets.
//
// Output: tests/fixtures/unlock_oracle.json (committed; encodes upstream truth)
//
// Usage:
//   SHAPEZ_UPSTREAM=/path/to/upstream node --experimental-transform-types --no-warnings \
//        --import ./tools/oracle/world_register.mjs tools/oracle/gen_unlock_fixture.mjs

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath } from "node:url";
import { mulberry32 } from "./scenario_runner.mjs";
import { createWorld, META } from "./world_harness.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");

const { root } = createWorld({ seed: 1, goals: true });
const levels = root.gameMode.getLevelDefinitions();
const allRewards = [...new Set(levels.map(l => l.reward))];

function snapshot() {
    const buildings = {};
    for (const [id, meta] of Object.entries(META)) {
        if (id === "wire") continue;
        buildings[id] = {
            unlocked: meta.getIsUnlocked(root),
            variants: meta.getAvailableVariants(root),
        };
    }
    return { rewards: [...root.hubGoals.gainedRewards].sort(), buildings };
}

const cases = [];
cases.push(snapshot());
for (const level of levels) {
    root.hubGoals.gainedRewards.add(level.reward);
    cases.push(snapshot());
}
const rand = mulberry32(99);
for (let i = 0; i < 40; i++) {
    root.hubGoals.gainedRewards = new Set(allRewards.filter(() => rand() < 0.4));
    cases.push(snapshot());
}

const out = pathResolve(repoRoot, "tests/fixtures/unlock_oracle.json");
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, JSON.stringify({ cases }, null, 1));
console.log(`wrote ${cases.length} cases to ${out}`);
