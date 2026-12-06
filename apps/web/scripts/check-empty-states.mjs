/**
 * Empty projections on the board, Control Room, and studio.
 * Each logged line is an acceptance criterion.
 */
import { execFileSync, spawn } from "node:child_process";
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

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // starting
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function assertUnlabeled(text, where) {
  if (text.includes("MOCK")) fail(`${where} empty projection is labeled MOCK`);
}

function killListeners(port) {
  try {
    const out = execFileSync("lsof", ["-t", `-iTCP:${port}`, "-sTCP:LISTEN"], { encoding: "utf8" });
    for (const pid of out.split(/\s+/).filter(Boolean)) {
      try {
        process.kill(Number(pid), "SIGKILL");
      } catch {
        // The listener already exited.
      }
    }
  } catch {
    // Nothing is listening.
  }
}

await runCargoBuild();

killListeners(4173);
await new Promise((resolve) => setTimeout(resolve, 200));

const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-empty-"));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { cwd: repoRoot, stdio: "ignore" },
);
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
    stdio: "ignore",
  },
);

function runCargoBuild() {
  return new Promise((resolve, reject) => {
    const child = spawn("cargo", ["build", "-q", "-p", "jarvisd"], { cwd: repoRoot });
    let stderr = "";
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`cargo build exited ${code}\n${stderr}`));
    });
  });
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk("http://127.0.0.1:4173/board");
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const stream = encodeURIComponent(`ws://127.0.0.1:${apiPort}`);

  await page.goto(`http://127.0.0.1:4173/board?project=jarvis&stream=${stream}`);
  await page.waitForSelector('[data-empty="board"]');
  const boardEmpty = await page.locator('[data-empty="board"]').innerText();
  if (!boardEmpty.includes("No cards")) fail(`board empty ${boardEmpty}`);
  if ((await page.locator('[data-empty="board"]').getAttribute("data-mock")) !== "no") {
    fail("board empty state is marked mock");
  }
  assertUnlabeled(boardEmpty, "board");
  const laneCount = await page.locator("[data-lane]").count();
  const emptyLanes = await page.locator('[data-empty="lane"]').count();
  if (laneCount === 0 || emptyLanes !== laneCount) fail(`empty lanes ${emptyLanes} of ${laneCount}`);
  const laneText = await page.locator('[data-empty="lane"]').first().textContent();
  if (laneText !== "No cards") fail(`lane empty ${laneText}`);
  await page.locator('[data-empty-action="idea"]').click();
  await page.waitForSelector("[data-new-idea]");
  console.log("an empty board projection shows no cards, names each empty lane, and offers a new idea");

  await page.setViewportSize({ width: 390, height: 844 });
  const boardOverflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  if (boardOverflow > 1) fail(`board empty overflow ${boardOverflow}`);
  await page.setViewportSize({ width: 1280, height: 800 });

  const events = readFileSync(eventsPath, "utf8");
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: events,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  await page.waitForSelector('[data-card-id="pty-pool"]', { state: "attached" });
  if ((await page.locator('[data-empty="board"]').count()) !== 0) fail("board empty state stayed after cards arrived");
  const openLanes = await page.locator('[data-lane][data-collapsed="no"]').evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-lane")),
  );
  for (const lane of openLanes) {
    const marked = await page.locator(`[data-lane="${lane}"] [data-empty="lane"]`).count();
    if (marked !== 0) fail(`lane ${lane} has cards and an empty marker`);
  }
  console.log("a board with cards hides the board empty state and keeps empty markers off occupied lanes");

  await page.goto(`http://127.0.0.1:4173/control-room?stream=${stream}`);
  await page.waitForSelector('[data-empty="wall"]');
  await page.waitForSelector('[data-empty="rail"]');
  await page.waitForSelector('[data-empty="session"]');
  const wall = await page.locator('[data-empty="wall"]').innerText();
  const rail = await page.locator('[data-empty="rail"]').innerText();
  const process = await page.locator('.process-inspector [data-empty="session"]').innerText();
  if (!wall.includes("No terminals")) fail(`wall empty ${wall}`);
  if (!rail.includes("No sessions")) fail(`rail empty ${rail}`);
  if (!process.includes("Select a terminal")) fail(`process empty ${process}`);
  if ((await page.locator("[data-tile]").count()) !== 0) fail("empty wall rendered a terminal tile");
  assertUnlabeled(`${wall}\n${rail}\n${process}`, "control room");
  await page.locator("[data-scrollback-query]").fill("scrollback-needle");
  await page.waitForTimeout(300);
  if ((await page.locator('[data-empty="scrollback"]').count()) !== 0) {
    fail("scrollback reported a search with no session selected");
  }
  console.log("an empty control room shows no terminals, no selected process, and does not invent scrollback hits");

  await page.setViewportSize({ width: 390, height: 844 });
  const controlOverflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  if (controlOverflow > 1) fail(`control empty overflow ${controlOverflow}`);
  await page.setViewportSize({ width: 1280, height: 800 });

  await page.goto(`http://127.0.0.1:4173/studio?project=jarvis`);
  await page.waitForSelector('[data-surface="harness-studio"][data-ready="yes"]');
  await page.waitForSelector('[data-studio-status="empty harness log"]');
  for (const [surface, title] of [
    ["versions", "No harness versions"],
    ["evals", "No evaluation set"],
    ["replay", "No replay"],
    ["rollout", "No rollout"],
  ]) {
    const block = page.locator(`[data-empty="${surface}"]`);
    const text = await block.innerText();
    if (!text.includes(title)) fail(`${surface} empty ${text}`);
    if ((await block.getAttribute("data-mock")) !== "no") fail(`${surface} is marked mock`);
    assertUnlabeled(text, surface);
  }
  if ((await page.locator("[data-version]").count()) !== 0) fail("studio invented a harness version");
  if ((await page.locator("[data-replay]").count()) !== 0) fail("studio invented a replay");
  if ((await page.locator("[data-rollout]").count()) !== 0) fail("studio invented a rollout");
  const live = await page.locator('[data-mock="live-fleet"]').innerText();
  const deploy = await page.locator('[data-mock="promotion-deploy"]').innerText();
  if (live !== "MOCK" || deploy !== "MOCK") fail(`stub labels ${live} ${deploy}`);
  console.log("an empty studio shows no versions, no evaluation set, no replay, and no rollout");

  await page.setViewportSize({ width: 390, height: 844 });
  const studioOverflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  if (studioOverflow > 1) fail(`studio empty overflow ${studioOverflow}`);

  await browser.close();
  console.log("empty projections stay unlabeled");
} finally {
  daemon.kill();
  web.kill();
  killListeners(4173);
}
