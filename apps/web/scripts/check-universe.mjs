import { spawn, spawnSync } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function fail(message) {
  console.error(message);
  process.exit(1);
}

function rgb(hex) {
  const value = hex.replace("#", "");
  const n = Number.parseInt(value, 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
}

async function expectPaint(page, selector, property, hex, label) {
  const actual = await page.locator(selector).first().evaluate((el, name) => getComputedStyle(el)[name], property);
  if (actual !== rgb(hex)) fail(`${label}: ${selector} ${property} ${actual}, expected ${rgb(hex)}`);
}

function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      const port = typeof address === "object" && address ? address.port : 0;
      server.close(() => resolve(port));
    });
  });
}

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // The server is still starting.
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/universe/acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`universe acceptance checks exited ${unit.status}`);

const port = await freePort();
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(port), "--strictPort"], {
  cwd: webRoot,
  stdio: ["ignore", "pipe", "pipe"],
});
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

const forbidden = [
  ["T3", " Code"],
  ["T3", "'s"],
  ["t3", "co", "de"],
  ["T3", " logo"],
  ["T3", " name"],
  ["pingdotgg/", "t3", "co", "de"],
].map((parts) => parts.join(""));

try {
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${port}/`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });

  await page.goto(`http://127.0.0.1:${port}/`);
  if ((await page.locator('a[href*="universe"]').count()) !== 0) {
    fail("home offers Universe while the feature flag is off");
  }

  await page.goto(`http://127.0.0.1:${port}/universe`);
  await page.waitForSelector('[data-universe-flag="off"]');
  if ((await page.locator("[data-star-id]").count()) !== 0) fail("flag off rendered stars");
  if ((await page.locator("canvas").count()) !== 0) fail("flag off rendered a canvas");
  const offText = await page.locator("body").innerText();
  if (!offText.includes("Universe and Brain are off")) fail("missing off state");

  await page.goto(`http://127.0.0.1:${port}/?universe=1`);
  const href = await page.locator('a[href*="universe"]').getAttribute("href");
  if (href !== "/universe?universe=1") fail(`home link ${href}`);

  await page.goto(`http://127.0.0.1:${port}/universe?universe=1`);
  await page.waitForSelector('[data-layout-source="worker"]');
  await page.waitForSelector('[data-star-id="file-board"]');
  const banner = await page.locator("[data-banner]").innerText();
  if (!banner.includes("MOCK") || !banner.includes("STUB") || !banner.includes("Stage 2 prep")) {
    fail(`banner ${banner}`);
  }
  if ((await page.locator("canvas").count()) !== 0) fail("prep rendered a canvas");
  if ((await page.locator("[data-solver]").getAttribute("data-solver")) !== "stub") fail("solver is not the stub");
  if ((await page.locator("[data-animated]").getAttribute("data-animated")) !== "false") fail("view claims animation");
  if ((await page.locator("[data-fold-duration]").getAttribute("data-fold-duration")) !== "900") {
    fail("fold duration");
  }
  if ((await page.locator('[data-replay="disabled"]').count()) !== 1) fail("replay control");
  const filament = page.locator('[data-filament-kind="call"]');
  if ((await filament.getAttribute("data-filament-from")) !== "file-events") fail("filament from");
  if ((await filament.getAttribute("data-filament-to")) !== "file-board") fail("filament to");
  if ((await filament.getAttribute("data-filament-symbol")) !== "apply") fail("filament symbol");
  if ((await page.locator("[data-filament-kind]").count()) !== 1) fail("dropped filament was shown");
  if ((await page.locator("[data-comet-event]").count()) !== 1) fail("comet count");
  if ((await page.locator('[data-comet-event="evt-1"]').getAttribute("data-comet-action")) !== "write") {
    fail("comet action");
  }
  const boardSize = await page.locator('[data-star-id="file-board"]').getAttribute("data-size");
  const appSize = await page.locator('[data-star-id="file-app"]').getAttribute("data-size");
  if (boardSize !== "2" || appSize !== "0.4") fail(`sizes ${boardSize} ${appSize}`);

  await expectPaint(page, '.sky-shell[data-mode="universe"]', "backgroundColor", "#050508", "universe canvas");
  await expectPaint(page, '.sky-swatch[data-token="universe-star"]', "backgroundColor", "#ffffff", "star token");
  await expectPaint(page, '.sky-swatch[data-token="universe-filament"]', "backgroundColor", "#1c222c", "filament token");
  await expectPaint(page, '.sky-swatch[data-token="universe-comet-read"]', "backgroundColor", "#4ca8e8", "comet read token");
  await expectPaint(page, '.sky-swatch[data-token="universe-comet-write"]', "backgroundColor", "#ffffff", "comet write token");
  await expectPaint(page, '.sky-swatch[data-token="universe-needs-you"]', "backgroundColor", "#e6c07a", "needs-you token");
  await expectPaint(page, '.sky-swatch[data-token="universe-gate-fail"]', "backgroundColor", "#ffb4ab", "gate failure token");
  await expectPaint(page, '.sky-swatch[data-token="universe-overlap"]', "backgroundColor", "#6ec4ff", "overlap token");
  await expectPaint(page, '[data-filament-kind="call"]', "color", "#e6ebf0", "filament text");
  await expectPaint(page, '[data-filament-kind="call"] .sky-swatch', "backgroundColor", "#1c222c", "filament row");
  await expectPaint(page, '[data-comet-event="evt-1"]', "color", "#ffffff", "write comet row");
  await expectPaint(page, '[data-plot-star="file-board"]', "fill", "#ffffff", "plot star");
  await expectPaint(page, ".sky-plot-filament", "stroke", "#1c222c", "plot filament");
  await expectPaint(page, '[data-plot-comet-action="write"]', "fill", "#ffffff", "plot write comet");
  if ((await page.locator('[data-plot-star="file-board"]').getAttribute("cx")) !== "8") fail("plot x");
  if ((await page.locator('[data-plot-star="file-board"]').getAttribute("cy")) !== "36") fail("plot y");
  if ((await page.locator("[data-plot-star]").count()) !== 3) fail("plot star count");
  if ((await page.locator('[data-sky-plot="MOCK"]').count()) !== 1) fail("plot is not labeled MOCK");
  const alerts = await page.locator("[data-sky-alerts]").innerText();
  if (!alerts.includes("MOCK") || !alerts.includes("no needs-you, gate-failure, or overlap event")) {
    fail(`alerts ${alerts}`);
  }
  for (const mark of ["needs-you", "gate-fail", "overlap"]) {
    if ((await page.locator(`[data-mark="${mark}"]`).getAttribute("data-mark-count")) !== "0") {
      fail(`${mark} count is not the stub zero`);
    }
  }
  if ((await page.locator('[data-folder="crates"]').count()) !== 1) fail("crates arm");
  if ((await page.locator('[data-folder="apps"]').count()) !== 1) fail("apps arm");
  if ((await page.locator("canvas").count()) !== 0) fail("token polish rendered a canvas");

  await page.locator('[data-star-id="file-board"]').focus();
  await page.keyboard.press("Enter");
  const inspector = await page.locator("[data-inspector-star]").innerText();
  if (!inspector.includes("jarvis-board")) fail(`inspector ${inspector}`);

  await page.locator("[data-sky-search]").fill("App.tsx");
  if ((await page.locator("[data-star-id]").count()) !== 1) fail("search did not filter the list");
  if ((await page.locator("[data-plot-star]").count()) !== 1) fail("plot did not follow the search");
  await page.locator("[data-sky-search]").fill("");

  const rail = await page.locator(".sky-rail").boundingBox();
  const center = await page.locator(".sky-center").boundingBox();
  const inspectorBox = await page.locator(".sky-inspector").boundingBox();
  if (!rail || !center || !inspectorBox) fail("missing shell boxes");
  if (!(rail.x < center.x && center.x < inspectorBox.x)) fail("desktop shell is not rail, center, inspector");

  await page.locator(".sky-shell").focus();
  await page.keyboard.press("8");
  await page.waitForSelector('[data-mode="brain"]');
  await page.waitForSelector('[data-lobe="bank-user"]');
  await page.waitForSelector('[data-lesson="lesson-log"]');
  if ((await page.locator('[data-lesson="lesson-log"]').getAttribute("data-brightness")) !== "0.8") {
    fail("lesson brightness");
  }
  if ((await page.locator('[data-lesson="lesson-log"]').getAttribute("data-lesson-stars")) !== "file-events") {
    fail("lesson stars");
  }
  if ((await page.locator('[data-lesson="lesson-old"]').getAttribute("data-brightness")) !== "0.1") {
    fail("retiring lesson");
  }
  if ((await page.locator('[data-lesson="lesson-missing-bank"]').count()) !== 0) fail("unknown bank lesson rendered");
  if ((await page.locator('[data-synapse-kind="recall"]').count()) !== 1) fail("recall synapse");
  await expectPaint(page, '.sky-swatch[data-token="brain-lobe"]', "backgroundColor", "#11141b", "lobe token");
  await expectPaint(page, '.sky-swatch[data-token="brain-neuron"]', "backgroundColor", "#ffffff", "neuron token");
  await expectPaint(page, '.sky-swatch[data-token="brain-lesson"]', "backgroundColor", "#6ec4ff", "lesson token");
  await expectPaint(page, '.sky-swatch[data-token="brain-lesson-dim"]', "backgroundColor", "#9aa6b2", "dim lesson token");
  await expectPaint(page, '.sky-swatch[data-token="brain-synapse"]', "backgroundColor", "#1c222c", "synapse token");
  await expectPaint(page, '.sky-swatch[data-token="brain-spark"]', "backgroundColor", "#6ec4ff", "spark token");
  await expectPaint(page, '[data-lobe="bank-user"]', "backgroundColor", "#11141b", "lobe row");
  await expectPaint(page, '[data-lesson="lesson-log"] .lesson-name', "color", "#6ec4ff", "lesson row");
  await expectPaint(page, '[data-lesson="lesson-old"] .lesson-name', "color", "#9aa6b2", "dim lesson row");
  await expectPaint(page, '[data-synapse-kind="recall"]', "color", "#e6ebf0", "spark text");
  await expectPaint(page, '[data-synapse-kind="recall"] .sky-swatch', "backgroundColor", "#6ec4ff", "spark row");
  await expectPaint(page, '[data-synapse-kind="link"]', "color", "#e6ebf0", "synapse text");
  await expectPaint(page, '[data-synapse-kind="link"] .sky-swatch', "backgroundColor", "#1c222c", "synapse row");
  const foldNote = await page.locator("[data-fold-paint]").innerText();
  if (!foldNote.includes("MOCK") || !foldNote.includes("900ms") || !foldNote.includes("not played")) {
    fail(`fold note ${foldNote}`);
  }
  const body = await page.locator("body").innerText();
  if (!body.includes("Memory service is not connected")) fail("memory service looks connected");
  if ((await page.locator("canvas").count()) !== 0) fail("brain mode rendered a canvas");

  await page.setViewportSize({ width: 390, height: 800 });
  const railNarrow = await page.locator(".sky-rail").boundingBox();
  const centerNarrow = await page.locator(".sky-center").boundingBox();
  const inspectorNarrow = await page.locator(".sky-inspector").boundingBox();
  if (!railNarrow || !centerNarrow || !inspectorNarrow) fail("missing narrow boxes");
  if (!(railNarrow.y < centerNarrow.y && centerNarrow.y < inspectorNarrow.y)) {
    fail("narrow shell did not stack");
  }

  await page.keyboard.press("7");
  await page.waitForSelector('[data-mode="universe"]');
  await page.keyboard.press("g");
  if ((await page.locator('[data-mode="universe"]').count()) !== 1) fail("G replay changed the view");
  if ((await page.locator("[data-star-id]").count()) !== 3) fail("G replay invented stars");

  const html = await page.content();
  for (const phrase of forbidden) {
    if (html.includes(phrase)) fail(`upstream editor branding: ${phrase}`);
  }

  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`http://127.0.0.1:${port}/brain?universe=1`);
  await page.waitForSelector('[data-layout-source="worker"]');
  await page.waitForSelector('[data-fold-duration="0"]');
  if ((await page.locator("[data-animated]").getAttribute("data-animated")) !== "false") fail("reduced motion animates");
  if ((await page.locator("[data-worker-reduced-motion]").getAttribute("data-worker-reduced-motion")) !== "true") {
    fail("worker did not see reduced motion");
  }
  if ((await page.locator('[data-mode="brain"]').count()) !== 1) fail("brain route");

  await browser.close();
  console.log("universe and brain prep: flag, worker stub, filaments, fold, list view");
} finally {
  web.kill();
}
