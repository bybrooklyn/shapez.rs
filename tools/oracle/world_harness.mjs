// Builds a minimal but REAL upstream game world for the differential oracle:
// the real BaseMap / MapChunk, EntityManager, GameLogic, BeltSystem, BeltPath,
// MetaBeltBuilding, MetaStorageBuilding and their components, wired together
// through real Signals exactly as GameRoot / GameSystemManager wire them.
//
// What is faked (and why it doesn't matter for the logic under test):
//   - hubGoals.getBeltBaseSpeed(): returns the configured base speed
//     (beltSpeedItemsPerSecond * upgradeImprovements.belt), as upstream does.
//   - dynamicTickrate.deltaSeconds: a fixed value (upstream's is 1/tickRate).
//   - gameMode: not the editor, throughput matters (regular game).
//   - app.settings: simplifiedBelts = false (only affects an animation call).
//   - Only the belt system's update() runs per tick; no other system is
//     registered (storage ejection, item processors, ... are out of scope).
//
// Usage: `import { createWorld } from "./world_harness.mjs"` after registering
// world_loader.mjs (see world_register.mjs).

import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = pathResolve(here, "..", "..");
export const upstreamRoot =
    process.env.SHAPEZ_UPSTREAM ?? pathResolve(repoRoot, "upstream/shapez-community-edition");
const gameDir = pathResolve(upstreamRoot, "src/js/game");
const coreDir = pathResolve(upstreamRoot, "src/js/core");
const gameUrl = rel => pathToFileURL(pathResolve(gameDir, rel)).href;
const coreUrl = rel => pathToFileURL(pathResolve(coreDir, rel)).href;

// Globals upstream expects (normally set up by core/globals.js / webpack).
globalThis.G_IS_DEV = true; // enables upstream's own belt-path integrity checks
globalThis.G_IS_RELEASE = false;
globalThis.G_IS_STANDALONE = false;
globalThis.G_IS_BROWSER = false;
globalThis.abstract = undefined;
globalThis.assert = (cond, ...msg) => {
    if (!cond) throw new Error("assert failed: " + msg.join(" "));
};
globalThis.assertAlways = globalThis.assert;
Object.defineProperty(globalThis, "navigator", {
    value: { userAgentData: { mobile: false }, userAgent: "node" },
    configurable: true,
});

const { Vector } = await import(coreUrl("vector.js"));
const { Signal } = await import(coreUrl("signal.ts"));
const { gMetaBuildingRegistry } = await import(coreUrl("global_registries.ts"));
const { BaseMap } = await import(gameUrl("map.js"));
const { EntityManager } = await import(gameUrl("entity_manager.ts"));
const { GameLogic } = await import(gameUrl("logic.js"));
const { BeltSystem } = await import(gameUrl("systems/belt.js"));
const { MetaBeltBuilding } = await import(gameUrl("buildings/belt.js"));
const { MetaStorageBuilding } = await import(gameUrl("buildings/storage.js"));
const { registerBuildingVariant, buildBuildingCodeCache } = await import(gameUrl("building_codes.js"));
const { defaultBuildingVariant } = await import(gameUrl("meta_building.js"));
const { ShapeItem } = await import(gameUrl("items/shape_item.js"));
const { COLOR_ITEM_SINGLETONS } = await import(gameUrl("items/color_item.js"));
const { BOOL_TRUE_SINGLETON, BOOL_FALSE_SINGLETON } = await import(gameUrl("items/boolean_item.js"));
const { ShapeDefinition } = await import(gameUrl("shape_definition.js"));
const { BeltPath } = await import(gameUrl("belt_path.js"));
const { ShapeDefinitionManager } = await import(gameUrl("shape_definition_manager.js"));

// Instrumentation only: remember which entity a path's acceptor was bound to.
// Upstream calls computeAcceptingEntityAndSlot() without arguments only from
// onPathChanged(), which stores the result as `boundAcceptor`; the integrity
// checker calls it with debug_Silent = true, which we ignore here.
{
    const original = BeltPath.prototype.computeAcceptingEntityAndSlot;
    BeltPath.prototype.computeAcceptingEntityAndSlot = function (debug_Silent = false) {
        const result = original.call(this, debug_Silent);
        if (!debug_Silent) {
            this.__boundTarget = result.acceptor ? result.entity.uid : null;
        }
        return result;
    };
}

// Same as meta_building_registry.js registerBuildingVariants(), for the
// buildings in scope.
for (const metaBuilding of [MetaBeltBuilding, MetaStorageBuilding]) {
    gMetaBuildingRegistry.register(metaBuilding);
    for (const combination of metaBuilding.getAllVariantCombinations()) {
        registerBuildingVariant(
            combination.internalId,
            metaBuilding,
            combination.variant || defaultBuildingVariant,
            combination.rotationVariant || 0
        );
    }
}
buildBuildingCodeCache();

const META = {
    belt: gMetaBuildingRegistry.findByClass(MetaBeltBuilding),
    storage: gMetaBuildingRegistry.findByClass(MetaStorageBuilding),
};

