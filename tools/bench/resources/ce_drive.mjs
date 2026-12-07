// Launches a CE build, reports its main pid and when the menu and the game
// are up; stays open until stdin closes.
// usage: EXE=... [GAME=1] node ce_drive.mjs CONFIG_DIR
import path from "node:path";
const { _electron: electron } = await import(process.env.PLAYWRIGHT);
const cfg = process.argv[2];
const t0 = Date.now();
const args = (process.env.ARGS || "").split(" ").filter(Boolean);
const app = await electron.launch({
    executablePath: process.env.EXE,
    args: [...args, "--no-sandbox", "--force-device-scale-factor=1"],
    env: { ...process.env, XDG_CONFIG_HOME: path.resolve(cfg) },
});
console.log("PID", app.process().pid);
const win = await app.firstWindow();
await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].setContentSize(1280, 720));
await win.waitForSelector(".resumeGame, .playButton", { timeout: 120000 });
console.log("MENU", Date.now() - t0);
if (process.env.GAME) {
    const t1 = Date.now();
    await win.click(".resumeGame");
    await win.waitForFunction(() => document.body.id === "state_InGameState"
        && document.querySelector("#ingame_HUD_GameMenu")
        && !document.querySelector(".gameLoadingOverlay"), null, { timeout: 120000 });
    console.log("GAME", Date.now() - t1);
}
// Frames a second it draws, over 5 s after 3 s.
const fps = await win.evaluate(() => new Promise(done => {
    setTimeout(() => {
        let n = 0; const t0 = performance.now();
        const tick = () => { n++; if (performance.now() - t0 < 5000) requestAnimationFrame(tick); else done(n / ((performance.now() - t0) / 1000)); };
        requestAnimationFrame(tick);
    }, 3000);
}));
console.log("FPS", fps.toFixed(1));
process.stdin.resume();
process.stdin.on("end", async () => { await app.close(); process.exit(0); });
