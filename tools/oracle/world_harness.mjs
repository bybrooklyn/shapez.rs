// Builds a REAL upstream game world for the differential oracle.
//
// Everything that decides simulation behaviour is upstream's own code:
// BaseMap / MapChunk, EntityManager, GameLogic, GameTime, DynamicTickrate,
// the HubGoals speed methods, GameSystemManager (all systems, in upstream's
// update order), BeltPath, the buildings in scope and their components.
//
// What is supplied here instead of the real thing:
//   - GameRoot itself (a plain object with the same fields).
//   - GameCore.updateLogic(): reproduced line for line (beginTick,
//     entityMgr.update(), systemMgr.update(), endTick); GameCore itself pulls
//     in the renderer.
//   - hubGoals: a HubGoals object created without running its constructor
//     (which needs the level/goal machinery); `upgradeImprovements` is set
//     directly, so the real getBeltBaseSpeed()/getProcessorBaseSpeed()/...
//     methods run on it.
//   - app.settings: refreshRate (tick rate), simplifiedBelts = false,
//     enableTunnelSmartplace = true (upstream defaults).
//   - gameMode: a regular game (resources, no zones, throughput matters).
//   - hud/camera: never paused, map overview never active. For savegames the
//     camera, the game mode and the pinned shapes / waypoints HUD parts are
//     small stand-ins that keep upstream's serialized form.
//
// Usage: `import { createWorld } from "./world_harness.mjs"` after registering
// world_loader.mjs (see world_register.mjs).

import { readdirSync } from "node:fs";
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
globalThis.G_IS_DEV = true;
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
// Some systems listen for keyboard events in dev builds.
globalThis.window = globalThis.window ?? { addEventListener() {}, removeEventListener() {} };

const { Vector } = await import(coreUrl("vector.js"));
const { Signal } = await import(coreUrl("signal.ts"));
const { gMetaBuildingRegistry } = await import(coreUrl("global_registries.ts"));
const { globalConfig } = await import(coreUrl("config.ts"));
const { BaseMap } = await import(gameUrl("map.js"));
const { EntityManager } = await import(gameUrl("entity_manager.ts"));
const { GameLogic } = await import(gameUrl("logic.js"));
const { GameTime } = await import(gameUrl("game_time.js"));
const { DynamicTickrate } = await import(gameUrl("dynamic_tickrate.js"));
const { HubGoals } = await import(gameUrl("hub_goals.js"));
const { GameSystemManager } = await import(gameUrl("game_system_manager.js"));
const { registerBuildingVariant, buildBuildingCodeCache } = await import(gameUrl("building_codes.js"));
const { defaultBuildingVariant } = await import(gameUrl("meta_building.js"));
const { ShapeItem } = await import(gameUrl("items/shape_item.js"));
const { COLOR_ITEM_SINGLETONS } = await import(gameUrl("items/color_item.js"));
const { BOOL_TRUE_SINGLETON, BOOL_FALSE_SINGLETON } = await import(gameUrl("items/boolean_item.js"));
const { ShapeDefinition } = await import(gameUrl("shape_definition.js"));
const { BeltPath } = await import(gameUrl("belt_path.js"));
const { ShapeDefinitionManager } = await import(gameUrl("shape_definition_manager.js"));
const { ProductionAnalytics } = await import(gameUrl("production_analytics.js"));
const { RegularGameMode } = await import(gameUrl("modes/regular.js"));
const { SavegameSerializer } = await import(pathToFileURL(pathResolve(upstreamRoot, "src/js/savegame/savegame_serializer.js")).href);
const { gComponentRegistry, gItemRegistry } = await import(coreUrl("global_registries.ts"));
const { initItemRegistry } = await import(gameUrl("item_registry.js"));
const { Blueprint } = await import(gameUrl("blueprint.ts"));

// What main.js does at startup: register every component and item class
// (component_registry.js itself needs webpack's require.context).
for (const file of readdirSync(pathResolve(gameDir, "components")).sort()) {
    const mod = await import(gameUrl("components/" + file));
    for (const [name, cls] of Object.entries(mod)) {
        if (name.endsWith("Component") && typeof cls.getId === "function" && !gComponentRegistry.hasId(cls.getId())) {
            gComponentRegistry.register(cls);
        }
    }
}
if (!gItemRegistry.hasId("shape")) {
    initItemRegistry();
}