const SIGNALS = [
    "entityAdded",
    "entityChanged",
    "entityGotNewComponent",
    "entityComponentRemoved",
    "entityQueuedForDestroy",
    "entityDestroyed",
    "entityManuallyPlaced",
    "prePlacementCheck",
    "freeEntityAreaBeforeBuild",
    "bulkOperationFinished",
    "immutableOperationFinished",
];

/** Parses an item key as used by the fixtures: "shape:<shortKey>", "color:<name>", "boolean:0|1". */
export function makeItem(key) {
    const sep = key.indexOf(":");
    const type = key.slice(0, sep);
    const data = key.slice(sep + 1);
    switch (type) {
        case "shape":
            return new ShapeItem(ShapeDefinition.fromShortKey(data));
        case "color":
            return COLOR_ITEM_SINGLETONS[data];
        case "boolean":
            return data === "1" ? BOOL_TRUE_SINGLETON : BOOL_FALSE_SINGLETON;
        default:
            throw new Error("bad item key " + key);
    }
}

export function itemKey(item) {
    switch (item.getItemType()) {
        case "shape":
            return "shape:" + item.definition.getHash();
        case "color":
            return "color:" + item.color;
        case "boolean":
            return "boolean:" + item.value;
        default:
            throw new Error("unknown item type");
    }
}

export function createWorld({ seed, beltBaseSpeed, deltaSeconds }) {
    const root = {};
    root.gameInitialized = false;
    root.bulkOperationRunning = false;
    root.immutableOperationRunning = false;
    root.signals = {};
    for (const name of SIGNALS) {
        root.signals[name] = new Signal();
    }
    root.app = { settings: { getAllSettings: () => ({ simplifiedBelts: false }) } };
    root.gameMode = { getIsEditor: () => false, throughputDoesNotMatter: () => false };
    root.hubGoals = {
        getBeltBaseSpeed: () => beltBaseSpeed,
        getUndergroundBeltBaseSpeed: () => beltBaseSpeed,
    };
    root.dynamicTickrate = { deltaSeconds };
    root.shapeDefinitionMgr = new ShapeDefinitionManager(root);
    root.map = new BaseMap(root);
    root.map.seed = seed;
    root.entityMgr = new EntityManager(root);
    root.logic = new GameLogic(root);
    const belt = new BeltSystem(root);
    root.systemMgr = { systems: { belt } };
    root.gameInitialized = true;

    return {
        root,
        belt,
        /** Emulates HUDBuildingPlacerLogic.tryPlaceCurrentBuildingAt. */
        place(building, x, y, baseRotation) {
            const meta = META[building];
            const tile = new Vector(x, y);
            const { rotation, rotationVariant } = meta.computeOptimalDirectionAndRotationVariantAtTile({
                root,
                tile,
                rotation: baseRotation,
                variant: defaultBuildingVariant,
                layer: meta.getLayer(),
            });
            const entity = root.logic.tryPlaceBuilding({
                origin: tile,
                rotation,
                rotationVariant,
                originalRotation: baseRotation,
                building: meta,
                variant: defaultBuildingVariant,
            });
            return entity ? entity.uid : null;
        },
        /** Emulates deleting the building under the cursor. */
        remove(x, y) {
            const entity = root.map.getLayerContentXY(x, y, "regular");
            if (!entity) {
                return false;
            }
            return root.logic.tryDeleteBuilding(entity);
        },
        /** Offers an item to the path of the belt at the tile (as an ejector would). */
        insert(x, y, key) {
            const entity = root.map.getLayerContentXY(x, y, "regular");
            if (!entity || !entity.components.Belt) {
                return null;
            }
            return entity.components.Belt.assignedPath.tryAcceptItem(makeItem(key));
        },
        tick() {
            belt.update();
        },
        snapshot() {
            return snapshotWorld(root, belt);
        },
    };
}

function snapshotWorld(root, belt) {
    const paths = belt.beltPaths.map(path => {
        return {
            entities: path.entityPath.map(e => e.uid),
            items: path.items.map(([d, item]) => [d, itemKey(item)]),
            spacing: path.spacingToFirstItem,
            length: path.totalLength,
            compressed: path.numCompressedItemsAfterFirstItem,
            acceptor: path.boundAcceptor ? path.__boundTarget : null,
        };
    });
    // Compact rows: [uid, x, y, rotation, originalRotation, code, beltDirection|null]
    const entities = [];
    const storages = [];
    for (const [uid, entity] of root.entityMgr.entities) {
        const s = entity.components.StaticMapEntity;
        const belt = entity.components.Belt;
        entities.push([uid, s.origin.x, s.origin.y, s.rotation, s.originalRotation, s.code, belt ? belt.direction : null]);
        const st = entity.components.Storage;
        if (st) {
            storages.push([uid, st.storedItem ? itemKey(st.storedItem) : null, st.storedCount]);
        }
    }
    return { paths, entities, storages };
}

/** Dumps a chunk's regular-layer occupancy and contained-entity lists. */
export function snapshotChunks(root) {
    const out = [];
    for (const [id, chunk] of root.map.chunksById) {
        out.push({
            id,
            contained: chunk.containedEntities.map(e => e.uid),
            regular: chunk.containedEntitiesByLayer.regular.map(e => e.uid),
        });
    }
    return out;
}
