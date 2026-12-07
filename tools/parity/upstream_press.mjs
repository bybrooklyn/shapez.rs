// Plays mouse steps in upstream shapez CE's desktop build and screenshots
// the frames between them, for comparing hover and press-down states with
// `menu_shot`'s steps of the same names.
//
//   [SETUP=js | MAIN_MENU=1 [CLICKS=sel|sel]] [WIDTH=w HEIGHT=h] node upstream_press.mjs CONFIG_DIR STEP...
//
// Steps: `move X Y`, `down X Y`, `up X Y`, `run MS` (waits), `snap PATH`, and
// `at MS PATH`: holds every running CSS transition and animation MS after it
// began, screenshots, then lets them go on (so a frame 40 ms into a hover
// fade is exactly that, whatever the screenshot costs).
//
// CONFIG_DIR holds `shapez-ce/saves/` (as written by `parity_shot save`).
// Needs upstream's dev server on localhost:3005 (`gulp serve.standalone`) and
// its Electron shell built (see README.md). The game is frozen as soon as it
// has loaded: no simulation ticks, and the clock held at the savegame's time,
// so the frame matches what shapez.rs draws from the same file.
import path from "node:path";

// Playwright: from $PLAYWRIGHT (its index.mjs) or a normal install.
const { _electron: electron } = await import(process.env.PLAYWRIGHT || "playwright");

const [cfg, ...steps] = process.argv.slice(2);
const out = steps.length > 0;
const upstream = process.env.UPSTREAM;
if (!cfg || !out || !upstream) {
    console.error("usage: UPSTREAM=dir node upstream_press.mjs CONFIG_DIR STEP...");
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
// Out of the way: a corner no button covers.
await win.mouse.move(size[0] - 2, size[1] - 2);
await win.waitForTimeout(500);
for (let i = 0; i < steps.length; ) {
    const step = steps[i];
    if (step === "move" || step === "down" || step === "up") {
        await win.mouse.move(+steps[i + 1], +steps[i + 2]);
        if (step === "down") {
            await win.mouse.down();
        } else if (step === "up") {
            await win.mouse.up();
        }
        i += 3;
    } else if (step === "run") {
        await win.waitForTimeout(+steps[i + 1]);
        i += 2;
    } else if (step === "snap") {
        await win.screenshot({ path: steps[i + 1] });
        i += 2;
    } else if (step === "at") {
        const ms = +steps[i + 1];
        await win.evaluate(t => {
            window.__held = document.getAnimations().filter(a => a.playState === "running");
            for (const a of window.__held) {
                a.pause();
                a.currentTime = t;
            }
        }, ms);
        await win.screenshot({ path: steps[i + 2] });
        await win.evaluate(() => {
            for (const a of window.__held) {
                a.play();
            }
        });
        i += 3;
    } else {
        throw new Error("can't read step " + step);
    }
}
await app.close();
