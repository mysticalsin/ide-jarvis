/**
 * Keyboard shortcut map and help overlay.
 * Each PASS line is an acceptance criterion.
 */
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const eventsPath = path.join(repoRoot, "examples/events.jsonl");

function fail(message) {
  console.error(`FAIL: ${message}`);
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
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const branding = path.join(repoRoot, "scripts/check-no-t3-branding.sh");
execFileSync("bash", [branding], { stdio: "inherit" });
pass("distributed surfaces pass the branding grep");

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/chrome/shortcuts.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`shortcut map unit checks exited ${unit.status}`);

const listed = spawnSync(
  process.execPath,
  [
    "--experimental-strip-types",
    "--input-type=module",
    "-e",
    `import { SHORTCUTS } from "./src/chrome/shortcuts.ts";
process.stdout.write(JSON.stringify(SHORTCUTS.map((item) => item.id)));`,
  ],
  { cwd: webRoot, encoding: "utf8" },
);
if (listed.status !== 0) fail(listed.stderr || "could not read the shortcut map");
const shortcutIds = JSON.parse(listed.stdout);

const events = readFileSync(eventsPath, "utf8");
await run("cargo", ["build", "-p", "jarvisd"]);
const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-shortcuts-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});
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

const upstreamName = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];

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
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${webPort}/board?project=jarvis`);
  await page.waitForSelector('[data-card-id="pty-pool"]');
  await page.locator("h1").click();

  await page.keyboard.press("Shift+/");
  await page.waitForSelector("[data-shortcut-help='board']");
  const overlayIds = await page.locator("[data-shortcut-id]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-shortcut-id")),
  );
  if (JSON.stringify(overlayIds) !== JSON.stringify(shortcutIds)) {
    fail(`help overlay ids ${JSON.stringify(overlayIds)} vs map ${JSON.stringify(shortcutIds)}`);
  }
  const boardCurrent = await page
    .locator("[data-shortcut-group='board']")
    .getAttribute("data-shortcut-current");
  if (boardCurrent !== "yes") fail(`board group should be the current surface (${boardCurrent})`);
  const title = await page.locator("#shortcut-help-title").innerText();
  if (title !== "Keyboard shortcuts") fail(`overlay title ${title}`);
  pass("? opens the help overlay on the board and lists the shortcut map");

  await page.keyboard.press("n");
  if ((await page.locator("[data-new-idea]").count()) !== 0) {
    fail("n while the help overlay is open created an idea");
  }
  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-shortcut-help]", { state: "detached" });
  pass("Escape closes the help overlay and n does not capture an idea while it is open");

  const ids = await page.locator("[data-card-id]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-card-id")),
  );
  if (ids.length < 2) fail(`board has ${ids.length} cards`);
  const cursorIs = async (id) => {
    await page.waitForFunction(
      (expected) => document.querySelector("[data-cursor='yes']")?.getAttribute("data-card-id") === expected,
      id,
    );
    return page.locator("[data-cursor='yes']").getAttribute("data-card-id");
  };
  await page.keyboard.press("j");
  const first = await cursorIs(ids[0]);
  await page.keyboard.press("j");
  const second = await cursorIs(ids[1]);
  await page.keyboard.press("k");
  const back = await cursorIs(ids[0]);
  if (first !== ids[0] || second !== ids[1] || back !== ids[0]) {
    fail(`j/k cursor first=${first} second=${second} back=${back} ids=${JSON.stringify(ids)}`);
  }
  if ((await page.locator("[data-inspector]:not([data-inspector='closed'])").count()) !== 0) {
    fail("j opened the inspector; Enter opens the card");
  }
  pass("j and k move the board cursor across real cards");

  const laneOf = await page.locator("[data-cursor='yes']").evaluate((node) => node.closest("[data-lane]")?.getAttribute("data-lane"));
  const lanes = await page.locator("[data-lane]").evaluateAll((nodes) =>
    nodes.map((node) => ({
      lane: node.getAttribute("data-lane"),
      cards: [...node.querySelectorAll("[data-card-id]")].map((card) => card.getAttribute("data-card-id")),
    })),
  );
  const occupied = lanes.filter((lane) => lane.cards.length > 0);
  const laneIndex = occupied.findIndex((lane) => lane.lane === laneOf);
  const neighbour = occupied[laneIndex + 1];
  if (!neighbour) fail(`no next lane from ${laneOf}`);
  await page.keyboard.press("l");
  const landed = await cursorIs(neighbour.cards[0]);
  const landedLane = await page.locator("[data-focus-lane]").getAttribute("data-focus-lane");
  if (landed !== neighbour.cards[0] || landedLane !== neighbour.lane) {
    fail(`l landed on ${landed} in ${landedLane}, expected ${neighbour.cards[0]} in ${neighbour.lane}`);
  }
  pass("l moves to the first card of the next lane");

  const needsFirst = await page.locator("[data-lane='needs_you'] [data-card-id]").first().getAttribute("data-card-id");
  if (!needsFirst) fail("Needs you has no card in the imported log");
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  if ((await page.locator("[data-new-idea]").count()) !== 0) fail("g n opened the idea form");
  const needsCursor = await cursorIs(needsFirst);
  const focusLane = await page.locator("[data-focus-lane]").getAttribute("data-focus-lane");
  if (needsCursor !== needsFirst || focusLane !== "needs_you") {
    fail(`g n cursor=${needsCursor} lane=${focusLane} expected ${needsFirst}`);
  }
  pass("g n selects the first Needs you card on the live board");

  await page.keyboard.press("Enter");
  await page.waitForSelector(`[data-inspector="${needsFirst}"]`);
  pass("Enter opens the card the cursor is on");

  await page.locator("h1").click();
  await page.keyboard.press("Escape");
  await page.waitForSelector(`[data-inspector="${needsFirst}"]`, { state: "detached" });
  await page.keyboard.press("n");
  await page.waitForSelector("[data-new-idea]");
  await page.locator("[data-idea-title]").fill("shortcut check");
  await page.keyboard.press("j");
  await page.waitForTimeout(100);
  const duringType = await page.locator("[data-cursor='yes']").getAttribute("data-card-id");
  if (duringType !== needsFirst) fail(`j while typing moved the cursor to ${duringType}`);
  if ((await page.locator("[data-new-idea]").count()) !== 1) fail("the idea form closed while typing");
  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-new-idea]", { state: "detached" });
  pass("j does not navigate while the idea title field is focused");

  await page.locator("h1").click();

  await page.keyboard.press("Control+4");
  try {
    await page.waitForURL(/\/control/, { timeout: 2_000 });
  } catch {
    fail(`Cmd/Ctrl+4 did not open the Control Room (url ${page.url()})`);
  }
  if (!page.url().includes("project=jarvis")) fail(`control room dropped the project (${page.url()})`);
  pass("Cmd/Ctrl+4 opens the Control Room from the board");

  if (!page.url().includes("/control-room")) fail(`control room url ${page.url()}`);
  await page.waitForSelector("[data-terminal-list='connected']");
  const listed = await page.locator("[data-terminal-count]").getAttribute("data-terminal-count");
  if (listed !== "0") fail(`daemon terminal count ${listed}`);
  if ((await page.locator("[data-tile]").count()) !== 0) fail("control room invented a terminal");
  await page.keyboard.press("j");
  if ((await page.locator("[data-cursor='yes']").count()) !== 0) fail("j invented a terminal cursor");
  const wall = (await page.locator("[data-terminal-wall]").innerText()).trim();
  if (wall !== "no terminals") fail(`terminal wall ${wall}`);
  const body = await page.locator("body").innerText();
  if (upstreamName.some((name) => body.includes(name))) {
    fail("control room shows upstream editor branding");
  }
  pass("the live control room lists the daemon terminal wall and does not invent terminals");

  await page.keyboard.press("Shift+/");
  await page.waitForSelector("[data-shortcut-help='control-room']");
  const controlIdsOnPage = await page.locator("[data-shortcut-id]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-shortcut-id")),
  );
  const controlCurrent = await page
    .locator("[data-shortcut-group='control-room']")
    .getAttribute("data-shortcut-current");
  if (JSON.stringify(controlIdsOnPage) !== JSON.stringify(shortcutIds) || controlCurrent !== "yes") {
    fail(`control room overlay ids=${JSON.stringify(controlIdsOnPage)} current=${controlCurrent}`);
  }
  pass("? on the control room lists the same shortcut map with Control Room current");

  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+2");
  try {
    await page.waitForURL(/\/board/, { timeout: 2_000 });
  } catch {
    fail(`Cmd/Ctrl+2 did not return to the board (url ${page.url()})`);
  }
  await page.waitForSelector("[data-board]");
  pass("Cmd/Ctrl+2 returns to the board from the Control Room");

  await page.locator("[data-shortcut-open]").click();
  await page.waitForSelector("[data-shortcut-help='board']");
  await page.locator("[data-shortcut-close]").click();
  await page.waitForSelector("[data-shortcut-help]", { state: "detached" });
  pass("the Shortcuts button opens the help overlay and Close dismisses it");

  await browser.close();
} catch (error) {
  daemon.kill();
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}

daemon.kill();
web.kill();
