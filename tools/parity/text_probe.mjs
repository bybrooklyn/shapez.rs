// Draws the sample lines of canvas text that `cargo run -p shapez-app
// --example text_probe DIR` wrote to DIR/samples.json in upstream's
// Electron build (its GameFont, Chromium's rasterizer), one per 40px row,
// and saves them as DIR/upstream.png beside shapez.rs's DIR/ours.png.
//
//   UPSTREAM=dir node text_probe.mjs CONFIG_DIR DIR
import fs from "node:fs";
import path from "node:path";

const { _electron: electron } = await import(process.env.PLAYWRIGHT || "playwright");
const [cfg, out] = process.argv.slice(2);
const upstream = process.env.UPSTREAM;
const electronDir = path.join(upstream, "electron");
const app = await electron.launch({
    executablePath: path.join(electronDir, "node_modules/electron/dist/electron"),
    args: [electronDir, "--no-sandbox", "--force-device-scale-factor=1"],
    env: { ...process.env, XDG_CONFIG_HOME: path.resolve(cfg) },
});
const win = await app.firstWindow();
await win.waitForSelector(".resumeGame, .playButton", { timeout: 60000 });
await win.evaluate(() => document.fonts.ready);
const samples = JSON.parse(fs.readFileSync(path.join(out, "samples.json")));
const dataUrl = await win.evaluate(samples => {
    const c = document.createElement("canvas");
    c.width = 480;
    c.height = samples.length * 40;
    const ctx = c.getContext("2d");
    samples.forEach((s, i) => {
        ctx.fillStyle = s.bg;
        ctx.fillRect(0, i * 40, c.width, 40);
        ctx.globalAlpha = 1;
        ctx.fillStyle = s.color;
        ctx.globalAlpha = s.alpha;
        ctx.font = (s.bold ? "bold " : "") + s.size + "px GameFont";
        ctx.textBaseline = "alphabetic";
        ctx.fillText(s.text, s.x, i * 40 + 28);
        ctx.globalAlpha = 1;
    });
    return c.toDataURL("image/png");
}, samples);
fs.writeFileSync(path.join(out, "upstream.png"), Buffer.from(dataUrl.split(",")[1], "base64"));
await app.close();
