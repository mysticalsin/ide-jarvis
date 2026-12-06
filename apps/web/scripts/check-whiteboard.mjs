import { spawn } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function fail(message) {
  throw new Error(message);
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

async function drag(page, box, x1, y1, x2, y2) {
  await page.mouse.move(box.x + x1, box.y + y1);
  await page.mouse.down();
  await page.mouse.move(box.x + x2, box.y + y2, { steps: 16 });
  await page.mouse.up();
}

const port = await freePort();
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
  { cwd: webRoot, stdio: ["ignore", "pipe", "pipe"] },
);
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

try {
  await waitForOk(`http://127.0.0.1:${port}/whiteboard`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const apiCalls = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname.startsWith("/v1/")) apiCalls.push(request.url());
  });
  await page.goto(`http://127.0.0.1:${port}/whiteboard`);
  await page.waitForSelector("[data-whiteboard][data-stub='MOCK']");

  const banner = await page.locator("[data-banner='stub']").innerText();
  if (!banner.includes("MOCK")) fail(`whiteboard stub shows MOCK (banner: ${banner})`);
  if (!banner.toLowerCase().includes("not an event-log projection")) {
    fail(`whiteboard stub is labeled as local (banner: ${banner})`);
  }
  pass("whiteboard stub shows MOCK and is not an event-log projection");

  const surface = page.locator("[data-whiteboard-surface]");
  const box = await surface.boundingBox();
  if (!box || box.width < 200 || box.height < 200) {
    fail(`whiteboard surface is large enough to draw (got ${JSON.stringify(box)})`);
  }

  await page.locator("[data-tool='rect']").click();
  await drag(page, box, 40, 40, 180, 140);
  const rect = page.locator("[data-shape='rect']:not([data-draft])");
  await rect.waitFor();
  if ((await rect.count()) !== 1) fail("rectangle tool places a shape");
  const rectBox = await rect.evaluate((node) => ({
    w: Number(node.getAttribute("width")),
    h: Number(node.getAttribute("height")),
  }));
  if (rectBox.w < 100 || rectBox.h < 70) fail(`rectangle tool places a shape (size ${rectBox.w}x${rectBox.h})`);
  pass("rectangle tool places a shape");

  await page.locator("[data-tool='ellipse']").click();
  await drag(page, box, 220, 40, 360, 150);
  const ellipse = page.locator("[data-shape='ellipse']:not([data-draft])");
  await ellipse.waitFor();
  if ((await ellipse.count()) !== 1) fail("ellipse tool places a shape");
  const radii = await ellipse.evaluate((node) => ({
    rx: Number(node.getAttribute("rx")),
    ry: Number(node.getAttribute("ry")),
  }));
  if (radii.rx < 50 || radii.ry < 40) fail(`ellipse tool places a shape (radii ${radii.rx}x${radii.ry})`);
  pass("ellipse tool places a shape");

  await page.locator("[data-tool='arrow']").click();
  await drag(page, box, 40, 200, 240, 260);
  const arrow = page.locator("[data-mark-kind='arrow']:not([data-draft])");
  await arrow.waitFor();
  if ((await arrow.count()) !== 1) fail("arrow tool places an arrow");
  const head = await arrow.locator("[data-arrow-head]").count();
  const line = await arrow.locator("line").count();
  if (head !== 1 || line !== 1) fail(`arrow tool places an arrow with a head (line ${line}, head ${head})`);
  pass("arrow tool places an arrow with a head");

  await page.locator("[data-tool='freehand']").click();
  await page.mouse.move(box.x + 280, box.y + 200);
  await page.mouse.down();
  await page.mouse.move(box.x + 320, box.y + 230, { steps: 4 });
  await page.mouse.move(box.x + 300, box.y + 280, { steps: 4 });
  await page.mouse.move(box.x + 360, box.y + 300, { steps: 4 });
  await page.mouse.up();
  const stroke = page.locator("[data-mark-kind='stroke']:not([data-draft])");
  await stroke.waitFor();
  if ((await stroke.count()) !== 1) fail("freehand tool places a stroke");
  const points = await stroke.getAttribute("data-point-count");
  if (Number(points) < 3) fail(`freehand tool places a stroke (points ${points})`);
  pass("freehand tool places a stroke");

  await page.locator("[data-tool='sticky']").click();
  await page.mouse.click(box.x + 420, box.y + 48);
  const sticky = page.locator("[data-mark-kind='sticky']");
  await sticky.waitFor();
  if ((await sticky.count()) !== 1) fail("sticky tool places a note");
  const field = sticky.locator("[data-sticky-text]");
  await field.fill("Ship the gate");
  if ((await field.inputValue()) !== "Ship the gate") fail("sticky tool keeps typed text");
  pass("sticky tool places a note and keeps typed text");

  const before = await page.locator("[data-whiteboard]").getAttribute("data-mark-count");
  await page.locator("[data-tool='select']").click();
  await rect.click();
  await page.waitForSelector("[data-shape='rect'][data-selected='true']");
  await surface.focus();
  await page.keyboard.press("Delete");
  await page.waitForFunction(() => document.querySelector("[data-shape='rect']") === null);
  if ((await rect.count()) !== 0) fail("select and delete removes a mark");
  const after = await page.locator("[data-whiteboard]").getAttribute("data-mark-count");
  if (Number(after) !== Number(before) - 1) {
    fail(`select and delete removes a mark (count ${before} -> ${after})`);
  }
  pass("select and delete removes a mark");

  if (apiCalls.length !== 0) {
    fail(`whiteboard stub does not call the event API (${apiCalls.join(", ")})`);
  }
  pass("whiteboard stub does not call the event API");

  await page.setViewportSize({ width: 390, height: 844 });
  await page.waitForSelector("[data-banner='stub']");
  const narrowBanner = await page.locator("[data-banner='stub']").innerText();
  const toolCount = await page.locator(".whiteboard-tools button").count();
  if (!narrowBanner.includes("MOCK") || toolCount !== 6) {
    fail(`narrow viewport still shows the MOCK banner and tools (tools ${toolCount})`);
  }
  pass("narrow viewport still shows the MOCK banner and tools");

  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
