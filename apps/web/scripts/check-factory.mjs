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
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort"], {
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
  const title = await page.locator('[data-card-id="native"] [data-title]').innerText();
  if (!title.includes("Native idea")) fail(title);
  console.log(`PASS: ${criterion}`);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
