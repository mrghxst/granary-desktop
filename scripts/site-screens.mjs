#!/usr/bin/env node
// Captures the website's screenshots (site/public/screens/*.webp) from a debug build on the mock server.
//
// Artwork and clips (bash, repo root; needs Pillow, NumPy and ffmpeg):
//   python scripts/gen-mock-art.py <tmp>/art && node scripts/site-screens.mjs clips <tmp>
// Then start Vite (pnpm --filter desktop dev) and target/debug/granary.exe with: GRANARY_MOCK_SERVER=1,
// GRANARY_MOCK_ART=<tmp>/art, GRANARY_MOCK_MEDIA=<tmp>/media, APPDATA=<tmp>/roaming and LOCALAPPDATA=<tmp>/local (a
// throwaway profile; `clips` writes its settings with display switching off),
// WEBVIEW2_USER_DATA_FOLDER=<tmp>/wv2, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9334
//   node scripts/site-screens.mjs shoot <tmp>
//
// The player shot is the real overlay over the frame of the clip mpv is showing: DevTools captures only the WebView.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [mode, tmp] = process.argv.slice(2);
const OUT = "site/public/screens";
const PORT = 9334;
const CLIP = "m4"; // Paper Satellites: an SDR title with a resume point
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const ffmpeg = (...a) => execFileSync("ffmpeg", ["-v", "error", "-y", ...a], { stdio: "inherit" });

if (mode === "clips") {
  const media = join(tmp, "media");
  mkdirSync(media, { recursive: true });
  const still = ["-loop", "1", "-framerate", "1", "-i", join(tmp, "art", `backdrop-${CLIP}.png`)];
  const silence = ["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"];
  const encode = ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "32k"];
  ffmpeg(...still, ...silence, "-t", String(109 * 60), ...encode, join(media, "sdr_h264_1080p.mkv"));
  ffmpeg(...still, ...silence, "-t", "60", ...encode, join(media, "sdr_h264_23976.mkv"));
  const config = join(tmp, "roaming", "Granary");
  mkdirSync(config, { recursive: true });
  writeFileSync(
    join(config, "settings.json"),
    JSON.stringify({ language: "en", posterTags: true, display: { hdrMode: "off", refresh: "never" } }),
  );
  process.exit(0);
}
if (mode !== "shoot") throw new Error("usage: site-screens.mjs clips|shoot <tmp>");

const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
const ws = new WebSocket(list.find((t) => t.type === "page").webSocketDebuggerUrl);
await new Promise((r, j) => {
  ws.onopen = r;
  ws.onerror = j;
});
let id = 0;
const pending = new Map();
ws.onmessage = (m) => {
  const d = JSON.parse(String(m.data));
  pending.get(d.id)?.(d);
  pending.delete(d.id);
};
const send = (method, params = {}) =>
  new Promise((resolve, reject) => {
    pending.set(++id, (d) => (d.error ? reject(new Error(JSON.stringify(d.error))) : resolve(d.result)));
    ws.send(JSON.stringify({ id, method, params }));
  });
const run = async (body) => {
  const r = await send("Runtime.evaluate", {
    expression: `(async () => {
      const find = (sel, text) => [...document.querySelectorAll(sel)].find((e) => text.test((e.getAttribute("aria-label") ?? e.textContent).trim()));
      const fill = (el, v) => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(el, v); el.dispatchEvent(new Event("input", { bubbles: true })); };
      ${body} })()`,
    awaitPromise: true,
    returnByValue: true,
  });
  if (r.exceptionDetails) throw new Error(`${body}: ${r.exceptionDetails.exception?.description}`);
  return r.result.value;
};
const until = async (expr) => {
  for (let i = 0; i < 80; i++, await sleep(250)) if (await run(`return !!(${expr})`)) return;
  throw new Error(`timed out: ${expr}`);
};
const go = async (path, settle = 2500) => {
  await run(`location.hash = ${JSON.stringify(path)}; document.querySelector("main")?.scrollTo(0, 0); return 1`);
  await sleep(settle);
};
const shot = async (name, format = "webp") => {
  const { data } = await send("Page.captureScreenshot", { format, ...(format === "webp" ? { quality: 88 } : {}) });
  const file = join(format === "webp" ? OUT : tmp, `${name}.${format}`);
  writeFileSync(file, Buffer.from(data, "base64"));
  console.log(file);
  return file;
};

