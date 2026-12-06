// Plays a script of mouse and key input into upstream shapez CE's desktop
// build and prints what came of it: the same JSON `input_replay` prints for
// shapez.rs, so controls can be compared step for step.
//
//   node upstream_input.mjs CONFIG_DIR SCRIPT
//
// The script format is described in crates/app/examples/input_replay.rs.
// Input goes through Chromium (Playwright's mouse and keyboard), so it
// reaches the game the way a player's does. Simulation ticks are held so
// nothing moves on its own; the camera and the HUD run in real time.
import fs from "node:fs";
import path from "node:path";

const { _electron: electron } = await import(process.env.PLAYWRIGHT || "playwright");

const [cfg, scriptPath] = process.argv.slice(2);
const upstream = process.env.UPSTREAM;
if (!cfg || !scriptPath || !upstream) {
    console.error("usage: UPSTREAM=dir node upstream_input.mjs CONFIG_DIR SCRIPT");
    process.exit(2);
}
const electronDir = path.join(upstream, "electron");
const app = await electron.launch({
    executablePath: path.join(electronDir, "node_modules/electron/dist/electron"),
    args: [electronDir, "--no-sandbox", "--force-device-scale-factor=1"],
    env: { ...process.env, XDG_CONFIG_HOME: path.resolve(cfg) },
});
const win = await app.firstWindow();
win.on("pageerror", e => console.error("upstream page error:", e.message));
await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].setContentSize(1280, 720));
await win.waitForSelector(".resumeGame", { timeout: 60000 });
await win.waitForTimeout(1000);
await win.click(".resumeGame");
await win.waitForFunction(
    () => {
        const root = window.globalRoot;
        if (!root || !root.time) {
            return false;
        }
        root.time.performTicks = () => {};
        return true;
    },
    null,
    { polling: "raf", timeout: 60000 }
);
await win.waitForFunction(() => window.globalRoot.gameInitialized, null, { timeout: 60000 });
// Let the state's fade-in finish so the first input isn't swallowed.
await win.waitForTimeout(1500);
// The camera may have moved since loading (none expected); start where the
// savegame put it, as input_replay does.
const buttons = { left: "left", right: "right", middle: "middle" };
const lines = fs.readFileSync(scriptPath, "utf8").split("\n");
for (const raw of lines) {
    const line = raw.split("#")[0].trim();
    if (!line) {
        continue;
    }
    const [op, a, b] = line.split(/\s+/);
    switch (op) {
        case "move":
            await win.mouse.move(+a, +b);
            break;
        case "down":
            await win.mouse.down({ button: buttons[a] });
            break;
        case "up":
            await win.mouse.up({ button: buttons[a] });
            break;
        case "key":
            await win.keyboard.press(a);
            break;
        case "keydown":
            await win.keyboard.down(a);
            break;
        case "keyup":
            await win.keyboard.up(a);
            break;
        case "wheel":
            await win.mouse.wheel(0, +a);
            break;
        case "shot":
            await win.screenshot({ path: path.join(process.env.SHOT_DIR || ".", a) });
            continue;
        case "wait":
            await win.waitForTimeout(+a);
            continue;
        case "stats_demo":
            // Made-up statistics, the same input_replay's stats_demo fills.
            // This dev build cuts analytics slices of 1 s, not 10; the rate
            // shapez.rs shows is per 10 s slice, so divide here to match.
            await win.evaluate(() => {
                const root = window.globalRoot;
                const pa = root.productionAnalytics;
                const P = pa.history.produced;
                const D = pa.history.delivered;
                for (let i = 0; i < P.length; i++) {
                    P[i]["CuCuCuCu"] = ((i * 37) % 23) + 5;
                    if (i >= 60) P[i]["RuRuRuRu"] = (i - 60) * 2;
                    if (i == 95) P[i]["SuSuSuSu"] = 7;
                    if (i == 98) P[i]["WuWuWuWu"] = 12;
                    if (i >= 90) P[i]["CuRuSuWu"] = 3;
                    if (i >= 50) D[i]["CuCuCuCu"] = i % 5;
                }
                root.hubGoals.storedShapes["CuCuCuCu"] = 1234567;
                root.hubGoals.storedShapes["RuRuRuRu"] = 42;
                const raw = pa.getCurrentShapeRateRaw.bind(pa);
                pa.getCurrentShapeRateRaw = (source, def) => raw(source, def) / 10;
            });
            continue;
        default:
            throw new Error(`can't read ${JSON.stringify(line)}`);
    }
    // One frame between inputs, as input_replay runs.
    await win.evaluate(() => new Promise(r => requestAnimationFrame(() => r())));
}
const state = await win.evaluate(() => {
    const r = window.globalRoot;
    const all = r.entityMgr.entities;
    const entities = (all instanceof Map ? [...all.values()] : [...all])
        .filter(e => e.components.StaticMapEntity && !e.queuedForDestroy && !e.destroyed)
        .map(e => {
            const s = e.components.StaticMapEntity;
            return [s.code, s.origin.x, s.origin.y, s.rotation];
        })
        .sort((p, q) => p[0] - q[0] || p[1] - q[1] || p[2] - q[2] || p[3] - q[3]);
    const placer = r.hud.parts.buildingPlacer;
    const meta = placer && placer.currentMetaBuilding.get();
    return {
        center: [r.camera.center.x, r.camera.center.y],
        zoom: r.camera.zoomLevel,
        selected: meta ? meta.getId() : null,
        shop: !!(r.hud.parts.shop && r.hud.parts.shop.visible),
        menu: !!r.hud.parts.settingsMenu.visible,
        stats: !!r.hud.parts.statistics.visible,
        stats_view: (s => [s.dataSource, s.displayMode, s.sorted, s.currentUnit])(r.hud.parts.statistics),
        dialogs: r.hud.parts.dialogs.dialogStack.length,
        entities,
    };
});
console.log(JSON.stringify(state));
await app.close();
