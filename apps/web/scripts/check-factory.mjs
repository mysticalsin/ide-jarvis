/**
 * US-025: the board shows "factory not connected" and a Jarvis-native card still works.
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const criterion =
  'Given the factory checkout is missing, Then the board shows "factory not connected" and keeps Jarvis-native cards working';
const bannerCriterion =
  'Given the factory checkout is missing, Then the board and the factory page say the checkout was not read and do not present an empty live roadmap';
const boardBanner = "factory not connected. The software factory checkout was not read.";
const factoryBanner =
  "factory not connected. The software factory checkout was not read. No live roadmap was loaded. This canvas is the event log, not factory tickets.";

function fail(detail) {
  console.error(`FAIL: ${criterion}`);
  console.error(detail);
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

const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-factory-ui-"));
const apiPort = await freePort();
await new Promise((resolve, reject) => {
  const child = spawn("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
  child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`cargo ${code}`))));
});
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  stdio: "ignore",
});
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: "ignore",
});

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // starting
    }
    if (Date.now() - started > 20_000) fail(`timed out ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: '{"id":"e1","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"jarvis","card_id":"native","kind":{"type":"idea_captured","title":"Native idea"}}\n',
  });
  if (!imported.ok) fail(await imported.text());
  await waitForOk("http://127.0.0.1:4173/board");
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:4173/board?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`);
  await page.waitForSelector('[data-card-id="native"]');
  const status = await page.locator("[data-factory-status]").innerText();
  if (status !== "factory not connected") fail(status);
  const banner = await page.locator("[data-factory-banner]").innerText();
  if (banner !== boardBanner) fail(banner);
  if (banner.includes("MOCK")) fail("missing checkout is not a MOCK fixture");
  const unread = await page.locator("[data-factory-tickets]").innerText();
  if (unread !== "Factory tickets were not read.") fail(unread);
  const panel = await page.locator("[data-factory-merge]").innerText();
  if (panel.includes("No factory tickets")) fail(panel);
  const title = await page.locator('[data-card-id="native"] [data-title]').innerText();
  if (!title.includes("Native idea")) fail(title);
  await page.goto(
    `http://127.0.0.1:4173/factory?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector("[data-factory-canvas] [data-factory-banner]");
  const canvasStatus = await page.locator("[data-factory-status]").innerText();
  if (canvasStatus !== "factory not connected") fail(canvasStatus);
  const canvasBanner = await page.locator("[data-factory-banner]").innerText();
  if (canvasBanner !== factoryBanner) fail(canvasBanner);
  if (canvasBanner.includes("MOCK")) fail("factory canvas banner invented a MOCK");
  const canvasText = await page.locator(".factory-shell").innerText();
  if (canvasText.includes("No factory tickets")) fail(canvasText);
  console.log(`PASS: ${criterion}`);
  console.log(`PASS: ${bannerCriterion}`);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
