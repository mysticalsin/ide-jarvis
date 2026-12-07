// Global search across the board and the event log.
// Criteria named below are checked against a live daemon and the board page.
// Live results must not be labeled MOCK.

import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const jarvisLog = [
  '{"id":"s1","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"idea_captured","title":"Fix login form"}}',
  '{"id":"s2","seq":2,"ts_ms":2,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"spec_approved","spec_ref":"openspec/changes/login","size":"s"}}',
  '{"id":"s3","seq":3,"ts_ms":3,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"task_ready"}}',
  '{"id":"s4","seq":4,"ts_ms":4,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"agent_started","family":"anthropic","workspace":{"kind":"worktree","path":"/tmp/wt"},"branch":"jarvis/login-card"}}',
  '{"id":"s5","seq":5,"ts_ms":5,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"agent_needs_input","reason":"token only on the prompt"}}',
  '{"id":"s6","seq":6,"ts_ms":6,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"gate_result","gate":"hidden","passed":true,"evidence":"evidence-token-zz9"}}',
  '{"id":"u1","seq":1,"ts_ms":7,"org_id":"amaris","project_id":"jarvis","card_id":"unrelated-card","agent_id":"devon","kind":{"type":"idea_captured","title":"Unrelated notes"}}',
].join("\n");

const otherLog =
  '{"id":"o1","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"other","card_id":"foreign-card","agent_id":"devon","kind":{"type":"idea_captured","title":"Foreign card zeta"}}\n';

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

function run(command, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: repoRoot });
    let stderr = "";
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${command} ${args.join(" ")} exited ${code}\n${stderr}`));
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

async function eventCount(apiPort) {
  const response = await fetch(
    `http://127.0.0.1:${apiPort}/v1/cards/login-card/inspector?project_id=jarvis`,
  );
  if (!response.ok) fail(`inspector failed: ${response.status}`);
  const body = await response.json();
  return Array.isArray(body.events) ? body.events.length : 0;
}

await run("cargo", ["build", "-p", "jarvisd"]);
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));

const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-search-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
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

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: jarvisLog,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  const other = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/other/import`, {
    method: "POST",
    body: otherLog,
  });
  if (!other.ok) fail(`other import failed: ${other.status} ${await other.text()}`);
  const before = await eventCount(apiPort);

  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk("http://127.0.0.1:4173/board"), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(
    `http://127.0.0.1:4173/board?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector('[data-card-id="login-card"]');
  await page.waitForSelector('[data-card-id="unrelated-card"]');

  await page.keyboard.press("Control+Shift+K");
  const focused = await page.evaluate(
    () => document.activeElement?.hasAttribute("data-global-search-input") === true,
  );
  if (!focused) fail("Ctrl+Shift+K should focus the board and event search");

  const input = page.locator("[data-global-search-input]");
  await input.fill("Fix login form");
  await page.waitForSelector('[data-search-source="board"][data-search-card="login-card"][data-search-lane="needs_you"]');
  await page.waitForSelector('[data-search-source="event"][data-search-event="s1"]');
  const live = await page.locator("[data-search-results]").getAttribute("data-search-live");
  if (live !== "yes") fail(`search results should be live, got ${live}`);
  const panel = (await page.locator("[data-global-search]").innerText()) ?? "";
  if (panel.includes("MOCK")) fail("live search results must not be labeled MOCK");
  const loginMatch = await page.locator('[data-card-id="login-card"]').getAttribute("data-search-match");
  const otherMatch = await page.locator('[data-card-id="unrelated-card"]').getAttribute("data-search-match");
  if (loginMatch !== "yes" || otherMatch !== "no") {
    fail(`search match login=${loginMatch} unrelated=${otherMatch}`);
  }
  await page.locator('[data-search-source="board"][data-search-card="login-card"]').click();
  const selected = await page.locator('[data-card-id="login-card"]').getAttribute("data-selected");
  if (selected !== "yes") fail(`choosing a board hit should select the card, got ${selected}`);
  console.log("one query returns a board hit and an event hit; choosing the board hit selects the card");

  await input.fill("Needs you");
  await page.waitForSelector('[data-search-results][data-search-query="Needs you"]');
  await page.waitForSelector('[data-search-source="board"][data-search-card="login-card"][data-search-lane="needs_you"]');
  const eventHits = await page.locator('[data-search-source="event"]').count();
  if (eventHits !== 0) fail(`lane label should not invent event hits, got ${eventHits}`);
  console.log("lane label Needs you is a board hit");

  await input.fill("evidence-token-zz9");
  await page.waitForSelector('[data-search-results][data-search-query="evidence-token-zz9"]');
  await page.waitForSelector('[data-search-source="event"][data-search-event="s6"]');
  const boardHits = await page.locator('[data-search-source="board"]').count();
  if (boardHits !== 0) fail(`event-only text should not be a board hit, got ${boardHits}`);
  console.log("event field absent from the card is an event hit");

  await input.fill("   ");
  await page.waitForTimeout(300);
  if ((await page.locator("[data-search-hit]").count()) !== 0) fail("a blank query should return no hits");
  console.log("blank query returns no hits");

  await input.fill("Foreign card zeta");
  await page.waitForSelector('[data-search-results][data-search-query="Foreign card zeta"]');
  if ((await page.locator("[data-search-hit]").count()) !== 0) {
    fail("project filter should omit other projects");
  }
  await page.locator("[data-search-all-projects]").check();
  await page.waitForSelector('[data-search-card="foreign-card"][data-search-project="other"]');
  const scope = await page.locator("[data-global-search]").getAttribute("data-search-scope");
  if (scope !== "all") fail(`all-projects scope should be all, got ${scope}`);
  console.log("project filter omits other projects; clearing it includes them");

  const after = await eventCount(apiPort);
  if (after !== before) fail(`search appended events: before ${before} after ${after}`);
  console.log("search does not append events");

  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