const BUILDINGS = {
    belt: (await import(gameUrl("buildings/belt.js"))).MetaBeltBuilding,
    storage: (await import(gameUrl("buildings/storage.js"))).MetaStorageBuilding,
    miner: (await import(gameUrl("buildings/miner.js"))).MetaMinerBuilding,
    cutter: (await import(gameUrl("buildings/cutter.js"))).MetaCutterBuilding,
    rotator: (await import(gameUrl("buildings/rotator.js"))).MetaRotatorBuilding,
    stacker: (await import(gameUrl("buildings/stacker.js"))).MetaStackerBuilding,
    mixer: (await import(gameUrl("buildings/mixer.js"))).MetaMixerBuilding,
    painter: (await import(gameUrl("buildings/painter.js"))).MetaPainterBuilding,
    underground_belt: (await import(gameUrl("buildings/underground_belt.js"))).MetaUndergroundBeltBuilding,
    balancer: (await import(gameUrl("buildings/balancer.js"))).MetaBalancerBuilding,
    trash: (await import(gameUrl("buildings/trash.js"))).MetaTrashBuilding,
    hub: (await import(gameUrl("buildings/hub.js"))).MetaHubBuilding,
    wire: (await import(gameUrl("buildings/wire.js"))).MetaWireBuilding,
    constant_signal: (await import(gameUrl("buildings/constant_signal.js"))).MetaConstantSignalBuilding,
    logic_gate: (await import(gameUrl("buildings/logic_gate.js"))).MetaLogicGateBuilding,
    lever: (await import(gameUrl("buildings/lever.js"))).MetaLeverBuilding,
    filter: (await import(gameUrl("buildings/filter.js"))).MetaFilterBuilding,
    wire_tunnel: (await import(gameUrl("buildings/wire_tunnel.js"))).MetaWireTunnelBuilding,
    display: (await import(gameUrl("buildings/display.js"))).MetaDisplayBuilding,
    virtual_processor: (await import(gameUrl("buildings/virtual_processor.js"))).MetaVirtualProcessorBuilding,
    reader: (await import(gameUrl("buildings/reader.js"))).MetaReaderBuilding,
    transistor: (await import(gameUrl("buildings/transistor.js"))).MetaTransistorBuilding,
    analyzer: (await import(gameUrl("buildings/analyzer.js"))).MetaAnalyzerBuilding,
    comparator: (await import(gameUrl("buildings/comparator.js"))).MetaComparatorBuilding,
};

// Instrumentation only: remember which entity a path's acceptor was bound to.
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

// Instrumentation only: count analytics slices so the snapshot can name them
// by absolute index (the history arrays shift).
{
    const original = ProductionAnalytics.prototype.startNewSlice;
    ProductionAnalytics.prototype.startNewSlice = function () {
        this.__sliceCount = (this.__sliceCount ?? 0) + 1;
        return original.call(this);
    };
}

