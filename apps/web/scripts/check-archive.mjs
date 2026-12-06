/**
 * Card archive and restore. Each PASS line is a criterion this script checked.
 * A line is printed only after the assertion holds.
 */
import { spawn } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const CRITERIA = {
  hide: "Archive hides the card from its lane and lists it with that same lane and the reason",
  restore: "Restore puts the card back on that lane and clears the archive list",
  again: "A second archive while the card is archived is rejected and the card stays archived",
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
    const child = spawn(command, args, options);
    child.on("error", reject);
    child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`${command} exited ${code}`))));
  });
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
    if (Date.now() - started > 20_000) throw new Error(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 80));
  }
}

await run("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = path.join(repoRoot, "target", `archive-check-${apiPort}`);
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  stdio: "ignore",
});
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: "ignore",
});

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk(`http://127.0.0.1:${webPort}/board`);
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  const params = new URLSearchParams({
    project: "jarvis",
    stream: `ws://127.0.0.1:${apiPort}`,
  });
  await page.goto(`http://127.0.0.1:${webPort}/board?${params}`);
  await page.locator("h1").click();
  await page.keyboard.press("n");
  await page.locator("[data-idea-title]").fill("Archive me");
  await page.locator("[data-new-idea] button").click();
  await page.waitForSelector('[data-lane="ideas"] [data-card-id="archive-me"]');
  await page.locator("[data-archive='archive-me']").click();
  await page.waitForSelector("[data-archive-list] [data-card-id='archive-me'][data-archived='yes']");

  const stillInIdeas = await page.locator('[data-lane="ideas"] [data-card-id="archive-me"]').count();
  if (stillInIdeas !== 0) fail(CRITERIA.hide, "card stayed in Ideas");
  const lane = await page.locator("[data-archive-lane='ideas']").innerText();
  if (lane.trim() !== "Ideas") fail(CRITERIA.hide, `lane text was ${lane}`);
  const reason = await page.locator("[data-archive-reason='archived']").innerText();
  if (!reason.includes("archived")) fail(CRITERIA.hide, reason);
  const projection = await page.locator("[data-board-lines]").innerText();
  if (!projection.includes("Archive (1)")) fail(CRITERIA.hide, projection);
  if (!projection.includes("lane Ideas | archived")) fail(CRITERIA.hide, projection);
  if (projection.split("Archive (1)")[0].includes("archive-me")) {
    fail(CRITERIA.hide, "archived card still printed under a lane");
  }
  pass(CRITERIA.hide);

  await page.locator("[data-restore='archive-me']").click();
  await page.waitForSelector('[data-lane="ideas"] [data-card-id="archive-me"]');
  const stillArchived = await page.locator("[data-archive-list] [data-card-id='archive-me']").count();
  if (stillArchived !== 0) fail(CRITERIA.restore, "card stayed in the archive");
  const restoredLines = await page.locator("[data-board-lines]").innerText();
  if (restoredLines.includes("Archive (")) fail(CRITERIA.restore, restoredLines);
  pass(CRITERIA.restore);

  await page.locator("[data-archive='archive-me']").click();
  await page.waitForSelector("[data-archive-list] [data-card-id='archive-me']");
  const status = await page.evaluate(async () => {
    const response = await fetch("/v1/projects/jarvis/commands", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        action: "archive",
        org_id: "amaris",
        card_id: "archive-me",
        reason: "again",
      }),
    });
    return response.status;
  });
  if (status !== 409) fail(CRITERIA.again, `status ${status}`);
  const kept = await page.locator("[data-archive-list] [data-card-id='archive-me'][data-archived='yes']").count();
  const returned = await page.locator('[data-lane="ideas"] [data-card-id="archive-me"]').count();
  if (kept !== 1 || returned !== 0) fail(CRITERIA.again, `archive ${kept} ideas ${returned}`);
  const mock = await page.locator("[data-archive-list]").innerText();
  if (mock.includes("MOCK")) fail(CRITERIA.again, "archive list is labelled MOCK");
  pass(CRITERIA.again);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
