import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

// Acceptance criteria named in the assertions below:
// - pathname /board/cards/{id} opens that card
// - hash #/board/cards/{id} opens that card
// - the project query stays on the card route
// - choosing a card writes the route without reloading the board
// - closing the card returns to /board
// - back and forward restore the card route
// - reloading the card route keeps the same card open
// - a card id that is not on the board is reported missing and is not filled in
// - a factory card links to that card's board route

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const eventsPath = path.join(repoRoot, "examples/events.jsonl");
const brandNeedles = [
  ["T", "3", " Code"].join(""),
  ["T", "3", "'s"].join(""),
  ["t", "3", "code"].join(""),
  ["T", "3", " logo"].join(""),
  ["T", "3", " name"].join(""),
  ["pingdotgg/", "t", "3", "code"].join(""),
];

function fail(message) {
  console.error(message);
  process.exit(1);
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

function run(command, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: repoRoot });
    let stderr = "";
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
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
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function assertRoute(url, pathname, project) {
  const parsed = new URL(url);
  if (parsed.pathname !== pathname) fail(`path ${parsed.pathname} wanted ${pathname}`);
  if (parsed.searchParams.get("project") !== project) fail(`project query ${parsed.search} on ${url}`);
}

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/routes.acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`route acceptance checks exited ${unit.status}`);

