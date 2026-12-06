// Runs fixture scenarios against the real upstream world (world_harness.mjs)
// and records, for every operation, upstream's result and the change in the
// full simulation state (see snapshotWorld in world_harness.mjs for the keys).
//
// Scenario spec:
//   { name, params: { seed, tickRate, improvements, goals?, wires? }, ops: [...], lowerLayerProbes: [[x, y]...] }
// (goals: true = a new regular game with the hub and the real goal/upgrade
// machinery and production statistics; wires: true = snapshot the wires
// layer too; see createWorld.)
// Operations:
//   { op: "place", building, variant?, x, y, rotation }  -> uid | null
//   { op: "remove", x, y, layer? }                       -> bool (layer: "regular" | "wires")
//   { op: "signal", x, y, item }                         -> bool (constant signal's value; item null clears)
//   { op: "lever", x, y }                                -> bool (flips a lever)
//   { op: "clear", x, y }                                -> bool (mass selector clear, B)
//   { op: "insert", x, y, item }                         -> bool | null (no belt there)
//   { op: "tick", n }                                    -> logic ticks run (n)
//   { op: "advance", ms }                                -> logic ticks run (GameTime.performTicks)
//   { op: "improve", key, value }                        -> null (sets upgradeImprovements[key])
//   { op: "deliver", shape, n? }                         -> null (hub receives the shape n times)
//   { op: "deliverGoal", n? }                            -> null (hub receives the current goal shape n times)
//   { op: "unlock", upgrade }                            -> bool (HubGoals.tryUnlockUpgrade)
//   { op: "setLevel", level }                            -> null (jump to a level, recompute the goal)
//   { op: "blueprint", from: [x0, y0, x1, y1], cut, rotate, at: [[x, y]...] }
//                                                         -> { cost, clicks } | null (copy/cut and paste)
//   { op: "save" }                                       -> the savegame dump (SavegameSerializer)
//   { op: "load" }                                       -> null (a fresh game loaded from the last save)
// Recorded per op: `result` and `d` = { set: {key: row}, del: [key] } relative
// to the state after the previous op (the first delta is relative to {}).

import { createWorld, diffSnapshots, snapshotChunks, itemKey } from "./world_harness.mjs";

export function runScenario(spec, integrityReports) {
    let world = createWorld(spec.params);
    let lastDump = null;
    const ops = [];
    let prev = {};
    const init = world.snapshot();
    const initDelta = diffSnapshots(prev, init);
    prev = init;
    for (const op of spec.ops) {
        let result;
        switch (op.op) {
            case "place":
                result = world.place(op.building, op.variant ?? "default", op.x, op.y, op.rotation);
                break;
            case "remove":
                result = world.remove(op.x, op.y, op.layer ?? "regular");
                break;
            case "signal":
                result = world.signal(op.x, op.y, op.item);
                break;
            case "lever":
                result = world.lever(op.x, op.y);
                break;
            case "clear":
                result = world.clear(op.x, op.y);
                break;
            case "insert":
                result = world.insert(op.x, op.y, op.item);
                break;
            case "tick":
                result = 0;
                for (let i = 0; i < op.n; ++i) {
                    result += world.tick();
                }
                break;
            case "advance":
                result = world.advance(op.ms);
                break;
            case "improve":
                world.setImprovement(op.key, op.value);
                result = null;
                break;
            case "deliver":
                for (let i = 0; i < (op.n ?? 1); ++i) {
                    world.deliver(op.shape);
                }
                result = null;
                break;
            case "deliverGoal":
                for (let i = 0; i < (op.n ?? 1); ++i) {
                    world.deliver(world.root.hubGoals.currentGoal.definition.getHash());
                }
                result = null;
                break;
            case "blueprint":
                result = world.blueprint(op.from, op.cut ?? false, op.rotate ?? 0, op.at);
                break;
            case "unlock":
                result = world.unlock(op.upgrade);
                break;
            case "setLevel":
                world.setLevel(op.level);
                result = null;
                break;
            case "save":
                result = lastDump = world.save();
                break;
            case "load":
                world = createWorld({ ...spec.params, dump: JSON.parse(JSON.stringify(lastDump)) });
                result = null;
                break;
            default:
                throw new Error("unknown op " + op.op);
        }
        const state = world.snapshot();
        ops.push({ ...op, result, d: diffSnapshots(prev, state) });
        prev = state;
        // Upstream's own (dev-only) belt path integrity checker, for information.
        for (const path of world.root.systemMgr.systems.belt.beltPaths) {
            try {
                path.debug_checkIntegrity("oracle");
            } catch (err) {
                integrityReports.push(spec.name + " op#" + (ops.length - 1) + ": " + err.message);
                break;
            }
        }
    }
    const probes = [];
    for (const [x, y] of spec.lowerLayerProbes ?? []) {
        probes.push({ x, y, item: itemKey(world.root.map.getLowerLayerContentXY(x, y)) });
    }
    return {
        name: spec.name,
        params: spec.params,
        systemOrder: world.systemOrder,
        init: initDelta,
        ops,
        chunks: snapshotChunks(world.root),
        lowerLayerProbes: probes,
    };
}

// Deterministic PRNG (mulberry32) so fixtures are reproducible.
export function mulberry32(seed) {
    let a = seed >>> 0;
    return function () {
        a |= 0;
        a = (a + 0x6d2b79f5) | 0;
        let t = Math.imul(a ^ (a >>> 15), 1 | a);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}
