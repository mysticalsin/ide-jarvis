/**
 * End-to-end UX verification for the calm project-thread rail, Macro list & triage
 * workflow, linked-object inspector backlinks, and zero-overlap keyboard footer.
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

function fail(message) {
  console.error(`FAIL: ${message}`);
  process.exitCode = 1;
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

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // starting
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}

const seedEvents = [
  {
    id: "ux-1",
    seq: 1,
    ts_ms: 1000,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "alpha-api",
    agent_id: "devon",
    kind: { type: "idea_captured", title: "Ship auth refresh" },
  },
  {
    id: "ux-2",
    seq: 2,
    ts_ms: 1001,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "alpha-api",
    agent_id: "devon",
    kind: {
      type: "spec_approved",
      spec_ref: "openspec/changes/auth",
      size: "m",
      touched_paths: ["src/auth.rs"],
    },
  },
  {
    id: "ux-3",
    seq: 3,
    ts_ms: 1002,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "alpha-api",
    agent_id: "devon",
    kind: { type: "task_ready" },
  },
  {
    id: "ux-4",
    seq: 4,
    ts_ms: 1003,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "alpha-api",
    agent_id: "devon",
    kind: {
      type: "agent_started",
      family: "anthropic",
      workspace: { kind: "worktree", path: "/wt/alpha" },
      branch: "jarvis/alpha-api",
    },
  },
  {
    id: "ux-5",
    seq: 5,
    ts_ms: 1004,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "alpha-api",
    agent_id: "devon",
    kind: { type: "agent_needs_input", reason: "permission: run migrations" },
  },
  {
    id: "ux-6",
    seq: 1,
    ts_ms: 1010,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "beta-api",
    agent_id: "codex-1",
    kind: { type: "idea_captured", title: "Harden auth middleware" },
  },
  {
    id: "ux-7",
    seq: 2,
    ts_ms: 1011,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "beta-api",
    agent_id: "codex-1",
    kind: {
      type: "spec_approved",
      spec_ref: "openspec/changes/middleware",
      size: "s",
      touched_paths: ["src/auth.rs"],
    },
  },
  {
    id: "ux-8",
    seq: 3,
    ts_ms: 1012,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "beta-api",
    agent_id: "codex-1",
    kind: { type: "task_ready" },
  },
]
  .map((row) => JSON.stringify(row))
  .join("\n") + "\n";

execFileSync("cargo", ["build", "-q", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-ux-exp-"));

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { cwd: repoRoot, env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" }, stdio: "ignore" },
);
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: seedEvents,
  });
  if (!imported.ok) fail(`seed import failed: ${imported.status}`);
  await waitForOk(`http://127.0.0.1:${webPort}/`);

  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const pageErrors = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));

  const stream = encodeURIComponent(`ws://127.0.0.1:${apiPort}`);
  await page.goto(`http://127.0.0.1:${webPort}/?project=jarvis&now=2000&stream=${stream}`);
  await page.waitForSelector('[data-rail-thread="alpha-api"]');
  await page.waitForSelector('[data-rail-thread="beta-api"]');

  // 1. Rail threads prioritize Needs-You cards first and open inspector without reload
  const threadOrder = await page.locator("[data-rail-thread]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-rail-thread")),
  );
  if (threadOrder[0] !== "alpha-api") fail(`expected needs_you card first in rail threads, got ${threadOrder}`);
  const navBefore = await page.evaluate(() => performance.getEntriesByType("navigation").length);
  await page.locator('[data-rail-thread="alpha-api"]').click();
  await page.waitForSelector('[data-inspector="alpha-api"]');
  const navAfter = await page.evaluate(() => performance.getEntriesByType("navigation").length);
  if (navAfter !== navBefore) fail("clicking a rail thread reloaded the page");
  pass("left rail displays live project threads prioritized by waiting state and opens inspector without reload");

  // 2. Inspector shows human title, lane pill, linked objects, and clickable overlap backlink
  const inspectorHeading = (await page.locator('[data-inspector="alpha-api"] h2').innerText()).trim();
  if (inspectorHeading !== "Ship auth refresh") fail(`inspector title was ${inspectorHeading}`);
  const backlink = page.locator('[data-inspector="alpha-api"] [data-backlink="beta-api"]');
  if ((await backlink.count()) !== 1) fail("overlap backlink to beta-api missing from inspector");
  await backlink.click();
  await page.waitForSelector('[data-inspector="beta-api"]');
  pass("inspector renders card title, linked dev objects, and clickable overlap backlinks");

  // 3. Docked Command Palette / Hotkeys footer stays inside the left rail (no workspace overlap)
  const railBox = await page.locator("[data-rail]").boundingBox();
  const launcherBox = await page.locator(".palette-launcher").boundingBox();
  if (!railBox || !launcherBox || launcherBox.x + launcherBox.width > railBox.x + railBox.width + 2) {
    fail(`launcher overlaps workspace: rail=${JSON.stringify(railBox)} launcher=${JSON.stringify(launcherBox)}`);
  }
  pass("command and hotkey launcher docks cleanly inside the left rail without obstructing the workspace");

  // 4. Macro Fast List View + Needs-me triage filter
  await page.locator('[data-view-mode="list"]').click();
  await page.waitForSelector('[data-list-view="open"]');
  if ((await page.locator("[data-list-card]").count()) !== 2) fail("list view should show both cards");
  await page.locator('[data-triage="needs_you"]').click();
  if ((await page.locator("[data-list-card]").count()) !== 1) fail("Needs me triage should isolate alpha-api");
  if ((await page.locator('[data-list-card="alpha-api"]').count()) !== 1) fail("alpha-api missing from Needs me list");
  await page.locator('[data-triage="all"]').click();
  await page.locator('[data-view-mode="board"]').click();
  await page.waitForSelector(".lanes");
  pass("Board/List view toggle and Needs-me triage filter work cleanly on the event projection");

  // 5. Interactive Project Switcher creates a real daemon project and switches to it
  await page.locator("[data-project-switcher]").click();
  await page.waitForSelector("[data-project-menu]");
  await page.locator("[data-open-new-project]").click();
  await page.locator("[data-new-project-name]").fill("Mobile App");
  await page.locator(".project-create-form button[type='submit']").click();
  await page.waitForURL(/project=mobile-app/);
  await page.waitForSelector('[data-project="mobile-app"]');
  await page.waitForSelector('[data-empty="board"]');
  pass("project switcher creates a real project via POST /v1/projects and switches into onboarding");

  if (pageErrors.length > 0) fail(`page errors: ${pageErrors.join("; ")}`);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
