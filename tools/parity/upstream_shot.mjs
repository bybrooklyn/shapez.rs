// Screenshots a savegame in upstream shapez CE's desktop build.
//
//   [SETUP=js | MAIN_MENU=1 [CLICKS=sel|sel]] [MOUSE_X=x MOUSE_Y=y] [WIDTH=w HEIGHT=h] node upstream_shot.mjs CONFIG_DIR OUT.png [SETTLE_MS] [CSS_SELECTOR]
//
// With a selector, also prints the layout of every element it matches (and
// their descendants): boxes, text and the computed styles that matter for
// drawing, so HUD parts can be laid out from upstream's real CSS.
//
// CONFIG_DIR holds `shapez-ce/saves/` (as written by `parity_shot save`).
// Needs upstream's dev server on localhost:3005 (`gulp serve.standalone`) and
// its Electron shell built (see README.md). The game is frozen as soon as it
// has loaded: no simulation ticks, and the clock held at the savegame's time,
// so the frame matches what shapez.rs draws from the same file.
import path from "node:path";

// Playwright: from $PLAYWRIGHT (its index.mjs) or a normal install.
const { _electron: electron } = await import(process.env.PLAYWRIGHT || "playwright");

const [cfg, out, settle = "4000", probe] = process.argv.slice(2);
const upstream = process.env.UPSTREAM;
if (!cfg || !out || !upstream) {
    console.error("usage: UPSTREAM=dir node upstream_shot.mjs CONFIG_DIR OUT.png [SETTLE_MS]");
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
// $WIDTH x $HEIGHT: the window's content size (1280 x 720).
const size = [+(process.env.WIDTH || 1280), +(process.env.HEIGHT || 720)];
await app.evaluate(({ BrowserWindow }, [w, h]) => BrowserWindow.getAllWindows()[0].setContentSize(w, h), size);
await win.waitForSelector(".resumeGame, .playButton", { timeout: 60000 });
await win.waitForTimeout(1000);
// $MAIN_MENU: stay on the main menu (no game is loaded).
const mainMenu = !!process.env.MAIN_MENU;
// $CLICKS: on the main menu, CSS selectors to click in turn ("|" between
// them), each followed by half a second for the state to fade; `wait:MS`
// waits, `type:TEXT` types.
if (mainMenu && process.env.CLICKS) {
    for (const selector of process.env.CLICKS.split("|")) {
        if (selector.startsWith("wait:")) {
            await win.waitForTimeout(+selector.slice(5));
            continue;
        }
        if (selector.startsWith("type:")) {
            await win.keyboard.type(selector.slice(5));
            continue;
        }
        await win.click(selector);
        await win.waitForTimeout(500);
    }
}
if (!mainMenu) {
await win.click(".resumeGame");
// Freeze on the first frame the game root exists, before it ticks.
await win.waitForFunction(
    () => {
        const root = window.globalRoot;
        if (!root || !root.time) {
            return false;
        }
        const t = root.time;
        const frozen = t.realtimeSeconds;
        t.performTicks = () => {};
        t.updateRealtimeNow = () => {
            t.realtimeSeconds = frozen;
        };
        return true;
    },
    null,
    { polling: "raf", timeout: 60000 }
);
await win.waitForFunction(() => window.globalRoot.gameInitialized, null, { timeout: 60000 });
// $SETUP: script run in the page once the game is up (to open a dialog or
// a menu), with `root` bound to the game root.
if (process.env.SETUP) {
    await win.evaluate(src => new Function("root", src)(window.globalRoot), process.env.SETUP);
}
}
// A free spot, away from screen edges (edge panning) and HUD parts.
await win.mouse.move(+(process.env.MOUSE_X || 640), +(process.env.MOUSE_Y || 300));
await win.waitForTimeout(+settle);
const info = mainMenu ? { mainMenu: true } : await win.evaluate(() => {
    const r = window.globalRoot;
    return {
        center: [r.camera.center.x, r.camera.center.y],
        zoom: r.camera.zoomLevel,
        time: r.time.timeSeconds,
        realtime: r.time.realtimeSeconds,
        size: [innerWidth, innerHeight],
        dpr: devicePixelRatio,
    };
});
console.log(JSON.stringify(info));
if (probe) {
    const layout = await win.evaluate(selector => {
        const props = [
            "font-family", "font-size", "font-weight", "line-height", "letter-spacing",
            "color", "background-color", "background-image", "background-size",
            "border-radius", "opacity", "text-transform", "padding", "transform", "box-shadow",
        ];
        const out = [];
        for (const root of document.querySelectorAll(selector)) {
            for (const el of [root, ...root.querySelectorAll("*")]) {
                const r = el.getBoundingClientRect();
                if (r.width === 0 && r.height === 0) {
                    continue;
                }
                const cs = getComputedStyle(el);
                const style = {};
                for (const p of props) {
                    style[p] = cs.getPropertyValue(p);
                }
                const own = [...el.childNodes].filter(n => n.nodeType === 3).map(n => n.textContent.trim()).join(" ");
                out.push({
                    tag: el.tagName.toLowerCase(),
                    cls: el.className && el.className.baseVal === undefined ? el.className : "",
                    rect: [r.x, r.y, r.width, r.height].map(v => Math.round(v * 100) / 100),
                    text: own,
                    style,
                });
            }
        }
        return out;
    }, probe);
    console.log(JSON.stringify(layout, null, 1));
}
await win.screenshot({ path: out });
await app.close();
