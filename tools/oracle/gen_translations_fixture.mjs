// Generates the differential fixture for the translations: every
// `translations/base-*.yaml` as upstream's build reads it (gulp-yaml, which
// is js-yaml's safeLoad), flattened to dotted paths (list items by index)
// and digested, so the Rust YAML reader can be checked against it without
// committing megabytes of text.
//
// Each language records its number of strings and an FNV-1a 64 digest of
// "path\0value\n" over the sorted paths, for the whole file and for each
// top-level section (to find a mismatch).
//
// Output: tests/fixtures/translations_oracle.json (committed)
//
// Usage:
//   SHAPEZ_UPSTREAM=/path/to/upstream node tools/oracle/gen_translations_fixture.mjs

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve as pathResolve } from "node:path";
import { fileURLToPath } from "node:url";

const upstream = process.env.SHAPEZ_UPSTREAM;
if (!upstream) throw new Error("set SHAPEZ_UPSTREAM");
const require = createRequire(join(upstream, "package.json"));
const yaml = require("js-yaml");

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");

function flatten(value, path, out) {
    if (value !== null && typeof value === "object") {
        for (const key of Object.keys(value)) {
            flatten(value[key], path === "" ? key : path + "." + key, out);
        }
    } else {
        out.push([path, value === null ? "" : String(value)]);
    }
}

function fnv(rows) {
    let h = 0xcbf29ce484222325n;
    const bytes = Buffer.from(rows.map(([p, v]) => p + "\0" + v + "\n").join(""), "utf8");
    for (const b of bytes) {
        h ^= BigInt(b);
        h = (h * 0x100000001b3n) & 0xffffffffffffffffn;
    }
    return h.toString(16).padStart(16, "0");
}

const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const dir = join(upstream, "translations");
const out = {};
for (const file of readdirSync(dir).filter(f => /^base-.*\.yaml$/.test(f)).sort()) {
    const data = yaml.safeLoad(readFileSync(join(dir, file), "utf8"));
    const rows = [];
    flatten(data, "", rows);
    rows.sort((a, b) => cmp(a[0], b[0]));
    const sections = {};
    for (const key of Object.keys(data)) {
        sections[key] = fnv(rows.filter(([p]) => p === key || p.startsWith(key + ".")));
    }
    out[file.slice(5, -5)] = { count: rows.length, digest: fnv(rows), sections };
}
writeFileSync(join(repoRoot, "tests/fixtures/translations_oracle.json"), JSON.stringify(out, null, 1) + "\n");
console.log("languages:", Object.keys(out).length);
