/**
 * Visual Harness Studio, No-JSON Builder, and Automatic Task-Based Selection E2E test.
 *
 * Verifies:
 * 1. /studio displays all 6 built-in task harnesses and live 5-stage visual execution blueprint.
 * 2. Building a custom harness visually via clickable pills & tags persists across reloads.
 * 3. Live Auto-Selector routes built-in tasks (security, UI, QA) and the newly built custom harness.
 * 4. /board New Idea preview & Card Inspector automatically select the matching harness, support
 *    manual pinning, persist pins across reload, and return to auto selection cleanly.
 */
import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

function fail(detail) {
  throw new Error(typeof detail === "string" ? detail : String(detail));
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
    await new Promise((resolve) => setTimeout(resolve, 60));
  }
}

const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-harness-auto-ui-"));
const apiPort = await freePort();
const webPort = await freePort();

await new Promise((resolve, reject) => {
  const child = spawn("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
  child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`cargo ${code}`))));
});

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { stdio: "ignore" },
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

let browser;
try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk(`http://127.0.0.1:${webPort}/studio`);

  browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 960 } });
  const pageErrors = [];
  page.on("pageerror", (err) => pageErrors.push(err.message));

  // 1. Open /studio -> verify 6 built-in harnesses & interactive 5-stage visual blueprint
  await page.goto(`http://127.0.0.1:${webPort}/studio?project=harness-e2e`);
  await page.waitForSelector('[data-surface="harness-studio"][data-ready="yes"]');

  const builtInCount = await page.locator("[data-harness-card]").count();
  if (builtInCount !== 6) fail(`expected 6 built-in harnesses, got ${builtInCount}`);

  const stageCount = await page.locator("[data-blueprint-stage]").count();
  if (stageCount !== 5) fail(`expected 5 visual blueprint stages, got ${stageCount}`);

  // Clicking security-auditor card updates live blueprint immediately
  await page.locator('[data-harness-card="security-auditor"]').click();
  const bpName = await page.locator("[data-blueprint-name]").innerText();
  if (!bpName.includes("Security")) fail(`blueprint did not switch: ${bpName}`);
  console.log("PASS: Visual Harness Studio renders 6 built-in harnesses and interactive 5-stage blueprint");

  // 2. Live Auto-Selector Simulator routes built-in task types accurately
  await page.locator('[data-sim-sample="Security audit"]').click();
  await page.waitForSelector('[data-sim-winner="security-auditor"]');
  await page.locator('[data-sim-sample="UI polish"]').click();
  await page.waitForSelector('[data-sim-winner="ui-craftsman"]');
  await page.locator('[data-sim-sample="QA E2E gate"]').click();
  await page.waitForSelector('[data-sim-winner="qa-verifier"]');
  console.log("PASS: Live Auto-Selector Simulator routes Security, UI, and QA tasks automatically");

  // 3. Build a brand-new custom harness visually (no JSON), persist across reload, and auto-select it
  await page.locator("[data-new-harness]").click();
  await page.locator("[data-builder-name]").fill("Database Migrator");
  await page.locator("[data-builder-id]").fill("db-migrator");
  await page.locator("[data-builder-tagline]").fill("Zero-downtime Postgres schema migrations");
  await page.locator('[data-task-type-chip="devops"]').click();

  const kwInput = page.locator('[data-chip-input="keywords"]');
  await kwInput.fill("postgres, migration, schema");
  await kwInput.press("Enter");

  const pathInput = page.locator('[data-chip-input="paths"]');
  await pathInput.fill("migrations/, .sql");
  await pathInput.press("Enter");

  await page.locator("[data-builder-priority]").fill("90");
  await page.locator("[data-save-harness]").click();
  await page.waitForSelector('[data-save-notice="ok"]');

  // Reload and confirm custom harness persisted cleanly
  await page.reload();
  await page.waitForSelector('[data-surface="harness-studio"][data-ready="yes"]');
  await page.waitForSelector('[data-harness-card="db-migrator"]');

  // Test the newly created harness in Live Auto-Selector
  await page.locator("[data-sim-title]").fill("Add Postgres schema migration for ledger");
  await page.locator("[data-sim-paths]").fill("migrations/0042_ledger.sql");
  await page.waitForSelector('[data-sim-winner="db-migrator"]');
  const simMode = await page.locator("[data-sim-mode]").getAttribute("data-sim-mode");
  if (simMode !== "auto") fail(`expected auto mode for custom harness, got ${simMode}`);
  console.log("PASS: Visual Harness Builder creates custom harness that persists and auto-selects on matching tasks");

  // 4. Verify live automatic harness selection on /board (New Idea preview + Card Inspector + manual pin)
  await page.goto(`http://127.0.0.1:${webPort}/board?project=harness-e2e`);
  await page.waitForSelector('[data-board][data-link-phase="online"]');

  await page.locator("[data-rail-new-idea]").click();
  await page.waitForSelector("[data-idea-title]");
  await page.locator("[data-idea-title]").fill("Add Postgres schema migration for invoices");
  await page.waitForSelector('[data-idea-auto-harness="db-migrator"]');

  await page.locator('[data-new-idea] button[type="submit"]').click();
  const cardSelector = '[data-card-id="add-postgres-schema-migration-for-invoices"]';
  await page.waitForSelector(cardSelector);
  await page.locator(cardSelector).click();

  // Inspector automatically picks db-migrator in auto mode
  await page.waitForSelector('[data-inspector-harness="db-migrator"][data-inspector-harness-mode="auto"]');

  // Pin card manually to security-auditor, reload, and verify persistence
  await page.locator("[data-inspector-harness-select]").selectOption("security-auditor");
  await page.waitForSelector('[data-inspector-harness="security-auditor"][data-inspector-harness-mode="manual_override"]');

  await page.reload();
  await page.waitForSelector('[data-inspector-harness="security-auditor"][data-inspector-harness-mode="manual_override"]');

  // Switch back to Auto -> returns cleanly to db-migrator
  await page.locator("[data-inspector-harness-select]").selectOption("auto");
  await page.waitForSelector('[data-inspector-harness="db-migrator"][data-inspector-harness-mode="auto"]');

  if (pageErrors.length > 0) {
    fail(`unhandled page errors: ${pageErrors.join("; ")}`);
  }
  console.log("PASS: Board New Idea & Card Inspector automatically select custom harnesses and support persistent manual pins");
} catch (err) {
  console.error("FAIL: check-harness-auto");
  console.error(err instanceof Error ? err.message : err);
  process.exitCode = 1;
} finally {
  if (browser) await browser.close();
  daemon.kill();
  web.kill();
}
