// Node module loader hook for the shapez.rs differential oracle.
//
// It lets us import the REAL upstream `shape_definition.js` logic unmodified by
// stubbing only its rendering / serialization imports (none of which are
// touched by the pure shape-logic methods we exercise: fromShortKey, getHash,
// isValidShortKey, cloneRotate*, cloneFilteredByQuadrants, cloneAndPaintWith*,
// cloneAndStackWith). `colors.js` has no imports and loads for real.

const STUB_SPECIFIERS =
    /(^|\/)(buffer_utils|config|dpi_manager|draw_parameters|vector|serialization|theme)$/;

const STUB_SOURCE = `
export const makeOffscreenBuffer = () => [null, null];
export const globalConfig = { shapesSharpness: 1 };
export const smoothenDpi = (x) => x;
export class DrawParameters {}
export class Vector { constructor(x, y) { this.x = x; this.y = y; } }
export class BasicSerializableObject {
    constructor() {}
    deserialize() { return null; }
    serialize() { return null; }
    static getId() { return "stub"; }
    static getSchema() { return {}; }
}
export const types = {};
export const THEME = { items: { circleBackground: "#000", outline: "#000", outlineWidth: 1 } };
`;

export async function resolve(specifier, context, next) {
    if (STUB_SPECIFIERS.test(specifier)) {
        return { url: "stub:" + specifier, shortCircuit: true };
    }
    // Upstream uses bundler-style extensionless relative imports (e.g.
    // "./colors"); Node ESM needs the ".js". Append it for such specifiers.
    if ((specifier.startsWith("./") || specifier.startsWith("../")) && !/\.[a-z]+$/i.test(specifier)) {
        return next(specifier + ".js", context);
    }
    return next(specifier, context);
}

export async function load(url, context, next) {
    if (url.startsWith("stub:")) {
        return { format: "module", shortCircuit: true, source: STUB_SOURCE };
    }
    return next(url, context);
}
