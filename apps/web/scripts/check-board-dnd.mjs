/**
 * Board lane drag-drop. Each PASS line is checked against the running board.
 * A line is printed only after that check holds. This file does not set passes.
 */
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const CRITERIA = {
  ready:
    "Dragging a Specced card onto Ready emits task_ready and the card moves to Ready",
  dropped: "Dragging a card onto Dropped emits dropped",
  merged: "Dragging a card onto Merged is refused and the card stays",
  mock: "A drag preview is labeled MOCK and is not a board card",
  motion: "Card moves animate 180 ms along the lane path",
  reduced: "prefers-reduced-motion sets the card move to 0 ms",
  keys: "Keyboard proposes a lane and Enter applies the same rule as a drop",
  spec: "Dragging Ideas onto Specced does not emit spec_approved",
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

const unit = spawnSync(
  process.execPath,
  ["--experimental-strip-types", path.join(webRoot, "scripts/lane-drag-unit.ts")],
  { cwd: webRoot, encoding: "utf8" },
);
if (unit.status !== 0) {
  console.error(unit.stdout);
  console.error(unit.stderr);
  process.exit(1);
}

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-dnd-"));
const repo = path.join(root, "repo");
spawnSync("git", ["init", repo], { stdio: "ignore" });
spawnSync("git", ["-C", repo, "config", "user.email", "dev@example.com"]);
spawnSync("git", ["-C", repo, "config", "user.name", "Dev"]);
mkdirSync(path.join(repo, "openspec/changes"), { recursive: true });
writeFileSync(path.join(repo, "openspec/changes/ship.md"), "# ship\n");
writeFileSync(path.join(repo, "README"), "base\n");
spawnSync("git", ["-C", repo, "add", "."], { stdio: "ignore" });
spawnSync("git", ["-C", repo, "commit", "-m", "base"], { stdio: "ignore" });

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = path.join(root, "data");
const dbPath = path.join(dataDir, "events.sqlite");

await new Promise((resolve, reject) => {
  const child = spawn("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
  child.on("error", reject);
  child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`cargo build ${code}`))));
});

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { cwd: repoRoot, stdio: "ignore" },
);
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
    stdio: "ignore",
  },
);

function kinds(cardId) {
  const result = spawnSync(
    "python3",
    [
      "-c",
      `import sqlite3, sys
conn = sqlite3.connect(sys.argv[1])
rows = conn.execute("select kind from events where card_id=? order by seq", (sys.argv[2],)).fetchall()
print(",".join(row[0] for row in rows))
`,
      dbPath,
      cardId,
    ],
    { encoding: "utf8" },
  );
  if (result.status !== 0) throw new Error(result.stderr || "sqlite read failed");
  return result.stdout.trim();
}

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // still starting
    }
    if (Date.now() - started > 30_000) throw new Error(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 80));
  }
}

async function command(body) {
  const response = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/commands`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ org_id: "amaris", ...body }),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`${response.status} ${text}`);
}

async function laneOf(cardId) {
  const response = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/board`);
  if (!response.ok) throw new Error(await response.text());
  const body = await response.json();
  for (const column of body.lanes) {
    if (column.cards.some((card) => card.id === cardId)) return column.lane;
  }
  return "missing";
}

async function idea(id, title) {
  await command({ action: "idea", card_id: id, title });
}

async function spec(id) {
  await command({
    action: "spec",
    card_id: id,
    spec_ref: "openspec/changes/ship.md",
    size: "M",
    repo_path: repo,
    touched_paths: [],
  });
}

