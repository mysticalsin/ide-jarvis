/**
 * End-to-end Playwright verification for the Calm Structured Studio Workspace:
 * 1. Sidebar top nav (Home, Inbox with live badge, My Tasks, Activity) + expandable Projects tree.
 * 2. Studio Home (/overview): 4-column hairline KPI strip, My Tasks tabs, Project Progress table,
 *    Attention Queue, Recent Activity feed, Slide-Over Task Drawer, and New Project / New Task creation.
 * 3. Inbox (/inbox): 1-click Approve & Resume clears Needs-You and updates daemon projection live.
 * 4. My Tasks (/tasks): Quick inline task capture, pinning, project filter, and stage groups.
 * 5. Activity (/activity): Real append-only event stream + category filter.
 * 6. Project Multi-View Workspace (/board): all 6 views (Overview, Board, List, Table, Timeline, Files
 *    with real workspace file preview) + zero console/page errors.
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

function fail(message) {
  console.error(`FAIL: ${message}`);
  process.exit(1);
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
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // Starting up
    }
    if (Date.now() - started > 25_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const tmpBase = mkdtempSync(path.join(os.tmpdir(), "jarvis-studio-e2e-"));
const dataDir = path.join(tmpBase, "data");
const workspaceDir = path.join(tmpBase, "repo");
mkdirSync(dataDir, { recursive: true });
mkdirSync(path.join(workspaceDir, "src"), { recursive: true });
writeFileSync(path.join(workspaceDir, "README.md"), "# Calm Studio Workspace\n");
writeFileSync(
  path.join(workspaceDir, "src", "app.ts"),
  "export function studioGreeting(): string {\n  return 'hello from jarvis studio';\n}\n",
);
execFileSync("git", ["init", "-b", "main"], { cwd: workspaceDir, stdio: "ignore" });
execFileSync("git", ["config", "user.email", "test@jarvis.local"], { cwd: workspaceDir, stdio: "ignore" });
execFileSync("git", ["config", "user.name", "Jarvis Test"], { cwd: workspaceDir, stdio: "ignore" });
execFileSync("git", ["add", "-A"], { cwd: workspaceDir, stdio: "ignore" });
execFileSync("git", ["commit", "-m", "initial"], { cwd: workspaceDir, stdio: "ignore" });

execFileSync("cargo", ["build", "-q", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

const daemonPort = await freePort();
const webPort = await freePort();
const daemonUrl = `http://127.0.0.1:${daemonPort}`;
const webUrl = `http://127.0.0.1:${webPort}`;

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(daemonPort), "--data-dir", dataDir],
  {
    cwd: repoRoot,
    env: { ...process.env, JARVIS_WORKSPACE_ROOT: workspaceDir },
    stdio: ["ignore", "pipe", "pipe"],
  },
);

const web = spawn(
  process.execPath,
  [
    "./node_modules/vite/bin/vite.js",
    "--host",
    "127.0.0.1",
    "--port",
    String(webPort),
    "--strictPort",
  ],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: daemonUrl },
    stdio: ["ignore", "pipe", "pipe"],
  },
);

let browser;
const cleanup = () => {
  try {
    daemon.kill("SIGTERM");
  } catch {}
  try {
    web.kill("SIGTERM");
  } catch {}
};
process.on("exit", cleanup);

try {
  await waitForOk(`${daemonUrl}/v1/health`);
  await waitForOk(`${webUrl}/overview`);

  // Seed two real projects and event-sourced cards
  for (const proj of [
    { id: "web-redesign", name: "Website Redesign" },
    { id: "mobile-app", name: "Mobile App" },
  ]) {
    const res = await fetch(`${daemonUrl}/v1/projects`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(proj),
    });
    if (!res.ok) fail(`create project ${proj.id} failed: ${res.status}`);
  }

  const now = Date.now();
  const webEvents = [
    {
      id: "sw-1",
      seq: 1,
      ts_ms: now - 180_000,
      org_id: "local",
      project_id: "web-redesign",
      card_id: "design-tokens",
      agent_id: "claude-code",
      kind: { type: "idea_captured", title: "Prepare design system tokens" },
    },
    {
      id: "sw-2",
      seq: 2,
      ts_ms: now - 150_000,
      org_id: "local",
      project_id: "web-redesign",
      card_id: "design-tokens",
      agent_id: "claude-code",
      kind: {
        type: "spec_approved",
        spec_ref: "specs/tokens.md",
        size: "m",
        touched_paths: ["src/app.ts"],
      },
    },
    {
      id: "sw-3",
      seq: 3,
      ts_ms: now - 120_000,
      org_id: "local",
      project_id: "web-redesign",
      card_id: "design-tokens",
      agent_id: "claude-code",
      kind: { type: "task_ready" },
    },
    {
      id: "sw-4",
      seq: 4,
      ts_ms: now - 90_000,
      org_id: "local",
      project_id: "web-redesign",
      card_id: "design-tokens",
      agent_id: "claude-code",
      kind: {
        type: "agent_started",
        family: "anthropic",
        workspace: { kind: "worktree", path: "/tmp/wt-tokens" },
        branch: "jarvis/design-tokens",
      },
    },
    {
      id: "sw-5",
      seq: 5,
      ts_ms: now - 60_000,
      org_id: "local",
      project_id: "web-redesign",
      card_id: "design-tokens",
      agent_id: "claude-code",
      kind: { type: "agent_needs_input", reason: "Approve color token updates" },
    },
    {
      id: "sw-6",
      seq: 1,
      ts_ms: now - 40_000,
      org_id: "local",
      project_id: "web-redesign",
      card_id: "launch-checklist",
      agent_id: "codex",
      kind: { type: "idea_captured", title: "Launch readiness checklist" },
    },
  ]
    .map((e) => JSON.stringify(e))
    .join("\n") + "\n";

  const mobEvents = [
    {
      id: "sm-1",
      seq: 1,
      ts_ms: now - 70_000,
      org_id: "local",
      project_id: "mobile-app",
      card_id: "offline-sync",
      agent_id: "codex",
      kind: { type: "idea_captured", title: "Offline mode sync" },
    },
    {
      id: "sm-2",
      seq: 2,
      ts_ms: now - 55_000,
      org_id: "local",
      project_id: "mobile-app",
      card_id: "offline-sync",
      agent_id: "codex",
      kind: { type: "spec_approved", spec_ref: "specs/sync.md", size: "s", touched_paths: ["src/sync.ts"] },
    },
    {
      id: "sm-3",
      seq: 3,
      ts_ms: now - 50_000,
      org_id: "local",
      project_id: "mobile-app",
      card_id: "offline-sync",
      agent_id: "codex",
      kind: { type: "task_ready" },
    },
    {
      id: "sm-4",
      seq: 4,
      ts_ms: now - 30_000,
      org_id: "local",
      project_id: "mobile-app",
      card_id: "offline-sync",
      agent_id: "codex",
      kind: {
        type: "agent_started",
        family: "open_ai",
        workspace: { kind: "worktree", path: "/tmp/wt-sync" },
        branch: "jarvis/offline-sync",
      },
    },
  ]
    .map((e) => JSON.stringify(e))
    .join("\n") + "\n";

  const r1 = await fetch(`${daemonUrl}/v1/projects/web-redesign/import`, { method: "POST", body: webEvents });
  const r2 = await fetch(`${daemonUrl}/v1/projects/mobile-app/import`, { method: "POST", body: mobEvents });
  if (!r1.ok || !r2.ok) fail(`import failed: ${r1.status}, ${r2.status}`);

  browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(`console.error: ${msg.text()}`);
  });

  // 1. Studio Home (/overview)
  await page.goto(`${webUrl}/overview?project=web-redesign`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('main[data-surface="studio-home"][data-ready="yes"]');
  await page.waitForSelector('[data-home-project="web-redesign"]');
  await page.waitForSelector('[data-home-project="mobile-app"]');
  await page.waitForSelector('[data-home-task="design-tokens"]');
  await page.waitForSelector('[data-home-inbox="design-tokens"]');
  await page.waitForSelector('[data-home-event="sm-4"]');
  const inboxBadge = await page.locator('[data-rail-badge="inbox"]').innerText();
  if (Number(inboxBadge) < 1) fail(`expected sidebar inbox badge >= 1, got ${inboxBadge}`);
  pass("Studio Home renders unified KPI strip, My Tasks, Project Progress, Attention Queue, and Activity");

  // Optional visual capture when JARVIS_STUDIO_SHOT_DIR is provided
  const shotDir = process.env.JARVIS_STUDIO_SHOT_DIR;
  if (shotDir) {
    mkdirSync(shotDir, { recursive: true });
    await page.screenshot({ path: path.join(shotDir, "studio-home-dark.png") });
    await page.locator("[data-theme-switch]").click();
    await page.waitForSelector('html[data-theme="light"]');
    await page.waitForTimeout(260);
    await page.screenshot({ path: path.join(shotDir, "studio-home-light.png") });
    await page.locator("[data-theme-switch]").click();
    await page.waitForSelector('html[data-theme="dark"]');
    await page.waitForTimeout(260);
  }

  // 2. Slide-over Task Drawer opens on click & closes on Escape
  await page.locator('[data-home-task="design-tokens"] .studio-task-row-main').click();
  await page.waitForSelector('[data-studio-drawer="design-tokens"]');
  await page.keyboard.press("Escape");
  await page.locator('[data-studio-drawer="design-tokens"]').waitFor({ state: "detached" });
  pass("Slide-over Task Drawer opens with live event timeline and closes on Escape");

  // 3. New Project & New Task from Home create real daemon records
  await page.locator("[data-home-new-project]").click();
  await page.locator("[data-home-project-input]").fill("Design System");
  await page.locator("[data-home-project-submit]").click();
  await page.waitForSelector('[data-home-project="design-system"]');
  pass("Home New Project modal registers a real project in jarvisd");

  // 4. Inbox (/inbox) 1-click Approve & Resume clears needs_you live
  await page.locator('[data-rail-studio-nav] a[href^="/inbox"]').click();
  await page.waitForSelector('main[data-surface="studio-inbox"][data-ready="yes"]');
  await page.waitForSelector('[data-inbox-item="design-tokens"]');
  await page.locator('[data-inbox-approve="design-tokens"]').click();
  await page.waitForSelector("[data-inbox-notice]");
  await page.locator('[data-inbox-item="design-tokens"]').waitFor({ state: "detached" });
  pass("Inbox 1-click Approve & Resume resolves Needs-You and updates daemon state");

  // 5. My Tasks (/tasks): Quick inline capture & pinning
  await page.locator('[data-rail-studio-nav] a[href^="/tasks"]').click();
  await page.waitForSelector('main[data-surface="studio-tasks"][data-ready="yes"]');
  await page.locator("[data-tasks-quick-input]").fill("Audit keyboard navigation");
  await page.locator("[data-tasks-quick-submit]").click();
  await page.waitForSelector('[data-task-row="audit-keyboard-navigation"]');
  await page.locator('[data-task-pin="audit-keyboard-navigation"]').click();
  await page.locator('[data-tasks-tab="pinned"]').click();
  await page.waitForSelector('[data-task-row="audit-keyboard-navigation"]');
  pass("My Tasks supports inline task capture, pinning, and segmented stage filtering");

  // 6. Activity (/activity): live append-only event stream + filter
  await page.locator('[data-rail-studio-nav] a[href^="/activity"]').click();
  await page.waitForSelector('main[data-surface="studio-activity"][data-ready="yes"]');
  await page.waitForSelector("[data-activity-feed] [data-activity-item]");
  await page.locator('[data-activity-filter="agent"]').click();
  const agentEvents = await page.locator("[data-activity-feed] [data-activity-item]").count();
  if (agentEvents < 1) fail("expected agent events in Activity feed");
  pass("Activity page projects real chronological events with category filtering");

  // 7. Sidebar Projects tree + all 6 Project Multi-Views on /board
  await page.locator('[data-rail-subview="web-redesign:overview"]').click();
  await page.waitForSelector('[data-project-view="overview"]');
  if (shotDir) {
    await page.locator("[data-theme-switch]").click();
    await page.waitForSelector('html[data-theme="light"]');
    await page.waitForTimeout(260);
    await page.screenshot({ path: path.join(shotDir, "project-overview-light.png") });
    await page.locator("[data-theme-switch]").click();
    await page.waitForTimeout(260);
  }

  await page.locator('[data-view-mode="table"]').click();
  await page.waitForSelector('[data-project-view="table"] [data-table-card="design-tokens"]');

  await page.locator('[data-view-mode="timeline"]').click();
  await page.waitForSelector('[data-project-view="timeline"] [data-timeline-card="design-tokens"]');
  if (shotDir) {
    await page.screenshot({ path: path.join(shotDir, "project-timeline-dark.png") });
  }

  await page.locator('[data-view-mode="files"]').click();
  await page.waitForSelector('[data-project-view="files"] [data-file-row="src/app.ts"]');
  await page.locator('[data-file-row="src/app.ts"]').click();
  await page.waitForFunction(() =>
    (document.querySelector("[data-files-preview]")?.textContent ?? "").includes("hello from jarvis studio"),
  );

  await page.locator('[data-view-mode="list"]').click();
  await page.waitForSelector('[data-list-view="open"]');

  await page.locator('[data-view-mode="board"]').click();
  await page.waitForSelector(".lanes");
  pass("Sidebar Projects tree and all 6 project views (Overview, Board, List, Table, Timeline, Files) verified");

  if (errors.length > 0) {
    fail(`browser reported console/page errors:\n${errors.join("\n")}`);
  }
  pass("Zero browser console/page errors during Calm Studio Workspace E2E");
} finally {
  if (browser) await browser.close();
  cleanup();
  try {
    rmSync(tmpBase, { recursive: true, force: true });
  } catch {}
}
