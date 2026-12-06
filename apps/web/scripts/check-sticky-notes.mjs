/**
 * Browser acceptance for the board sticky-notes overlay.
 * Each PASS line is one criterion. This script does not record a story pass.
 *
 * - Board shows a sticky-notes control marked MOCK
 * - Opening the overlay shows the MOCK sticky-log banner
 * - Adding a note shows its text on the board overlay
 * - Editing a note keeps the new text
 * - Reloading the board keeps the note from the sticky log
 * - Dragging a note stores the new position
 * - Deleting a note removes it from the overlay
 * - Notes stay on the project they were written for
 * - Sticky notes post to the sticky log and do not post board commands
 * - A sticky note does not create a card
 * - The sticky-notes surface has no upstream editor branding
 */
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import { spawn, spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const BRAND_NEEDLES = [
  ["T", "3", " Code"].join(""),
  ["T", "3", "'s"].join(""),
  ["t", "3", "code"].join(""),
  ["T", "3", " logo"].join(""),
  ["T", "3", " name"].join(""),
  ["pingdotgg/", "t", "3", "code"].join(""),
];

function fail(criterion, detail) {
  console.error(`FAIL: ${criterion}`);
  if (detail) console.error(detail);
  process.exit(1);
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
      // The dev server is still starting.
    }
    if (Date.now() - started > 20_000) fail("dev server started", `timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/board/sticky-notes.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail("sticky-note model acceptance checks", `exited ${unit.status}`);

const surfaces = [
  "src/board/sticky-notes.ts",
  "src/board/StickyNotes.tsx",
  "src/board/sticky-notes.test.ts",
  "src/board/BoardPage.tsx",
  "src/styles.css",
].map((relative) => readFileSync(path.join(webRoot, relative), "utf8"));
const branded = surfaces.find((source) => BRAND_NEEDLES.some((needle) => source.includes(needle)));
if (branded) fail("The sticky-notes surface has no upstream editor branding", "needle found in source");

const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-stickies-"));
const built = spawnSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
if (built.status !== 0) fail("jarvisd built", `cargo exited ${built.status}`);
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  stdio: "ignore",
});

const port = await freePort();
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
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
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${apiPort}/v1/health`), viteDied]);
  await Promise.race([waitForOk(`http://127.0.0.1:${port}/board?project=alpha`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const posts = [];
  page.on("request", (request) => {
    if (request.method() === "POST") posts.push(request.url());
  });

  await page.goto(`http://127.0.0.1:${port}/board?project=alpha`);
  const toggle = page.locator("[data-sticky-toggle]");
  await toggle.waitFor();
  const mock = await toggle.getAttribute("data-sticky-mock");
  const toggleText = await toggle.innerText();
  if (mock !== "MOCK" || !toggleText.includes("MOCK")) {
    fail("Board shows a sticky-notes control marked MOCK", toggleText);
  }
  pass("Board shows a sticky-notes control marked MOCK");

  await toggle.click();
  const banner = await page.locator("[data-sticky-banner]").innerText();
  if (!banner.includes("MOCK") || !banner.includes("sticky log") || !banner.includes("does not move a lane")) {
    fail("Opening the overlay shows the MOCK sticky-log banner", banner);
  }
  if ((await page.locator("[data-sticky-overlay]").getAttribute("data-sticky-project")) !== "alpha") {
    fail("Opening the overlay shows the MOCK sticky-log banner", "project attribute");
  }
  pass("Opening the overlay shows the MOCK sticky-log banner");

  await page.locator("[data-sticky-draft]").fill("hold the merge");
  await page.locator("[data-sticky-form] button[type='submit']").click();
  await page.locator("[data-sticky-text]").waitFor();
  const noteText = await page.locator("[data-sticky-text]").innerText();
  if (noteText !== "hold the merge") fail("Adding a note shows its text on the board overlay", noteText);
  const storageKey = await page.locator("[data-sticky-overlay]").getAttribute("data-sticky-storage-key");
  if (storageKey !== "jarvis.sticky-notes.v1:alpha") {
    fail("Adding a note shows its text on the board overlay", storageKey ?? "");
  }
  pass("Adding a note shows its text on the board overlay");

  if ((await page.locator("[data-card-id]").count()) !== 0) {
    fail("A sticky note does not create a card", "a card appeared");
  }
  pass("A sticky note does not create a card");

  await page.locator("[data-sticky-text]").click();
  await page.locator("[data-sticky-draft]").fill("hold the merge today");
  await page.locator("[data-sticky-form] button[type='submit']").click();
  await page.waitForFunction(
    () => document.querySelector("[data-sticky-text]")?.textContent === "hold the merge today",
  );
  pass("Editing a note keeps the new text");

  const beforeX = Number(await page.locator("[data-sticky-id]").getAttribute("data-sticky-x"));
  const handle = page.locator("[data-sticky-handle]");
  const box = await handle.boundingBox();
  if (!box) fail("Dragging a note stores the new position", "handle has no box");
  await page.mouse.move(box.x + 12, box.y + 8);
  await page.mouse.down();
  await page.mouse.move(box.x + 160, box.y + 70, { steps: 8 });
  const moveSaved = page.waitForResponse(
    (response) => response.url().includes("/stickies") && response.request().method() === "POST" && response.ok(),
  );
  await page.mouse.up();
  await moveSaved;
  const afterX = Number(await page.locator("[data-sticky-id]").getAttribute("data-sticky-x"));
  const afterY = Number(await page.locator("[data-sticky-id]").getAttribute("data-sticky-y"));
  if (!(afterX > beforeX) || !(afterY > 0)) {
    fail("Dragging a note stores the new position", `before ${beforeX} after ${afterX},${afterY}`);
  }
  pass("Dragging a note stores the new position");

  await page.evaluate(() => window.localStorage.clear());
  await page.reload();
  await page.locator("[data-sticky-toggle]").click();
  await page.locator("[data-sticky-text]").waitFor();
  const reloaded = await page.locator("[data-sticky-text]").innerText();
  const reloadedX = Number(await page.locator("[data-sticky-id]").getAttribute("data-sticky-x"));
  if (reloaded !== "hold the merge today") {
    fail("Reloading the board keeps the note from the sticky log", reloaded);
  }
  if (!(Math.abs(reloadedX - afterX) < 0.001)) {
    fail("Reloading the board keeps the note from the sticky log", `position ${reloadedX} wanted ${afterX}`);
  }
  pass("Reloading the board keeps the note from the sticky log");

  await page.goto(`http://127.0.0.1:${port}/board?project=beta`);
  await page.locator("[data-sticky-toggle]").click();
  if ((await page.locator("[data-sticky-text]").count()) !== 0) {
    fail("Notes stay on the project they were written for", "beta showed an alpha note");
  }
  if ((await page.locator("[data-sticky-overlay]").getAttribute("data-sticky-count")) !== "0") {
    fail("Notes stay on the project they were written for", "beta count");
  }
  await page.goto(`http://127.0.0.1:${port}/board?project=alpha`);
  await page.locator("[data-sticky-toggle]").click();
  if ((await page.locator("[data-sticky-text]").innerText()) !== "hold the merge today") {
    fail("Notes stay on the project they were written for", "alpha lost the note");
  }
  pass("Notes stay on the project they were written for");

  await page.locator("[data-sticky-delete]").click();
  await page.waitForFunction(() => document.querySelectorAll("[data-sticky-text]").length === 0);
  pass("Deleting a note removes it from the overlay");

  const stickyPosts = posts.filter((url) => url.includes("/stickies"));
  const otherPosts = posts.filter((url) => !url.includes("/stickies"));
  if (stickyPosts.length === 0) {
    fail("Sticky notes post to the sticky log and do not post board commands", "no sticky post");
  }
  if (otherPosts.length !== 0) {
    fail("Sticky notes post to the sticky log and do not post board commands", otherPosts.join("\n"));
  }
  pass("Sticky notes post to the sticky log and do not post board commands");

  const body = await page.locator("body").innerText();
  if (BRAND_NEEDLES.some((needle) => body.includes(needle))) {
    fail("The sticky-notes surface has no upstream editor branding", "needle found on screen");
  }
  pass("The sticky-notes surface has no upstream editor branding");

  await browser.close();
} catch (error) {
  if (error instanceof Error && error.message.startsWith("FAIL")) throw error;
  fail("browser sticky-notes check", `${error instanceof Error ? error.stack : error}\n${webLog}`);
} finally {
  web.kill("SIGTERM");
  daemon.kill("SIGTERM");
}

const branding = spawnSync("bash", ["scripts/check-no-t3-branding.sh"], {
  cwd: repoRoot,
  stdio: "inherit",
});
if (branding.status !== 0) fail("scripts/check-no-t3-branding.sh passes", `exited ${branding.status}`);
pass("scripts/check-no-t3-branding.sh passes");