async function dragCard(page, cardId, lane) {
  await page.evaluate(() => {
    const view = window;
    view.__previews = [];
    if (view.__previewObs) view.__previewObs.disconnect();
    const obs = new MutationObserver(() => {
      for (const node of document.querySelectorAll("[data-drag-preview]")) {
        const column = node.closest("[data-lane]");
        view.__previews.push({
          text: (node.textContent || "").trim(),
          card: node.hasAttribute("data-card-id"),
          lane: column?.getAttribute("data-lane") ?? "",
          hint: column?.getAttribute("data-drop-hint") ?? "",
        });
      }
    });
    obs.observe(document.body, { subtree: true, childList: true, attributes: true });
    view.__previewObs = obs;
  });
  const handle = page.locator(`[data-drag-handle="${cardId}"]`);
  const target = page.locator(`[data-lane="${lane}"]`);
  await handle.evaluate((node) => node.scrollIntoView({ block: "center", inline: "nearest" }));
  await target.evaluate((node) => node.scrollIntoView({ block: "nearest", inline: "center" }));
  await handle.dragTo(target, { targetPosition: { x: 12, y: 16 } });
  return page.evaluate(() => window.__previews);
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk(`http://127.0.0.1:${webPort}/board`);
  await idea("ship-the-board", "Ship the board");
  await spec("ship-the-board");
  await idea("drop-me", "Drop me");
  await idea("no-merge", "No merge");
  await spec("no-merge");
  await idea("needs-spec", "Needs spec");
  await idea("key-card", "Key card");
  await spec("key-card");
  await idea("quiet-card", "Quiet card");
  await spec("quiet-card");

  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 1100 } });
  const params = new URLSearchParams({
    project: "jarvis",
    repo,
    stream: `ws://127.0.0.1:${apiPort}`,
  });
  await page.goto(`http://127.0.0.1:${webPort}/board?${params}`);
  await page.waitForSelector('[data-stream="open"]');
  await page.waitForSelector('[data-lane="specced"] [data-card-id="ship-the-board"]');

  const token = await page.evaluate(() =>
    getComputedStyle(document.documentElement).getPropertyValue("--motion-card").trim(),
  );
  if (token !== "180ms") fail(CRITERIA.motion, `token is ${token}`);

  const shipPreviews = await dragCard(page, "ship-the-board", "ready");
  const mockPreview = shipPreviews.find((row) => row.lane === "ready" && row.text === "MOCK" && row.card === false);
  if (!mockPreview) fail(CRITERIA.mock, JSON.stringify(shipPreviews));
  pass(CRITERIA.mock);
  await page.waitForSelector('[data-lane="ready"] [data-card-id="ship-the-board"]');
  await page.waitForFunction(() => {
    const node = document.querySelector('[data-lane="ready"] [data-card-id="ship-the-board"]');
    return node?.getAttribute("data-last-move-ms") === "180" && node.getAttribute("data-last-move-anim") === "yes";
  });
  if ((await laneOf("ship-the-board")) !== "ready" || kinds("ship-the-board") !== "idea_captured,spec_approved,task_ready") {
    fail(CRITERIA.ready, `${await laneOf("ship-the-board")} ${kinds("ship-the-board")}`);
  }
  pass(CRITERIA.ready);
  pass(CRITERIA.motion);

  await dragCard(page, "drop-me", "dropped");
  await page.waitForSelector('[data-lane="dropped"] [data-card-id="drop-me"]');
  if ((await laneOf("drop-me")) !== "dropped" || kinds("drop-me") !== "idea_captured,dropped") {
    fail(CRITERIA.dropped, `${await laneOf("drop-me")} ${kinds("drop-me")}`);
  }
  pass(CRITERIA.dropped);

  await dragCard(page, "no-merge", "merged");
  await page.waitForSelector('[data-drag-refused="no-merge"]');
  const refusal = (await page.locator('[data-drag-refused="no-merge"]').innerText()).trim();
  if (refusal !== "Nobody drags a card into Merged.") fail(CRITERIA.merged, refusal);
  if ((await laneOf("no-merge")) !== "specced" || kinds("no-merge") !== "idea_captured,spec_approved") {
    fail(CRITERIA.merged, `${await laneOf("no-merge")} ${kinds("no-merge")}`);
  }
  const stayed = await page.locator('[data-lane="specced"] [data-card-id="no-merge"]').count();
  if (stayed !== 1) fail(CRITERIA.merged, "card left Specced");
  pass(CRITERIA.merged);

  await dragCard(page, "needs-spec", "specced");
  await page.waitForSelector('[data-drag-outcome="needs_spec"]');
  const specNotice = (await page.locator('[data-drag-outcome="needs_spec"]').innerText()).trim();
  if (!specNotice.includes("does not emit spec_approved")) fail(CRITERIA.spec, specNotice);
  if ((await laneOf("needs-spec")) !== "ideas" || kinds("needs-spec") !== "idea_captured") {
    fail(CRITERIA.spec, `${await laneOf("needs-spec")} ${kinds("needs-spec")}`);
  }
  pass(CRITERIA.spec);

  const keyHandle = page.locator('[data-drag-handle="key-card"]');
  await keyHandle.focus();
  await page.keyboard.press("ArrowRight");
  await page.waitForSelector('[data-drag-handle="key-card"] [data-proposed-lane="ready"]');
  const keyPreview = (await page.locator('[data-lane="ready"] [data-drag-preview="MOCK"]').innerText()).trim();
  if (keyPreview !== "MOCK") fail(CRITERIA.keys, keyPreview);
  await page.keyboard.press("Enter");
  await page.waitForSelector('[data-lane="ready"] [data-card-id="key-card"]');
  if ((await laneOf("key-card")) !== "ready" || !kinds("key-card").endsWith("task_ready")) {
    fail(CRITERIA.keys, `${await laneOf("key-card")} ${kinds("key-card")}`);
  }
  pass(CRITERIA.keys);

  const quiet = await browser.newPage({ viewport: { width: 1440, height: 1100 } });
  await quiet.emulateMedia({ reducedMotion: "reduce" });
  await quiet.goto(`http://127.0.0.1:${webPort}/board?${params}`);
  await quiet.waitForSelector('[data-lane="specced"] [data-card-id="quiet-card"]');
  const reducedToken = await quiet.evaluate(() =>
    getComputedStyle(document.documentElement).getPropertyValue("--motion-card").trim(),
  );
  if (reducedToken !== "0ms") fail(CRITERIA.reduced, reducedToken);
  await quiet.locator('[data-drag-handle="quiet-card"]').focus();
  await quiet.keyboard.press("ArrowRight");
  await quiet.waitForSelector('[data-drag-handle="quiet-card"] [data-proposed-lane="ready"]');
  await quiet.keyboard.press("Enter");
  await quiet.waitForSelector('[data-lane="ready"] [data-card-id="quiet-card"]');
  await quiet.waitForFunction(() => {
    const node = document.querySelector('[data-lane="ready"] [data-card-id="quiet-card"]');
    return node?.getAttribute("data-last-move-ms") === "0";
  });
  const quietAnim = await quiet
    .locator('[data-lane="ready"] [data-card-id="quiet-card"]')
    .getAttribute("data-last-move-anim");
  if (quietAnim != null) fail(CRITERIA.reduced, `animation ran: ${quietAnim}`);
  if ((await laneOf("quiet-card")) !== "ready" || !kinds("quiet-card").endsWith("task_ready")) {
    fail(CRITERIA.reduced, `${await laneOf("quiet-card")} ${kinds("quiet-card")}`);
  }
  pass(CRITERIA.reduced);

  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}

if (process.exitCode) process.exit(process.exitCode);
