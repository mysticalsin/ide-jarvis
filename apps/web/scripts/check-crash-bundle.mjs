// Crash report bundle: a recorded process exit is listed without a MOCK label,
// a preview says MOCK and does not invent a crash, and an empty project says
// no crashes were recorded.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const secretToken = "crash-bundle-test-token";
const secretSk = "sk-crashbundletestonly0001";

const recorded =
  "Given a recorded process exit, When the crash report page loads, Then it lists that reason, redacts secrets, and does not show MOCK";
const preview =
  "Given preview=mock, When the crash report page loads, Then the screen says MOCK and the download does not invent a crash";
const empty =
  "Given a project with no crash events, When the crash report page loads, Then it says no crashes were recorded";
const offline =
  "Given the daemon is unreachable, When the crash report page loads, Then the screen says MOCK and the download does not invent a crash";

function fail(criterion, detail) {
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

function run(command, args, cwd) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd, stdio: "inherit" });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${command} exited ${code}`));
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
    if (Date.now() - started > 20_000) throw new Error(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
}

await run("cargo", ["build", "-p", "jarvisd"], repoRoot);

const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-crash-ui-"));
const apiPort = await freePort();
const webPort = await freePort();
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { stdio: "ignore" },
);
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort", "--bypass-lock"],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
    stdio: "ignore",
    detached: true,
  },
);

const log = [
  JSON.stringify({
    id: "idea-1",
    seq: 1,
    ts_ms: 10,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "crash-card",
    kind: { type: "idea_captured", title: `leaked ${secretSk}` },
  }),
  JSON.stringify({
    id: "exit-1",
    seq: 2,
    ts_ms: 20,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "crash-card",
    agent_id: "agent-1",
    kind: { type: "blocked", reason: `process exit 1 token=${secretToken}` },
  }),
  JSON.stringify({
    id: "quiet-1",
    seq: 1,
    ts_ms: 12,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "quiet-card",
    kind: { type: "idea_captured", title: "Quiet card" },
  }),
  JSON.stringify({
    id: "quiet-2",
    seq: 2,
    ts_ms: 16,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "quiet-card",
    kind: { type: "blocked", reason: "no gates configured" },
  }),
].join("\n");

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: `${log}\n`,
  });
  if (!imported.ok) fail(recorded, await imported.text());
  await waitForOk(`http://127.0.0.1:${webPort}/crash-bundle`);

  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${webPort}/crash-bundle?project=jarvis&org=amaris`);
  await page.waitForSelector('[data-page="crash-bundle"][data-status="ready"][data-mock="false"]');
  const reason = await page.locator("[data-crash-reason]").innerText();
  const pageText = await page.locator("body").innerText();
  const reportText = await page.locator('[data-page="crash-bundle"]').innerText();
  if (!reason.includes("process exit 1") || !reason.includes("[redacted]")) {
    fail(recorded, reason);
  }
  if (pageText.includes(secretToken) || pageText.includes(secretSk)) {
    fail(recorded, "secret on the live report");
  }
  if (reportText.includes("MOCK") || (await page.locator("[data-mock-banner]").count()) !== 0) {
    fail(recorded, "MOCK label on the live crash report");
  }
  if (await page.locator('[data-crash-id="quiet-2"]').count()) {
    fail(recorded, "a non-crash blocked reason was listed");
  }
  const downloadPromise = page.waitForEvent("download");
  await page.locator("[data-export-crash-bundle]").click();
  const download = await downloadPromise;
  const saved = path.join(dataDir, "downloaded.json");
  await download.saveAs(saved);
  const exported = readFileSync(saved, "utf8");
  if (exported.includes(secretToken) || exported.includes(secretSk)) {
    fail(recorded, "secret leaked into the download");
  }
  const parsed = JSON.parse(exported);
  if (parsed.mock !== false || parsed.crashes.length !== 1 || parsed.crashes[0].card_id !== "crash-card") {
    fail(recorded, JSON.stringify({ mock: parsed.mock, crashes: parsed.crashes }));
  }
  await page.setViewportSize({ width: 390, height: 844 });
  const button = await page.locator("[data-export-crash-bundle]").boundingBox();
  if (!button || button.width < 40 || button.x < 0 || button.x + button.width > 390) {
    fail(recorded, `download control is outside the mobile viewport ${JSON.stringify(button)}`);
  }
  console.log(`PASS: ${recorded}`);

  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(
    `http://127.0.0.1:${webPort}/crash-bundle?project=jarvis&org=amaris&preview=mock`,
  );
  await page.waitForSelector('[data-page="crash-bundle"][data-status="mock"][data-mock="true"]');
  const banner = await page.locator("[data-mock-banner]").innerText();
  if (!banner.includes("MOCK") || !banner.includes("No crash was recorded")) {
    fail(preview, banner);
  }
  const previewDownload = page.waitForEvent("download");
  await page.locator("[data-export-crash-bundle]").click();
  const previewFile = await previewDownload;
  const previewPath = path.join(dataDir, "preview.json");
  await previewFile.saveAs(previewPath);
  const previewText = readFileSync(previewPath, "utf8");
  const previewJson = JSON.parse(previewText);
  if (previewJson.mock !== true || previewJson.crashes.length !== 0) {
    fail(preview, previewText);
  }
  if (previewText.includes("crash-card") || previewText.includes(secretToken) || previewText.includes(secretSk)) {
    fail(preview, "preview invented a recorded crash");
  }
  console.log(`PASS: ${preview}`);

  await page.goto(`http://127.0.0.1:${webPort}/crash-bundle?project=empty-project&org=amaris`);
  await page.waitForSelector('[data-page="crash-bundle"][data-status="ready"][data-mock="false"]');
  const emptyText = await page.locator("[data-empty]").innerText();
  if (emptyText !== "No crashes recorded.") fail(empty, emptyText);
  if ((await page.locator("[data-crash-reason]").count()) !== 0) {
    fail(empty, "empty project listed a crash");
  }
  console.log(`PASS: ${empty}`);

  daemon.kill();
  const downStarted = Date.now();
  for (;;) {
    try {
      await fetch(`http://127.0.0.1:${apiPort}/v1/health`);
    } catch {
      break;
    }
    if (Date.now() - downStarted > 5_000) fail(offline, "daemon still answered /v1/health");
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  await page.goto(`http://127.0.0.1:${webPort}/crash-bundle?project=jarvis&org=amaris`);
  await page.waitForSelector('[data-page="crash-bundle"][data-status="mock"][data-mock="true"]');
  const offlineBanner = await page.locator("[data-mock-banner]").innerText();
  if (!offlineBanner.includes("MOCK") || !offlineBanner.includes("No crash was recorded")) {
    fail(offline, offlineBanner);
  }
  if ((await page.locator("[data-crash-reason]").count()) !== 0) {
    fail(offline, "unreachable daemon listed a recorded crash");
  }
  const offlineDownload = page.waitForEvent("download");
  await page.locator("[data-export-crash-bundle]").click();
  const offlineFile = await offlineDownload;
  const offlinePath = path.join(dataDir, "offline.json");
  await offlineFile.saveAs(offlinePath);
  const offlineText = readFileSync(offlinePath, "utf8");
  const offlineJson = JSON.parse(offlineText);
  if (offlineJson.mock !== true || offlineJson.crashes.length !== 0) {
    fail(offline, offlineText);
  }
  if (
    offlineText.includes("crash-card") ||
    offlineText.includes("process exit") ||
    offlineText.includes(secretToken) ||
    offlineText.includes(secretSk)
  ) {
    fail(offline, "unreachable daemon invented a recorded crash");
  }
  const offlineUrl = page.url();
  if (offlineUrl.includes("preview=mock")) fail(offline, `used preview=mock: ${offlineUrl}`);
  console.log(`PASS: ${offline}`);

  await browser.close();
} catch (error) {
  const message = error instanceof Error ? error.message : String(error);
  const criterion = message.includes(offline) ? offline : recorded;
  fail(criterion, message);
} finally {
  daemon.kill();
  if (web.pid) {
    try {
      process.kill(-web.pid, "SIGTERM");
    } catch {
      web.kill();
    }
  }
}
