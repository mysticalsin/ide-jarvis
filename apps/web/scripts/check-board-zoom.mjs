/**
 * Board zoom and density controls.
 * Each PASS line is one acceptance criterion.
 * Zoom bounds match viewScale.ts: 20% to 150% in steps of 10.
 * Lane basis: compact 148px, comfortable 232px, spacious 280px.
 */
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const eventsPath = path.join(repoRoot, "examples/events.jsonl");

const ZOOM_MIN = 20;
const ZOOM_MAX = 150;
const ZOOM_STEP = 10;

const CRITERIA = {
  zoom: "Board zoom controls change the lane scale and show the current percent",
  bounds: "Zoom stays between 20% and 150% and resets to 100%",
  keys: "Minus, equals, and zero change zoom from the keyboard unless focus is in a field",
  density: "Density controls switch compact, comfortable, and spacious",
  densityKeys: "Bracket keys move density unless focus is in a field",
  persist: "Zoom and density persist across reload, and an out-of-range stored value is clamped",
  fit: "Fit scales the lanes so they sit in the board width",
  wheel: "Ctrl-wheel zooms the board and view changes do not write an event",
  live: "The view controls show the live board and carry no upstream editor name",
};

function fail(criterion, detail) {
  console.error(`FAIL: ${criterion}`);
  console.error(detail);
  process.exitCode = 1;
  throw new Error(criterion);
}

