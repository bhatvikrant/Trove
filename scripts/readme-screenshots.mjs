// Regenerate the README screenshots (docs/screenshots/{library,map}-{light,dark}.jpg).
//
// 1. Fetches the CC0 demo photos listed in docs/screenshots/CREDITS.md from
//    Wikimedia Commons (1200px wide, ~14 MB, cached in .qa/demo-photos).
// 2. Builds the app with VITE_MOCK=demo, which swaps the Rust core for a mock
//    library of those photos (src/devMock.ts), and serves it with vite preview.
// 3. Drives headless Chrome over the DevTools protocol at 1376x834 in light and
//    dark, and writes the four JPEGs.
//
// Run: node scripts/readme-screenshots.mjs   (CHROME=/path/to/chrome to override)
import { spawn, execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = new URL("..", import.meta.url).pathname;
const QA = join(ROOT, ".qa");
const PHOTOS = join(QA, "demo-photos");
const DIST = join(QA, "demo-dist");
const OUT = join(ROOT, "docs/screenshots");
const PORT = 5397;
const CDP_PORT = 9337;
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---- 1. Photos, in CREDITS.md order (devMock.ts maps row N to demo/NN.jpg) ----
const files = [...readFileSync(join(OUT, "CREDITS.md"), "utf8").matchAll(/\(https:\/\/commons\.wikimedia\.org\/wiki\/File%3A([^)]+)\)/g)].map((m) => m[1]);
mkdirSync(PHOTOS, { recursive: true });
for (const [i, file] of files.entries()) {
  const dest = join(PHOTOS, `${String(i + 1).padStart(2, "0")}.jpg`);
  if (existsSync(dest)) continue;
  const res = await fetch(`https://commons.wikimedia.org/wiki/Special:FilePath/${file}?width=1200`, {
    headers: { "User-Agent": "trove-readme-screenshots/1.0" },
  });
  if (!res.ok) throw new Error(`${decodeURIComponent(file)}: HTTP ${res.status}`);
  writeFileSync(dest, Buffer.from(await res.arrayBuffer()));
  console.log("fetched", decodeURIComponent(file));
  await sleep(300);
}

// ---- 2. Demo build + preview server ----
execFileSync("npx", ["vite", "build", "--outDir", DIST, "--emptyOutDir"], {
  cwd: ROOT,
  env: { ...process.env, VITE_MOCK: "demo" },
  stdio: ["ignore", "ignore", "inherit"],
});
cpSync(PHOTOS, join(DIST, "demo"), { recursive: true });
const server = spawn("npx", ["vite", "preview", "--outDir", DIST, "--port", String(PORT), "--strictPort"], { cwd: ROOT, stdio: "ignore" });
const chrome = spawn(CHROME, [
  "--headless=new", `--remote-debugging-port=${CDP_PORT}`, `--user-data-dir=${mkdtempSync(join(tmpdir(), "trove-shots-"))}`,
  "--hide-scrollbars", "--no-first-run", "--no-default-browser-check", "about:blank",
], { stdio: "ignore" });

try {
  // ---- 3. Capture ----
  let target;
  for (let t = 0; t < 60 && !target; t++) {
    await sleep(500);
    try {
      const list = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
      target = list.find((x) => x.type === "page");
    } catch {}
  }
  if (!target) throw new Error("headless Chrome didn't start");
  for (let t = 0; t < 60; t++) {
    try { if ((await fetch(`http://localhost:${PORT}/`)).ok) break; } catch {}
    await sleep(500);
  }

  const sock = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => (sock.onopen = r));
  let id = 0;
  const pending = new Map();
  sock.onmessage = (e) => {
    const m = JSON.parse(e.data);
    pending.get(m.id)?.(m);
    pending.delete(m.id);
  };
  const send = (method, params = {}) =>
    new Promise((res, rej) => {
      pending.set(++id, (m) => (m.error ? rej(new Error(`${method}: ${m.error.message}`)) : res(m.result)));
      sock.send(JSON.stringify({ id, method, params }));
    });
  const js = async (expression) =>
    (await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result.value;
  const click = async (selector, text) => {
    const ok = await js(`(() => {
      const el = [...document.querySelectorAll(${JSON.stringify(selector)})].find((b) => b.textContent.trim().includes(${JSON.stringify(text)}));
      el?.click();
      return !!el;
    })()`);
    if (!ok) throw new Error(`nothing to click: ${selector} "${text}"`);
    await sleep(1200);
  };
  const imagesLoaded = () =>
    js(`new Promise((r) => { const t0 = Date.now(); (function poll() {
      const imgs = [...document.images];
      if ((imgs.length && imgs.every((i) => i.complete && i.naturalWidth > 0)) || Date.now() - t0 > 8000) r();
      else setTimeout(poll, 100);
    })(); })`);
  // The real window draws the traffic lights here (14px buttons centred at
  // x 25/48/71, y 20, as the running app reports them); a browser doesn't.
  const trafficLights = () =>
    js(`(() => {
      if (document.getElementById("tl")) return;
      const d = document.createElement("div");
      d.id = "tl";
      d.style.cssText = "position:fixed;left:18px;top:13px;display:flex;gap:9px;z-index:2147483647;pointer-events:none";
      for (const [fill, edge] of [["#ff5f57", "#e2463f"], ["#febc2e", "#e1a116"], ["#28c840", "#12ac28"]]) {
        const c = document.createElement("span");
        c.style.cssText = "width:14px;height:14px;border-radius:50%;background:" + fill + ";box-shadow:inset 0 0 0 0.5px " + edge;
        d.appendChild(c);
      }
      document.body.appendChild(d);
    })()`);
  const shot = async (name) => {
    await imagesLoaded();
    await trafficLights();
    await sleep(600);
    const { data } = await send("Page.captureScreenshot", { format: "jpeg", quality: 88 });
    writeFileSync(join(OUT, `${name}.jpg`), Buffer.from(data, "base64"));
    console.log("wrote", `docs/screenshots/${name}.jpg`);
  };

  await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", { width: 1376, height: 834, deviceScaleFactor: 1, mobile: false });
  for (const scheme of ["light", "dark"]) {
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }] });
    await send("Page.navigate", { url: `http://localhost:${PORT}/` });
    await sleep(800);
    await js("localStorage.clear(); location.reload()");
    await sleep(1200);
    await click("button, [role=button]", "Travels");
    await click(".seg-item", "Years");
    await shot(`library-${scheme}`);
    await click(".sb-item", "Map");
    await shot(`map-${scheme}`);
  }
  sock.close();
} finally {
  chrome.kill();
  server.kill();
}
