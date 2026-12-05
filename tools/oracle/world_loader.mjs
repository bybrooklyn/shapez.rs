// Node module loader hook for the shapez.rs *world* oracle (map, entities,
// placement, belts).
//
// Unlike loader.mjs (shape logic only), this one loads a much larger slice of
// upstream for real: core/vector, core/rectangle, core/utils, core/config.ts,
// core/signal.ts, core/global_registries.ts, game/map.js, game/map_chunk.js,
// game/entity.js, game/entity_manager.ts, game/logic.js, game/belt_path.js,
// game/systems/belt.js, game/buildings/{belt,storage}.js, game/meta_building.js,
// game/building_codes.js and the components they use.
//
// Only modules that are rendering, audio, i18n, save-serialization or wire
// related are stubbed. None of the stubbed exports are reached by the logic we
// exercise (placement, belt path maintenance, belt item transport) except as
// inert values (e.g. a Logger whose methods do nothing).
//
// Upstream uses extensionless imports and a mix of .js / .ts files; resolution
// below tries .js, then .ts, then .tsx. Node strips the TypeScript types.

import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, resolve as pathResolve } from "node:path";

const STUBS = [
    [/(^|\/)core\/config\.local$|^\.\/config\.local$/, `export default {};`],
    [/(^|\/)dpi_manager$/, `export const smoothenDpi = (x) => x; export const getDeviceDPI = () => 1;`],
    [/(^|\/)draw_parameters$/, `export class DrawParameters {}`],
    [/(^|\/)draw_utils$/, `export const drawRotatedSprite = () => {}; export const drawSpriteClipped = () => {};`],
    [/(^|\/)buffer_utils$/, `export const makeOffscreenBuffer = () => [null, null];`],
    [
        /(^|\/)logging$/,
        `export class Logger { constructor() {} log() {} warn() {} error() {} debug() {} trace() {} }`,
    ],
    [/(^|\/)sprites$/, `export const ORIGINAL_SPRITE_SCALE = "0.75"; export const FULL_CLIP_RECT = {}; export class AtlasSprite {} export class BaseSprite {} export class RegularSprite {} export class SpriteAtlasLink {}`],
    [/(^|\/)core\/loader$/, `export const Loader = { getSprite: () => ({}) };`],
    [/(^|\/)platform\/sound$/, `export const SOUNDS = new Proxy({}, { get: (_, k) => String(k) });`],
    [
        /(^|\/)translations$/,
        `const deep = () => new Proxy(function () {}, { get: (_, k) => (k === Symbol.toPrimitive ? () => "" : deep()) });
         export const T = deep();`,
    ],
    [
        /(^|\/)theme$/,
        `const deep = () => new Proxy(function () {}, { get: (_, k) => (k === Symbol.toPrimitive ? () => "" : deep()) });
         export const THEME = deep();`,
    ],
    [
        /(^|\/)savegame\/serialization$/,
        `export class BasicSerializableObject {
             constructor() {}
             static getId() { return "stub"; }
             static getSchema() { return {}; }
         }
         const typeFn = () => ({});
         export const types = new Proxy({}, { get: () => new Proxy(typeFn, { apply: () => ({}), get: () => ({}) }) });`,
    ],
    [/(^|\/)game\/root$|^\.\.?\/root$/, `export class GameRoot {}`],
    [/(^|\/)hud\/base_hud_part$/, `export class BaseHUDPart {}`],
    [
        /(^|\/)map_chunk_view$/,
        `export { MapChunk as MapChunkView } from ${JSON.stringify("__GAME__/map_chunk.js")};
         export const CHUNK_OVERLAY_RES = 3;`,
    ],
];

let gameDirUrl = null;

export async function initialize(data) {
    gameDirUrl = data.gameDirUrl;
}

// HUD parts (UI only) are replaced by empty classes with the same exported
// names, so that game modes (modes/regular.js) can be imported for their
// level and upgrade tables.
const HUD_PART = /(^|\/)hud\/parts\/[a-z_]+$/;

export async function resolve(specifier, context, next) {
    if (HUD_PART.test(specifier) && context.parentURL) {
        const parent = fileURLToPath(context.parentURL);
        const base = pathResolve(dirname(parent), specifier);
        for (const ext of [".js", ".ts"]) {
            if (existsSync(base + ext)) {
                return { url: "hudstub:" + pathToFileURL(base + ext).href, shortCircuit: true };
            }
        }
    }
    for (let i = 0; i < STUBS.length; ++i) {
        if (STUBS[i][0].test(specifier)) {
            return { url: "stub:" + i, shortCircuit: true };
        }
    }
    if (specifier.startsWith("@/")) {
        // Upstream's TypeScript path alias: "@/x" = src/js/x.
        const jsDir = pathResolve(fileURLToPath(gameDirUrl), "..");
        const base = pathResolve(jsDir, specifier.slice(2));
        for (const ext of ["", ".js", ".ts", ".tsx"]) {
            if (existsSync(base + ext) && (ext !== "" || /\.[a-z]+$/i.test(base))) {
                return next(pathToFileURL(base + ext).href, context);
            }
        }
    }
    if ((specifier.startsWith("./") || specifier.startsWith("../")) && !/\.[a-z]+$/i.test(specifier)) {
        const parent = context.parentURL ? fileURLToPath(context.parentURL) : process.cwd() + "/x";
        const base = pathResolve(dirname(parent), specifier);
        for (const ext of [".js", ".ts", ".tsx"]) {
            if (existsSync(base + ext)) {
                return next(pathToFileURL(base + ext).href, context);
            }
        }
    }
    return next(specifier, context);
}

export async function load(url, context, next) {
    if (url.startsWith("hudstub:")) {
        const text = readFileSync(fileURLToPath(url.slice(8)), "utf8");
        const names = [...text.matchAll(/^export (?:class|const|function) ([A-Za-z_$][\w$]*)/gm)].map(m => m[1]);
        const source = names.map(n => `export class ${n} {}`).join("\n");
        return { format: "module", shortCircuit: true, source };
    }
    if (url.startsWith("stub:")) {
        const index = Number(url.slice(5));
        const source = STUBS[index][1].replaceAll("__GAME__", gameDirUrl);
        return { format: "module", shortCircuit: true, source };
    }
    return next(url, context);
}