function pass(criterion) {
  console.log(`PASS: ${criterion}`);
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

function run(command, args, options = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: repoRoot, ...options });
    let stdout = "";
    let stderr = "";
    child.stdout?.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve({ stdout, stderr });
      else reject(new Error(`${command} ${args.join(" ")} exited ${code}\n${stderr}`));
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
    if (Date.now() - started > 20_000) fail(CRITERIA.zoom, `timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

async function zoomOf(page) {
  const raw = await page.locator("[data-board]").getAttribute("data-board-zoom");
  return Number(raw);
}

async function densityOf(page) {
  return page.locator("[data-board]").getAttribute("data-board-density");
}

async function laneWidth(page) {
  return page.locator('[data-lane="needs_you"]').evaluate((el) => el.getBoundingClientRect().width);
}

async function basisOf(page, lane) {
  return page.locator(`[data-lane="${lane}"]`).evaluate((el) => getComputedStyle(el).flexBasis);
}

const events = readFileSync(eventsPath, "utf8");
await run("cargo", ["build", "-p", "jarvisd"]);
const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-board-zoom-"));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  {
    cwd: repoRoot,
    env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
    stdio: "ignore",
  },
);
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
    stdio: ["ignore", "pipe", "pipe"],
  },
);
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: events,
  });
  if (!imported.ok) fail(CRITERIA.zoom, `import failed: ${imported.status} ${await imported.text()}`);
  await waitForOk(`http://127.0.0.1:${webPort}/board`);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const posts = [];
  page.on("request", (request) => {
    if (request.method() === "POST") posts.push(new URL(request.url()).pathname);
  });
  await page.goto(`http://127.0.0.1:${webPort}/board?project=jarvis`);
  try {
    await page.waitForSelector("[data-board-lanes]", { timeout: 15000 });
    await page.waitForSelector('[data-card-id="pty-pool"]', { timeout: 15000 });
  } catch (error) {
    const info = await page.evaluate(() => {
      return ["[data-board]", "[data-board-view]", ".workspace-body", "[data-board-canvas]", "[data-board-lanes]", "[data-board-scale]"].map(
        (sel) => {
          const el = document.querySelector(sel);
          if (!el) return { sel, missing: true };
          const rect = el.getBoundingClientRect();
          const style = getComputedStyle(el);
          return {
            sel,
            w: rect.width,
            h: rect.height,
            display: style.display,
            zoom: style.zoom,
            height: style.height,
            flex: style.flex,
          };
        },
      );
    });
    fail(CRITERIA.zoom, `${error instanceof Error ? error.message : error}\n${JSON.stringify(info, null, 2)}\n${webLog.slice(-1500)}`);
  }
  const projection = await page.locator("[data-board-lines]").innerText();
  posts.length = 0;

  if ((await zoomOf(page)) !== 100 || (await densityOf(page)) !== "comfortable") {
    fail(CRITERIA.zoom, `default zoom ${await zoomOf(page)} density ${await densityOf(page)}`);
  }
  const widthAt100 = await laneWidth(page);
  await page.locator("[data-zoom-in]").click();
  if ((await zoomOf(page)) !== 100 + ZOOM_STEP) {
    fail(CRITERIA.zoom, `zoom in landed on ${await zoomOf(page)}`);
  }
  const readout = (await page.locator("[data-zoom-reset]").innerText()).trim();
  if (readout !== `${100 + ZOOM_STEP}%`) fail(CRITERIA.zoom, `readout ${readout}`);
  const inlineZoom = await page.locator("[data-board-scale]").evaluate((el) => el.style.zoom);
  const widthAt110 = await laneWidth(page);
  const ratio = widthAt100 > 0 ? widthAt110 / widthAt100 : 0;
  if (Number.parseFloat(inlineZoom) !== (100 + ZOOM_STEP) / 100 || ratio < 1.05 || ratio > 1.2) {
    fail(CRITERIA.zoom, `lane scale inline ${inlineZoom} ratio ${ratio} widths ${widthAt100} -> ${widthAt110}`);
  }
  await page.locator("[data-zoom-out]").click();
  await page.locator("[data-zoom-out]").click();
  if ((await zoomOf(page)) !== 100 - ZOOM_STEP) {
    fail(CRITERIA.zoom, `zoom out landed on ${await zoomOf(page)}`);
  }
  pass(CRITERIA.zoom);

  for (let i = 0; i < 30 && !(await page.locator("[data-zoom-in]").isDisabled()); i += 1) {
    await page.locator("[data-zoom-in]").click();
  }
  if ((await zoomOf(page)) !== ZOOM_MAX || !(await page.locator("[data-zoom-in]").isDisabled())) {
    fail(CRITERIA.bounds, `max zoom ${await zoomOf(page)}`);
  }
  await page.locator("[data-zoom-in]").click({ force: true });
  if ((await zoomOf(page)) !== ZOOM_MAX) fail(CRITERIA.bounds, `zoom moved past max to ${await zoomOf(page)}`);
  for (let i = 0; i < 30 && !(await page.locator("[data-zoom-out]").isDisabled()); i += 1) {
    await page.locator("[data-zoom-out]").click();
  }
  if ((await zoomOf(page)) !== ZOOM_MIN || !(await page.locator("[data-zoom-out]").isDisabled())) {
    fail(CRITERIA.bounds, `min zoom ${await zoomOf(page)}`);
  }
  await page.locator("[data-zoom-reset]").click();
  if ((await zoomOf(page)) !== 100) fail(CRITERIA.bounds, `reset zoom ${await zoomOf(page)}`);
  if (await page.locator("[data-zoom-in]").isDisabled()) fail(CRITERIA.bounds, "zoom in stayed disabled at 100%");
  if (await page.locator("[data-zoom-out]").isDisabled()) fail(CRITERIA.bounds, "zoom out stayed disabled at 100%");
  pass(CRITERIA.bounds);

  await page.locator("h1").click();
  await page.keyboard.press("-");
  await page.keyboard.press("-");
  if ((await zoomOf(page)) !== 80) fail(CRITERIA.keys, `minus zoom ${await zoomOf(page)}`);
  await page.keyboard.press("=");
  if ((await zoomOf(page)) !== 90) fail(CRITERIA.keys, `equals zoom ${await zoomOf(page)}`);
  await page.keyboard.press("0");
  if ((await zoomOf(page)) !== 100) fail(CRITERIA.keys, `zero zoom ${await zoomOf(page)}`);
  await page.getByRole("button", { name: "New idea" }).click();
  await page.locator("[data-idea-title]").click();
  await page.keyboard.press("-");
  if ((await zoomOf(page)) !== 100) fail(CRITERIA.keys, `field zoom ${await zoomOf(page)}`);
  await page.locator(".board-view-label").first().click();
  pass(CRITERIA.keys);

  const openBasis = await basisOf(page, "needs_you");
  const collapsed = await basisOf(page, "dropped");
  if (openBasis !== "232px") fail(CRITERIA.density, `comfortable basis ${openBasis}`);
  if (collapsed !== "36px") fail(CRITERIA.density, `collapsed basis ${collapsed}`);
  await page.locator('[data-density="compact"]').click();
  if ((await densityOf(page)) !== "compact") fail(CRITERIA.density, `density ${await densityOf(page)}`);
  if ((await page.locator('[data-density="compact"]').getAttribute("aria-pressed")) !== "true") {
    fail(CRITERIA.density, "compact is not pressed");
  }
  if ((await basisOf(page, "needs_you")) !== "148px") {
    fail(CRITERIA.density, `compact basis ${await basisOf(page, "needs_you")}`);
  }
  if ((await basisOf(page, "dropped")) !== "36px") fail(CRITERIA.density, "compact widened an empty lane");
  const compactPad = await page
    .locator('[data-card-id="pty-pool"]')
    .evaluate((el) => getComputedStyle(el).paddingTop);
  if (compactPad !== "3px") fail(CRITERIA.density, `compact padding ${compactPad}`);
  if (!(await page.locator('[data-lane="needs_you"] .ask').first().isVisible())) {
    fail(CRITERIA.density, "compact hid the Needs you ask");
  }
  const title = await page.locator('[data-card-id="pty-pool"] [data-title]').getAttribute("data-title");
  if (title !== "PTY pool") fail(CRITERIA.density, `compact dropped the title ${title}`);
  await page.locator('[data-density="spacious"]').click();
  if ((await basisOf(page, "needs_you")) !== "280px") {
    fail(CRITERIA.density, `spacious basis ${await basisOf(page, "needs_you")}`);
  }
  const spaciousPad = await page
    .locator('[data-card-id="pty-pool"]')
    .evaluate((el) => getComputedStyle(el).paddingTop);
  if (spaciousPad !== "12px") fail(CRITERIA.density, `spacious padding ${spaciousPad}`);
  await page.locator('[data-density="comfortable"]').click();
  if ((await basisOf(page, "needs_you")) !== "232px") {
    fail(CRITERIA.density, `restored basis ${await basisOf(page, "needs_you")}`);
  }
  pass(CRITERIA.density);

  await page.locator("h1").click();
  await page.keyboard.press("]");
  if ((await densityOf(page)) !== "spacious") fail(CRITERIA.densityKeys, `] density ${await densityOf(page)}`);
  await page.keyboard.press("]");
  if ((await densityOf(page)) !== "spacious") fail(CRITERIA.densityKeys, `] wrapped to ${await densityOf(page)}`);
  await page.keyboard.press("[");
  await page.keyboard.press("[");
  if ((await densityOf(page)) !== "compact") fail(CRITERIA.densityKeys, `[ density ${await densityOf(page)}`);
  await page.keyboard.press("[");
  if ((await densityOf(page)) !== "compact") fail(CRITERIA.densityKeys, `[ wrapped to ${await densityOf(page)}`);
  await page.locator("[data-idea-title]").click();
  await page.keyboard.press("]");
  if ((await densityOf(page)) !== "compact") {
    fail(CRITERIA.densityKeys, `field density ${await densityOf(page)}`);
  }
  await page.locator(".board-view-label").first().click();
  await page.keyboard.press("]");
  if ((await densityOf(page)) !== "comfortable") {
    fail(CRITERIA.densityKeys, `restored density ${await densityOf(page)}`);
  }
  pass(CRITERIA.densityKeys);

  await page.locator("[data-zoom-out]").click();
  await page.locator("[data-zoom-out]").click();
  await page.locator('[data-density="compact"]').click();
  await page.waitForFunction(
    () => localStorage.getItem("jarvis.board.view") === '{"zoom":80,"density":"compact"}',
  );
  await page.reload();
  await page.waitForSelector("[data-board-lanes]");
  if ((await zoomOf(page)) !== 80 || (await densityOf(page)) !== "compact") {
    fail(CRITERIA.persist, `reloaded zoom ${await zoomOf(page)} density ${await densityOf(page)}`);
  }
  await page.evaluate(() => {
    localStorage.setItem("jarvis.board.view", JSON.stringify({ zoom: 9999, density: "huge" }));
  });
  await page.reload();
  await page.waitForSelector("[data-board-lanes]");
  if ((await zoomOf(page)) !== ZOOM_MAX || (await densityOf(page)) !== "comfortable") {
    fail(CRITERIA.persist, `clamped zoom ${await zoomOf(page)} density ${await densityOf(page)}`);
  }
  pass(CRITERIA.persist);

  await page.locator("[data-zoom-reset]").click();
  await page.locator('[data-density="comfortable"]').click();
  const beforeFit = await zoomOf(page);
  await page.locator("[data-zoom-fit]").click();
  const fitted = await zoomOf(page);
  const fitBox = await page.locator("[data-board-lanes]").evaluate((el) => ({
    scroll: el.scrollWidth,
    client: el.clientWidth,
  }));
  if (!(fitted < beforeFit)) {
    fail(CRITERIA.fit, `fit zoom ${fitted} from ${beforeFit} box ${JSON.stringify(fitBox)}`);
  }
  if (fitted % ZOOM_STEP !== 0 || fitted < ZOOM_MIN || fitted > 100) {
    fail(CRITERIA.fit, `fit zoom out of range ${fitted}`);
  }
  if (fitBox.scroll > fitBox.client + 2 && fitted !== ZOOM_MIN) {
    fail(CRITERIA.fit, `lanes still overflow ${JSON.stringify(fitBox)} at ${fitted}%`);
  }
  pass(CRITERIA.fit);

  await page.locator("[data-zoom-reset]").click();
  const wheeled = await page.locator("[data-board-canvas]").evaluate((node) => {
    const plain = new WheelEvent("wheel", { deltaY: 120, bubbles: true, cancelable: true });
    node.dispatchEvent(plain);
    const event = new WheelEvent("wheel", {
      deltaY: 120,
      ctrlKey: true,
      bubbles: true,
      cancelable: true,
    });
    node.dispatchEvent(event);
    return event.defaultPrevented;
  });
  if (!wheeled) fail(CRITERIA.wheel, "ctrl-wheel was not cancelled");
  if ((await zoomOf(page)) !== 90) fail(CRITERIA.wheel, `ctrl-wheel zoom ${await zoomOf(page)}`);
  const after = await page.locator("[data-board-lines]").innerText();
  if (after !== projection) fail(CRITERIA.wheel, "zoom changed the event projection");
  const writes = posts.filter(
    (pathname) =>
      pathname.includes("/events") ||
      pathname.includes("/commands") ||
      pathname.includes("/cards") ||
      pathname.includes("/import"),
  );
  if (writes.length > 0) fail(CRITERIA.wheel, `view controls wrote ${writes.join(", ")}`);
  pass(CRITERIA.wheel);

  const toolbar = await page.locator("[data-board-view]").innerText();
  if (toolbar.includes("MOCK")) fail(CRITERIA.live, "view controls are labeled MOCK");
  const branded = await page.locator("body").innerText();
  const upstreamName = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];
  if (upstreamName.some((name) => branded.includes(name))) {
    fail(CRITERIA.live, "upstream editor branding on the board");
  }
  if ((await page.locator('[data-card-id="pty-pool"] [data-title]').getAttribute("data-title")) !== "PTY pool") {
    fail(CRITERIA.live, "live card title missing");
  }
  pass(CRITERIA.live);

  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