await send("Emulation.setDeviceMetricsOverride", { width: 1600, height: 1000, deviceScaleFactor: 1.5, mobile: false });
await sleep(1500);
const server = async () => /^.*servers\/[0-9a-f-]{36}/.exec(await run(`return location.hash`))?.[0];
if (!(await server())) {
  await go("#/servers/add", 1000);
  await until(`document.querySelector("input")`);
  await run(`fill(document.querySelector("input"), "media.example.test"); return 1`);
  await run(`find("button", /^Check$/).click(); return 1`);
  await until(`find("button", /^Add server$/)`);
  await run(`find("button", /^Add server$/).click(); return 1`);
  await until(`document.querySelector("input[type=password]")`);
  await run(`const i = document.querySelectorAll("input"); fill(i[0], "alice"); fill(i[1], "pw"); return 1`);
  await run(`find("button", /^Sign in$/).click(); return 1`);
  await until(`find("button", /Alice/)`);
  await run(`find("button", /Alice/).click(); return 1`);
  await until(`location.hash.includes("/home") && document.querySelector("img")`);
}
const base = await server();
await go(`${base}/home`, 4000);
await shot("home");
await go(`${base}/library/1`);
await run(`find("button,a,[role=tab]", /^Library$/)?.click(); return 1`);
await sleep(2000);
await shot("library");
await go(`${base}/item/m1`);
await shot("detail");
await run(`find("button", /^Audio/).click(); return 1`);
await sleep(600);
await shot("detail-audio");
await go(`${base}/item/s1`);
await shot("series");
await go(`${base}/item/b2`);
await shot("book");
await go(`${base}/person/p2`);
await shot("person");
await go(`${base}/settings`);
await run(`[...document.querySelectorAll("h2,h3")].find((h) => h.textContent === "Streaming quality")?.scrollIntoView(); return 1`);
await sleep(600);
await shot("settings");

await go(`${base}/item/b2`);
await run(`find("button", /^(Listen|Resume)/).click(); return 1`);
await until(`document.querySelector("[data-testid=audiobook-view]")`);
await sleep(4000);
await run(`find("button", /^Chapters$/).click(); return 1`);
await sleep(1200);
await shot("audiobook");
await run(`find("button", /^Back$/).click(); return 1`);
await sleep(2000);

await send("Emulation.setDeviceMetricsOverride", { width: 1600, height: 900, deviceScaleFactor: 1.5, mobile: false });
await go(`${base}/item/${CLIP}`);
await run(`find("button", /^(Play|Resume)/).click(); return 1`);
await sleep(8000);
for (const x of [700, 720, 740]) await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y: 500 });
await sleep(700);
await send("Emulation.setDefaultBackgroundColorOverride", { color: { r: 0, g: 0, b: 0, a: 0 } });
const overlay = await shot("overlay", "png");
await run(`(find("button", /^Back$/) ?? find("button", /^Stop/))?.click(); return 1`);
const at = "2715";
ffmpeg("-ss", at, "-i", join(tmp, "media", "sdr_h264_1080p.mkv"), "-i", overlay, "-frames:v", "1", "-filter_complex",
  "[0:v]scale=2400:-2,pad=2400:1350:0:(oh-ih)/2:black,format=rgba[v];[v][1:v]overlay,format=rgb24", join(tmp, "player.png"));
ffmpeg("-i", join(tmp, "player.png"), "-c:v", "libwebp", "-quality", "88", join(OUT, "player.webp"));
ws.close();
