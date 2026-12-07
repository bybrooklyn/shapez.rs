// Lists every click detector upstream shapez CE has live on the screen
// (its dev build keeps them in `window.activeClickDetectors`), with what
// each does when pressed and hovered: the class it adds while held and the
// styles that class gives, its click sound, its CSS transitions, and the
// `:hover` rules that match it. This is the table the buttons here are
// drawn from.
//
//   [SETUP=js | MAIN_MENU=1 [CLICKS=sel|sel]] [WIDTH=w HEIGHT=h] node upstream_clicks.mjs CONFIG_DIR > clicks.json
//
import path from "node:path";

// Playwright: from $PLAYWRIGHT (its index.mjs) or a normal install.
const { _electron: electron } = await import(process.env.PLAYWRIGHT || "playwright");

const [cfg] = process.argv.slice(2);
const out = true;
const upstream = process.env.UPSTREAM;
if (!cfg || !out || !upstream) {
    console.error("usage: UPSTREAM=dir node upstream_clicks.mjs CONFIG_DIR");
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
await win.mouse.move(size[0] - 2, size[1] - 2);
await win.waitForTimeout(500);
const list = await win.evaluate(() => {
    const props = ["opacity", "transform", "background-color", "background-image", "box-shadow", "border-radius", "color", "filter"];
    const pick = el => {
        const cs = getComputedStyle(el);
        const o = {};
        for (const p of props) {
            o[p] = cs.getPropertyValue(p);
        }
        return o;
    };
    const path = el => {
        const parts = [];
        for (let e = el; e && e !== document.body; e = e.parentElement) {
            parts.unshift(e.tagName.toLowerCase() + (e.id ? "#" + e.id : "") + [...e.classList].map(c => "." + c).join(""));
        }
        return parts.join(" > ");
    };
    // Every :hover rule whose selector, without :hover, matches.
    const hoverRules = el => {
        const out = [];
        const walk = rules => {
            for (const r of rules) {
                if (r.cssRules && !r.selectorText) {
                    walk(r.cssRules);
                    continue;
                }
                if (!r.selectorText || !r.selectorText.includes(":hover")) {
                    continue;
                }
                for (const sel of r.selectorText.split(",")) {
                    if (!sel.includes(":hover")) {
                        continue;
                    }
                    const bare = sel.replace(/:hover/g, "").trim();
                    try {
                        if (bare && el.matches(bare)) {
                            out.push({ selector: sel.trim(), css: r.style.cssText });
                        }
                    } catch (e) {}
                }
            }
        };
        for (const sheet of document.styleSheets) {
            try {
                walk(sheet.cssRules);
            } catch (e) {}
        }
        return out;
    };
    return window.activeClickDetectors
        .filter(d => d.element && document.documentElement.contains(d.element))
        .map(d => {
            const el = d.element;
            const r = el.getBoundingClientRect();
            const cs = getComputedStyle(el);
            const idle = pick(el);
            let pressed = null;
            if (d.applyCssClass) {
                const had = el.classList.contains(d.applyCssClass);
                el.classList.add(d.applyCssClass);
                const saved = el.style.transition;
                el.style.transition = "none";
                pressed = pick(el);
                if (!had) {
                    el.classList.remove(d.applyCssClass);
                }
                el.offsetWidth;
                el.style.transition = saved;
            }
            return {
                path: path(el),
                visible: r.width > 0 && r.height > 0 && cs.visibility !== "hidden" && cs.display !== "none",
                rect: [r.x, r.y, r.width, r.height].map(v => Math.round(v * 100) / 100),
                applyCssClass: d.applyCssClass,
                clickSound: d.clickSound,
                targetOnly: d.targetOnly,
                transition: cs.transition,
                cursor: cs.cursor,
                idle,
                pressed,
                hover: hoverRules(el),
            };
        });
});
console.log(JSON.stringify(list, null, 1));
await app.close();
