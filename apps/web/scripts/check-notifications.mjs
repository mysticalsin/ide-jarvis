// Acceptance: the notification page lists event-log rows, counts unread in
// this browser, and labels the sample path MOCK.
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
  throw new Error(message);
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
    const child = spawn(command, args, { cwd: options.cwd ?? repoRoot, env: options.env, stdio: options.stdio ?? "inherit" });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${command} ${args.join(" ")} exited ${code}`));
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

function line(id, card, project, seq, ts, kind) {
  return JSON.stringify({
    id,
    seq,
    ts_ms: ts,
    org_id: "amaris",
    project_id: project,
    card_id: card,
    kind,
  });
}

function started(id, card, project, seq, ts) {
  return line(id, card, project, seq, ts, {
    type: "agent_started",
    family: "anthropic",
    workspace: { kind: "worktree", path: "/wt/x" },
    branch: "jarvis/x",
  });
}

execFileSync("bash", [path.join(repoRoot, "scripts/check-no-t3-branding.sh")], { stdio: "inherit" });
execFileSync(process.execPath, ["--experimental-strip-types", path.join(webRoot, "scripts/check-unread-unit.ts")], {
  stdio: "inherit",
});

await run("cargo", ["build", "-p", "jarvisd"]);
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));

const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-notifications-"));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { cwd: repoRoot, env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" }, stdio: "ignore" },
);
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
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

const jarvisLog = [
  line("n-idea", "wait-card", "jarvis", 1, 1, { type: "idea_captured", title: "Quiet idea" }),
  line("n-spec", "wait-card", "jarvis", 2, 2, {
    type: "spec_approved",
    spec_ref: "openspec/changes/wait",
    size: "s",
  }),
  line("n-ready", "wait-card", "jarvis", 3, 3, { type: "task_ready" }),
  started("n-start", "wait-card", "jarvis", 4, 4),
  line("n-needs", "wait-card", "jarvis", 5, 40, {
    type: "agent_needs_input",
    reason: "permission: run docker compose up",
  }),
  line("n-note", "wait-card", "jarvis", 6, 41, { type: "blocked", reason: "no gates configured" }),
  line("n-idea-g", "gate-card", "jarvis", 1, 10, { type: "idea_captured", title: "Quiet idea" }),
  line("n-spec-g", "gate-card", "jarvis", 2, 11, {
    type: "spec_approved",
    spec_ref: "openspec/changes/gate",
    size: "s",
  }),
  line("n-ready-g", "gate-card", "jarvis", 3, 12, { type: "task_ready" }),
  started("n-start-g", "gate-card", "jarvis", 4, 13),
  line("n-gate", "gate-card", "jarvis", 5, 50, {
    type: "gate_result",
    gate: "cargo test",
    passed: false,
    evidence: "exit 1",
  }),
  line("n-ci", "gate-card", "jarvis", 6, 51, { type: "ci_result", passed: true }),
].join("\n");

const otherLog = [
  line("o-idea", "other-card", "other", 1, 1, { type: "idea_captured", title: "Elsewhere" }),
  line("o-spec", "other-card", "other", 2, 2, {
    type: "spec_approved",
    spec_ref: "openspec/changes/other",
    size: "s",
  }),
  line("o-ready", "other-card", "other", 3, 3, { type: "task_ready" }),
  started("o-start", "other-card", "other", 4, 4),
  line("o-needs", "other-card", "other", 5, 9, {
    type: "agent_needs_input",
    reason: "secret other project",
  }),
].join("\n");

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: jarvisLog,
  });
  if (!imported.ok) fail(`import jarvis ${imported.status}`);
  const other = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/other/import`, {
    method: "POST",
    body: otherLog,
  });
  if (!other.ok) fail(`import other ${other.status}`);

  const feedResponse = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/notifications`);
  const feed = await feedResponse.json();
  if (feed.source !== "event_log" || feed.read_state !== "browser") {
    fail(`feed source ${feed.source} read_state ${feed.read_state}`);
  }
  const ids = feed.notifications.map((note) => note.id);
  if (ids.join(",") !== "n-gate,n-needs") fail(`list ids ${ids.join(",")}`);

  await waitForOk("http://127.0.0.1:4173/notifications?project=jarvis");
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto("http://127.0.0.1:4173/notifications?project=jarvis");
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await page.waitForSelector('[data-page="notifications"][data-status="ready"][data-source="event_log"]');

  const needs = page.locator('[data-notification="n-needs"]');
  const gate = page.locator('[data-notification="n-gate"]');
  await needs.waitFor();
  await gate.waitFor();
  if ((await gate.getAttribute("data-event-type")) !== "gate_result") fail("gate row type");
  if ((await gate.getAttribute("data-card")) !== "gate-card") fail("gate row card");
  if (!(await gate.locator(".note-detail").innerText()).includes("cargo test: exit 1")) {
    fail("gate detail");
  }
  if (!(await needs.locator(".note-detail").innerText()).includes("permission: run docker compose up")) {
    fail("needs detail");
  }
  const bodyText = await page.locator("[data-notification-list]").innerText();
  if (bodyText.includes("Quiet idea") || bodyText.includes("secret other project")) {
    fail("routine or other-project text landed in the list");
  }
  if ((await page.locator("[data-notification]").count()) !== 2) fail("list length");
  if ((await page.locator("[data-page-unread]").getAttribute("data-page-unread")) !== "2") {
    fail("unread count is not the list length");
  }
  await page.waitForSelector('[data-rail] [data-unread-count="2"]');
  if ((await page.locator("[data-mock-banner]").count()) !== 0) fail("live page showed MOCK");
  const logBanner = await page.locator("[data-log-banner]").innerText();
  if (!logBanner.includes("this browser") || !logBanner.includes("event log")) {
    fail(`log banner: ${logBanner}`);
  }

  await page.locator('[data-mark-read="n-needs"]').click();
  await page.waitForSelector('[data-page-unread="1"]');
  await page.waitForSelector('[data-rail] [data-unread-count="1"]');
  await page.locator("[data-filter='unread']").click();
  if ((await page.locator("[data-notification]").count()) !== 1) fail("unread filter");
  if ((await page.locator('[data-notification="n-gate"]').count()) !== 1) fail("unread filter dropped the gate");
  await page.locator("[data-mark-all-read]").click();
  await page.waitForSelector('[data-page-unread="0"]');
  await page.waitForSelector("[data-empty]");
  await page.reload();
  await page.waitForSelector('[data-page="notifications"][data-status="ready"]');
  if ((await page.locator("[data-page-unread]").getAttribute("data-page-unread")) !== "0") {
    fail("reload forgot the browser seen set");
  }
  await page.waitForSelector('[data-read="n-gate"]');
  await page.waitForSelector('[data-read="n-needs"]');

  await page.goto("http://127.0.0.1:4173/notifications?project=jarvis&mock=1");
  await page.waitForSelector('[data-page="notifications"][data-source="mock"]');
  const mockBanner = await page.locator("[data-mock-banner]").innerText();
  if (!mockBanner.includes("MOCK")) fail(`mock banner: ${mockBanner}`);
  if ((await page.locator('[data-notification="mock-needs-you"]').count()) !== 1) fail("mock row missing");
  if ((await page.locator('[data-notification="n-needs"]').count()) !== 0) {
    fail("mock page listed an event-log row");
  }
  const pageText = await page.locator("body").innerText();
  const banned = [
    ["T", "3 Code"],
    ["t", "3code"],
    ["T", "3's"],
    ["T", "3 logo"],
  ]
    .map((parts) => parts.join(""))
    .some((needle) => pageText.includes(needle));
  if (banned) fail("upstream editor branding on the notification page");

  await browser.close();
  console.log("notification center: event-log list, browser unread, MOCK sample labeled");
} catch (error) {
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exitCode = 1;
} finally {
  daemon.kill();
  web.kill();
}

if (process.exitCode) process.exit(process.exitCode);