// Same as meta_building_registry.js registerBuildingVariants(), for the
// buildings in scope (the full registry pulls in the keybinding/UI code).
for (const metaBuilding of Object.values(BUILDINGS)) {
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

export const META = Object.fromEntries(
    Object.entries(BUILDINGS).map(([k, cls]) => [k, gMetaBuildingRegistry.findByClass(cls)])
);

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
    if (!item) {
        return null;
    }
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

export const DEFAULT_IMPROVEMENTS = { belt: 1, miner: 1, processors: 1, painting: 1 };

/**
 * `goals: true` builds the real story machinery instead of the bare speed
 * table: a regular game mode's level and upgrade tables (RegularGameMode's own
 * methods), a real HubGoals (constructor and all), a real ProductionAnalytics
 * updated after every frame like GameCore.tick, and the hub placed at (-2,-2)
 * before the game counts as initialized, like GameCore.initNewGame.
 */
export function createWorld({ seed, tickRate = 60, improvements = DEFAULT_IMPROVEMENTS, goals = false, wires = false, dump = null }) {
    const root = {};
    // Snapshot the wires layer too (see snapshotWorld).
    root.__snapshotWires = wires;
    root.gameInitialized = false;
    root.bulkOperationRunning = false;
    root.immutableOperationRunning = false;
    // Every signal GameRoot defines; created on first use.
    const signals = {};
    root.signals = new Proxy(signals, {
        get: (target, key) => (target[key] ??= new Signal()),
    });
    const settings = { simplifiedBelts: false, enableTunnelSmartplace: true, refreshRate: String(tickRate) };
    root.app = {
        settings: {
            getAllSettings: () => settings,
            getDesiredFps: () => parseInt(settings.refreshRate),
        },
    };
    root.gameMode = {
        getIsEditor: () => false,
        throughputDoesNotMatter: () => false,
        getFixedTickrate: () => undefined,
        hasResources: () => true,
        getBuildableZones: () => null,
        getSupportsWires: () => true,
        getIsDeterministic: () => false,
    };
    if (goals) {
        root.gameMode.getUpgrades = RegularGameMode.prototype.getUpgrades;
        root.gameMode.getLevelDefinitions = RegularGameMode.prototype.getLevelDefinitions;
        root.gameMode.getIsFreeplayAvailable = RegularGameMode.prototype.getIsFreeplayAvailable;
        root.gameMode.hasHub = () => true;
        // Release value (dev builds use 1 second).
        globalConfig.analyticsSliceDurationSeconds = 10;
    }
    root.gameMode.getHasFreeCopyPaste = () => false;
    root.gameMode.getBlueprintShapeKey = RegularGameMode.prototype.getBlueprintShapeKey;
    root.gameMode.serialize = () => ({ $: "regularMode", data: {} });
    root.gameMode.deserialize = () => {};
    // A new game's camera on a 1920x1080 screen (center = (-5, 2) tiles).
    root.camera = {
        getIsMapOverlayActive: () => false,
        zoomLevel: 1.875,
        center: { x: -160, y: 64 },
        serialize() {
            return { zoomLevel: this.zoomLevel, center: { ...this.center } };
        },
        deserialize(data) {
            this.zoomLevel = data.zoomLevel;
            this.center = { ...data.center };
        },
    };
    // HUDPinnedShapes / HUDWaypoints: their serialize/deserialize, verbatim.
    const pinnedShapes = {
        pinnedShapes: [],
        serialize() {
            return { shapes: this.pinnedShapes };
        },
        deserialize(data) {
            if (!data || !data.shapes || !Array.isArray(data.shapes)) {
                return "Invalid pinned shapes data: " + JSON.stringify(data);
            }
            this.pinnedShapes = data.shapes;
        },
    };
    const waypoints = {
        waypoints: [{ label: null, center: { x: 0, y: 0 }, zoomLevel: 3, layer: "regular" }],
        serialize() {
            return { waypoints: this.waypoints };
        },
        deserialize(data) {
            if (!data || !data.waypoints || !Array.isArray(data.waypoints)) {
                return "Invalid waypoints data";
            }
            this.waypoints = data.waypoints;
        },
    };
    root.hud = { shouldPauseGame: () => false, parts: goals ? { pinnedShapes, waypoints } : {} };

    root.time = new GameTime(root);
    root.dynamicTickrate = new DynamicTickrate(root);
    if (!goals) {
        root.hubGoals = Object.create(HubGoals.prototype);
        root.hubGoals.root = root;
        root.hubGoals.upgradeImprovements = { ...improvements };
    }

    root.shapeDefinitionMgr = new ShapeDefinitionManager(root);
    root.map = new BaseMap(root);
    root.map.seed = seed;
    root.entityMgr = new EntityManager(root);
    root.logic = new GameLogic(root);
    root.systemMgr = new GameSystemManager(root);
    if (dump) {
        // InGameState: initializeRoot, then GameCore.initExistingGame and
        // GameCore.postLoadHook.
        root.hubGoals = new HubGoals(root);
        root.productionAnalytics = new ProductionAnalytics(root);
        const status = new SavegameSerializer().deserialize(dump, root);
        if (!status.isGood()) {
            throw new Error("upstream refused the savegame: " + status.reason);
        }
        root.signals.postLoadHook.dispatch();
        root.signals.gameRestored.dispatch();
    } else if (goals) {
        root.hubGoals = new HubGoals(root);
        Object.assign(root.hubGoals.upgradeImprovements, improvements);
        root.productionAnalytics = new ProductionAnalytics(root);
        // GameCore.initNewGame
        const hub = META.hub.createEntity({
            root,
            origin: new Vector(-2, -2),
            rotation: 0,
            originalRotation: 0,
            rotationVariant: 0,
            variant: defaultBuildingVariant,
        });
        root.map.placeStaticEntity(hub);
        root.entityMgr.registerEntity(hub);
    }
    root.gameInitialized = true;

    // GameCore.updateLogic(), minus the dev-only switches (all off).
    const updateLogic = () => {
        root.dynamicTickrate.beginTick();
        root.entityMgr.update();
        root.systemMgr.update();
        root.dynamicTickrate.endTick();
        return true;
    };

    return {
        root,
        systemOrder: [...root.systemMgr.systemUpdateOrder],
        /** Emulates HUDBuildingPlacerLogic.tryPlaceCurrentBuildingAt. */
        place(building, variant, x, y, baseRotation) {
            const meta = META[building];
            const tile = new Vector(x, y);
            const { rotation, rotationVariant } = meta.computeOptimalDirectionAndRotationVariantAtTile({
                root,
                tile,
                rotation: baseRotation,
                variant,
                layer: meta.getLayer(),
            });
            const entity = root.logic.tryPlaceBuilding({
                origin: tile,
                rotation,
                rotationVariant,
                originalRotation: baseRotation,
                building: meta,
                variant,
            });
            if (!entity) {
                return null;
            }
            root.signals.entityManuallyPlaced.dispatch(entity);
            return entity.uid;
        },
        /** Emulates deleting the building under the cursor, on `layer`. */
        remove(x, y, layer = "regular") {
            const entity = root.map.getLayerContentXY(x, y, layer);
            if (!entity) {
                return false;
            }
            return root.logic.tryDeleteBuilding(entity);
        },
        /** The mass selector's clear (HUDMassSelector.clearBelts) on one building. */
        clear(x, y) {
            const entity = root.map.getLayerContentXY(x, y, "regular");
            if (!entity) {
                return false;
            }
            for (const component of Object.values(entity.components)) {
                component.clear();
            }
            return true;
        },
        /** HUDConstantSignalEdit's OK: sets the constant signal's value (null clears it). */
        signal(x, y, key) {
            const entity = root.map.getLayerContentXY(x, y, "wires");
            if (!entity || !entity.components.ConstantSignal) {
                return false;
            }
            entity.components.ConstantSignal.signal = key === null ? null : makeItem(key);
            return true;
        },
        /** HUDLeverToggle: a click on a lever flips it. */
        lever(x, y) {
            const entity = root.map.getLayerContentXY(x, y, "regular");
            if (!entity || !entity.components.Lever) {
                return false;
            }
            entity.components.Lever.toggled = !entity.components.Lever.toggled;
            return true;
        },
        /** Offers an item to the path of the belt at the tile (as an ejector would). */
        insert(x, y, key) {
            const entity = root.map.getLayerContentXY(x, y, "regular");
            if (!entity || !entity.components.Belt) {
                return null;
            }
            return entity.components.Belt.assignedPath.tryAcceptItem(makeItem(key));
        },
        /** GameTime.performTicks(deltaMs, updateLogic): returns the number of logic ticks run. */
        advance(deltaMs) {
            let ticks = 0;
            root.time.performTicks(deltaMs, () => {
                ++ticks;
                return updateLogic();
            });
            if (goals) {
                root.productionAnalytics.update();
            }
            return ticks;
        },
        /** Exactly one logic tick (a frame of exactly deltaMs). */
        tick() {
            return this.advance(root.dynamicTickrate.deltaMs);
        },
        /** HubGoals.handleDefinitionDelivered, as the hub's processor calls it. */
        deliver(shortKey) {
            root.hubGoals.handleDefinitionDelivered(root.shapeDefinitionMgr.getShapeFromShortKey(shortKey));
        },
        /**
         * The mass selector and the blueprint placer: selects the removable
         * buildings in the tile rectangle [x0, y0]..[x1, y1] (HUDMassSelector
         * .onMouseUp), copies or cuts them (startCopy / doCut:
         * Blueprint.fromUids, then the cut deletes them), rotates the
         * blueprint (`rotate` clockwise turns, negative = counter-clockwise)
         * and clicks it at each tile in `at` (HUDBlueprintPlacer.onMouseDown:
         * canAfford, then tryPlace). Returns null for an empty selection, else
         * { cost, clicks: [true | false | "unaffordable"] }.
         */
        blueprint(from, cut, rotate, at) {
            const [x0, y0, x1, y1] = from;
            const uids = new Set();
            for (let x = Math.min(x0, x1); x <= Math.max(x0, x1); ++x) {
                for (let y = Math.min(y0, y1); y <= Math.max(y0, y1); ++y) {
                    const contents = root.map.getLayerContentXY(x, y, "regular");
                    if (contents && root.logic.canDeleteBuilding(contents)) {
                        uids.add(contents.uid);
                    }
                }
            }
            if (uids.size === 0) {
                return null;
            }
            const list = Array.from(uids);
            const blueprint = Blueprint.fromUids(root, list);
            blueprint.isNextPasteFree = cut;
            if (cut) {
                for (const uid of list) {
                    root.logic.tryDeleteBuilding(root.entityMgr.findByUid(uid));
                }
            }
            for (let i = 0; i < Math.abs(rotate); ++i) {
                if (rotate > 0) {
                    blueprint.rotateCw();
                } else {
                    blueprint.rotateCcw();
                }
            }
            const clicks = [];
            for (const [x, y] of at) {
                if (!blueprint.canAfford(root)) {
                    clicks.push("unaffordable");
                    continue;
                }
                clicks.push(blueprint.tryPlace(root, new Vector(x, y)));
            }
            return { cost: blueprint.getCost(), clicks };
        },
        /** HubGoals.tryUnlockUpgrade (the shop's buy button). */
        unlock(upgradeId) {
            return root.hubGoals.tryUnlockUpgrade(upgradeId);
        },
        /** Jumps to a level (for testing goals deep into freeplay). */
        setLevel(level) {
            root.hubGoals.level = level;
            root.hubGoals.computeNextGoal();
        },
        /**
         * SavegameSerializer.generateDumpFromGameRoot, plus upstream's own
         * sanity check, as the plain data a savegame file would hold.
         */
        save() {
            const serializer = new SavegameSerializer();
            const dump = serializer.generateDumpFromGameRoot(root, false);
            const sanity = serializer.verifyLogicalErrors(dump);
            if (!sanity.result) {
                throw new Error("upstream made an invalid savegame: " + sanity.reason);
            }
            return JSON.parse(JSON.stringify(dump));
        },
        setImprovement(key, value) {
            root.hubGoals.upgradeImprovements[key] = value;
        },
        snapshot() {
            return snapshotWorld(root);
        },
    };
}

const rectRow = r => (r ? [r.x, r.y, r.w, r.h] : null);
const outItemRow = o => [itemKey(o.item), o.requiredSlot ?? null, o.preferredSlot ?? null, o.doNotTrack ? 1 : 0];

/**
 * The full simulation state as a flat map of key -> compact row, so fixtures
 * can store per-op deltas. Keys:
 *   "time"          [timeSeconds, logicTimeBudget, tickRate, deltaMs, deltaSeconds]
 *   "sys"           [ejectorStaleArea, undergroundStaleArea, minerNeedsRecompute]
 *   "path:<i>"      belt path at index i of beltPaths
 *   "e:<uid>"       [x, y, rotation, originalRotation, code, beltDirection|null]
 *   "ej:<uid>"      ejector slots [[item, progress, targetUid, destSlot, beltPathIndex, lastItem]...]
 *   "ac:<uid>"      acceptor slots [[x, y, direction, filter]...]
 *   "st:<uid>"      [storedItem, storedCount]
 *   "ub:<uid>"      [mode, tier, linked: null|[uid|null, distance], pending [[item, time]...]]
 *   "mi:<uid>"      [chainable, lastMiningTime, cachedMinedItem, chained: null|false|uid, buffer]
 *   "wp:<uid>"      wired pin values [item...] (games with the hub, or `wires`)
 * With `wires`, also (networks named by canonical index, see wireNetIndex):
 *   "wsys"          [needsRecompute, staleArea, networks.length]
 *   "wn:<k>"        [providers [[uid, slot]...], receivers, allSlots, wires, tunnels, value, conflict]
 *   "wl:<uid>"      the network of each pin
 *   "wi:<uid>"      [type, variant, network]
 *   "wt:<uid>"      a tunnel's networks
 *   "cs:<uid>"      a constant signal's value
 *   "lv:<uid>"      a lever's position
 *   "lg:<uid>"      a logic gate's type
 *   "br:<uid>"      [lastItem, lastItemTimes, lastThroughput, lastThroughputComputation]
 *   "fi:<uid>"      [[toLeaveThrough [item, progress]...], [toReject [item, progress]...]]
 *   "ip:<uid>"      [type, requirement, inputsPerCharge, nextOutputSlot, inputCount,
 *                    inputSlots [[slot, item]...], charges [[remaining, outItems]...],
 *                    bonusTime, queuedEjects]
 */
function snapshotWorld(root) {
    const out = {};
    const systems = root.systemMgr.systems;
    const tr = root.dynamicTickrate;
    out.time = [root.time.timeSeconds, root.time.logicTimeBudget, tr.currentTickRate, tr.deltaMs, tr.deltaSeconds];
    out.sys = [
        rectRow(systems.itemEjector.staleAreaDetector.staleArea),
        rectRow(systems.undergroundBelt.staleAreaWatcher.staleArea),
        systems.miner.needsRecompute ? 1 : 0,
    ];
    const paths = systems.belt.beltPaths;
    paths.forEach((path, i) => {
        out["path:" + i] = [
            path.entityPath.map(e => e.uid),
            path.items.map(([d, item]) => [d, itemKey(item)]),
            path.spacingToFirstItem,
            path.totalLength,
            path.numCompressedItemsAfterFirstItem,
            path.boundAcceptor ? path.__boundTarget : null,
        ];
    });
    if (root.productionAnalytics) {
        const hg = root.hubGoals;
        const goal = hg.currentGoal;
        out.hg = [
            hg.level,
            [goal.definition.getHash(), goal.required, goal.reward, goal.throughputOnly ? 1 : 0],
            [...hg.gainedRewards],
            Object.entries(hg.storedShapes),
            Object.entries(hg.upgradeLevels),
            Object.entries(hg.upgradeImprovements),
        ];
        const pa = root.productionAnalytics;
        const count = pa.__sliceCount;
        out.an = [pa.lastAnalyticsSlice, count];
        for (const source of ["produced", "stored", "delivered"]) {
            const slices = pa.history[source];
            slices.forEach((slice, i) => {
                const entries = Object.entries(slice);
                if (entries.length) {
                    out[`an:${source}:${count - slices.length + i}`] = entries;
                }
            });
        }
    }
    for (const [uid, entity] of root.entityMgr.entities) {
        const c = entity.components;
        const s = c.StaticMapEntity;
        out["e:" + uid] = [s.origin.x, s.origin.y, s.rotation, s.originalRotation, s.code, c.Belt ? c.Belt.direction : null];
        if (c.ItemEjector) {
            out["ej:" + uid] = c.ItemEjector.slots.map(slot => [
                itemKey(slot.item),
                slot.progress,
                slot.cachedTargetEntity ? slot.cachedTargetEntity.uid : null,
                slot.cachedDestSlot ? slot.cachedDestSlot.index : null,
                slot.cachedBeltPath ? paths.indexOf(slot.cachedBeltPath) : null,
                itemKey(slot.lastItem),
            ]);
        }
        if (c.ItemAcceptor) {
            out["ac:" + uid] = c.ItemAcceptor.slots.map(slot => [slot.pos.x, slot.pos.y, slot.direction, slot.filter ?? null]);
        }
        if (c.Storage) {
            out["st:" + uid] = [itemKey(c.Storage.storedItem), c.Storage.storedCount];
        }
        if (c.UndergroundBelt) {
            const ub = c.UndergroundBelt;
            const link = ub.cachedLinkedEntity;
            out["ub:" + uid] = [
                ub.mode,
                ub.tier,
                link ? [link.entity ? link.entity.uid : null, link.distance] : null,
                ub.pendingItems.map(([item, t]) => [itemKey(item), t]),
            ];
        }
        if (c.Miner) {
            const m = c.Miner;
            out["mi:" + uid] = [
                m.chainable ? 1 : 0,
                m.lastMiningTime,
                itemKey(m.cachedMinedItem),
                m.cachedChainedMiner === null ? null : m.cachedChainedMiner === false ? false : m.cachedChainedMiner.uid,
                m.itemChainBuffer.map(itemKey),
            ];
        }
        if (c.WiredPins && (root.productionAnalytics || root.__snapshotWires)) {
            out["wp:" + uid] = c.WiredPins.slots.map(slot => itemKey(slot.value));
        }
        if (c.ItemProcessor) {
            const p = c.ItemProcessor;
            out["ip:" + uid] = [
                p.type,
                p.processingRequirement ?? null,
                p.inputsPerCharge,
                p.nextOutputSlot,
                p.inputCount,
                [...p.inputSlots.entries()].map(([slot, item]) => [slot, itemKey(item)]),
                p.ongoingCharges.map(ch => [ch.remainingTime, ch.items.map(outItemRow)]),
                p.bonusTime,
                p.queuedEjects.map(outItemRow),
            ];
        }
    }
    if (root.__snapshotWires) {
        snapshotWires(root, out);
    }
    return out;
}

/**
 * The wires layer. Upstream empties `networks` when a recompute is queued but
 * leaves the old network objects linked until it runs, so networks are named
 * by a canonical index: the listed networks in order, then any other network
 * still linked, in the order a scan of the entities (by uid: wire, tunnel,
 * pins) meets it.
 */
function snapshotWires(root, out) {
    const wires = root.systemMgr.systems.wire;
    const index = new Map();
    const nets = [];
    const name = net => {
        if (!net) {
            return null;
        }
        if (!index.has(net)) {
            index.set(net, nets.length);
            nets.push(net);
        }
        return index.get(net);
    };
    wires.networks.forEach(name);
    for (const [, entity] of root.entityMgr.entities) {
        const c = entity.components;
        if (c.Wire) name(c.Wire.linkedNetwork);
        if (c.WireTunnel) c.WireTunnel.linkedNetworks.forEach(name);
        if (c.WiredPins) c.WiredPins.slots.forEach(s => name(s.linkedNetwork));
    }
    out.wsys = [wires.needsRecompute ? 1 : 0, rectRow(wires.staleArea.staleArea), wires.networks.length];
    const slotRow = ({ entity, slot }) => [entity.uid, entity.components.WiredPins.slots.indexOf(slot)];
    nets.forEach((net, k) => {
        out["wn:" + k] = [
            net.providers.map(slotRow),
            net.receivers.map(slotRow),
            net.allSlots.map(slotRow),
            net.wires.map(e => e.uid),
            net.tunnels.map(e => e.uid),
            itemKey(net.currentValue),
            net.valueConflict ? 1 : 0,
        ];
    });
    const pendingRow = list => list.map(p => [itemKey(p.item), p.progress]);
    for (const [uid, entity] of root.entityMgr.entities) {
        const c = entity.components;
        if (c.WiredPins) out["wl:" + uid] = c.WiredPins.slots.map(s => name(s.linkedNetwork));
        if (c.Wire) out["wi:" + uid] = [c.Wire.type, c.Wire.variant, name(c.Wire.linkedNetwork)];
        if (c.WireTunnel) out["wt:" + uid] = c.WireTunnel.linkedNetworks.map(name);
        if (c.ConstantSignal) out["cs:" + uid] = itemKey(c.ConstantSignal.signal);
        if (c.Lever) out["lv:" + uid] = c.Lever.toggled ? 1 : 0;
        if (c.LogicGate) out["lg:" + uid] = c.LogicGate.type;
        if (c.BeltReader) {
            const r = c.BeltReader;
            out["br:" + uid] = [itemKey(r.lastItem), [...r.lastItemTimes], r.lastThroughput, r.lastThroughputComputation];
        }
        if (c.Filter) {
            out["fi:" + uid] = [pendingRow(c.Filter.pendingItemsToLeaveThrough), pendingRow(c.Filter.pendingItemsToReject)];
        }
    }
}

/** Per-op delta between two snapshots: {set: {key: row}, del: [key]}. */
export function diffSnapshots(prev, next) {
    const set = {};
    const del = [];
    for (const key in next) {
        if (!(key in prev) || JSON.stringify(prev[key]) !== JSON.stringify(next[key])) {
            set[key] = next[key];
        }
    }
    for (const key in prev) {
        if (!(key in next)) {
            del.push(key);
        }
    }
    return { set, del };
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

export { globalConfig };