await run("cargo", ["build", "-q", "-p", "jarvisd"]);
const events = readFileSync(eventsPath, "utf8");
const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-deep-link-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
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
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/board`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 1100 } });
  const stream = encodeURIComponent(`ws://127.0.0.1:${apiPort}`);
  const query = `project=jarvis&stream=${stream}`;
  await page.goto(`http://127.0.0.1:${webPort}/board/cards/pty-pool?${query}`);
  await page.waitForSelector('[data-inspector="pty-pool"]');
  await page.waitForSelector('[data-card-id="pty-pool"][data-selected="yes"]');
  await page.waitForSelector('[data-stream="open"]');
  assertRoute(page.url(), "/board/cards/pty-pool", "jarvis");
  const permalink = await page.locator("[data-card-permalink]").getAttribute("href");
  if (!permalink?.startsWith("/board/cards/pty-pool?")) fail(`permalink ${permalink}`);
  if (!permalink.includes("project=jarvis")) fail(`permalink dropped the project query: ${permalink}`);
  const tabs = await page.locator('[data-inspector="pty-pool"] [data-tab]').count();
  if (tabs !== 3) fail(`open card should show the inspector tabs, saw ${tabs}`);
  console.log("pathname /board/cards/{id} opens that card");

  const navigations = await page.evaluate(() => performance.getEntriesByType("navigation").length);
  const nextId = "auth-fix";
  const routeHref = await page.locator(`[data-card-id="${nextId}"] [data-card-route]`).getAttribute("href");
  if (!routeHref?.startsWith(`/board/cards/${nextId}?`)) fail(`card route href ${routeHref}`);
  if (!routeHref.includes("project=jarvis")) fail(`card route dropped the project query: ${routeHref}`);
  await page.locator(`[data-card-id="${nextId}"]`).evaluate((node) => {
    const lanes = node.closest(".lanes");
    const lane = node.closest("[data-lane]");
    if (lanes && lane) lanes.scrollLeft = Math.max(0, lane.offsetLeft - 8);
    node.scrollIntoView({ block: "center", inline: "nearest" });
  });
  await page.locator(`[data-card-id="${nextId}"]`).click();
  await page.waitForSelector(`[data-inspector="${nextId}"]`);
  await page.waitForSelector(`[data-card-id="${nextId}"][data-selected="yes"]`);
  assertRoute(page.url(), `/board/cards/${nextId}`, "jarvis");
  const navigationsAfter = await page.evaluate(() => performance.getEntriesByType("navigation").length);
  if (navigationsAfter !== navigations) fail("choosing a card reloaded the board");
  if ((await page.locator("[data-board-lines]").count()) !== 1) fail("board projection left the page");
  console.log("choosing a card writes the route without reloading the board");

  await page.reload();
  await page.waitForSelector(`[data-inspector="${nextId}"]`);
  await page.waitForSelector(`[data-card-id="${nextId}"][data-selected="yes"]`);
  assertRoute(page.url(), `/board/cards/${nextId}`, "jarvis");
  console.log("reloading the card route keeps the same card open");

  await page.locator('[data-panel="inspector"] button', { hasText: "Close" }).click();
  await page.waitForFunction(() => location.pathname === "/board");
  if ((await page.locator("[data-inspector]").count()) !== 0) fail("close left the inspector open");
  assertRoute(page.url(), "/board", "jarvis");
  console.log("closing the card returns to /board");

  await page.goBack();
  await page.waitForSelector(`[data-inspector="${nextId}"]`);
  assertRoute(page.url(), `/board/cards/${nextId}`, "jarvis");
  await page.goBack();
  await page.waitForSelector('[data-inspector="pty-pool"]');
  assertRoute(page.url(), "/board/cards/pty-pool", "jarvis");
  await page.goForward();
  await page.waitForSelector(`[data-inspector="${nextId}"]`);
  assertRoute(page.url(), `/board/cards/${nextId}`, "jarvis");
  console.log("back and forward restore the card route");

  await page.goto(`http://127.0.0.1:${webPort}/board/cards/missing-card-id?${query}`);
  await page.waitForSelector('[data-card-missing="yes"]');
  const missing = (await page.locator("[data-card-missing-reason]").innerText()).trim();
  if (missing !== "This card is not on the board.") fail(`missing copy ${missing}`);
  if ((await page.locator('[data-card-missing="yes"] [data-tab]').count()) !== 0) {
    fail("a missing card rendered inspector tabs");
  }
  if ((await page.locator('[data-card-id="missing-card-id"]').count()) !== 0) {
    fail("a missing card was inserted into a lane");
  }
  if ((await page.locator('[data-card-id="pty-pool"]').count()) !== 1) fail("the board lost a real card");
  const missingText = await page.locator('[data-card-missing="yes"]').innerText();
  if (missingText.includes("MOCK")) fail("the missing card is labeled as mock data");
  console.log("a card id that is not on the board is reported missing and is not filled in");

  await page.goto(`http://127.0.0.1:${webPort}/?${query}#/board/cards/pty-pool`);
  await page.waitForSelector('[data-inspector="pty-pool"]');
  await page.waitForSelector('[data-card-id="pty-pool"][data-selected="yes"]');
  const hashUrl = new URL(page.url());
  if (hashUrl.hash !== "#/board/cards/pty-pool") fail(`hash ${hashUrl.hash}`);
  if (hashUrl.searchParams.get("project") !== "jarvis") fail(`hash route dropped the project query: ${hashUrl.search}`);
  console.log("hash #/board/cards/{id} opens that card");

  await page.goto(`http://127.0.0.1:${webPort}/factory?${query}`);
  await page.waitForSelector('[data-stage="needs_you"]');
  await page.locator('[data-stage="needs_you"]').click();
  const factoryLink = page.locator('[data-inspector-card="pty-pool"] [data-card-route="pty-pool"]');
  const factoryHref = await factoryLink.getAttribute("href");
  if (!factoryHref?.startsWith("/board/cards/pty-pool?")) fail(`factory card href ${factoryHref}`);
  if (!factoryHref.includes("project=jarvis")) fail(`factory card href dropped the project: ${factoryHref}`);
  await factoryLink.click();
  await page.waitForSelector('[data-inspector="pty-pool"]');
  assertRoute(page.url(), "/board/cards/pty-pool", "jarvis");
  console.log("a factory card links to that card's board route");

  const visible = await page.locator("body").innerText();
  if (brandNeedles.some((needle) => visible.includes(needle))) fail("upstream editor branding on the card route");
  console.log("the project query stays on the card route");

  await browser.close();
  console.log("deep-link routes to cards finished");
} finally {
  daemon.kill();
  web.kill();
}
