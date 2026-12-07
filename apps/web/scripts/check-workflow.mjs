/**
 * Stage 2: a QA failure on the factory page returns the build node.
 * Tokens and cost render as MOCK. Node state comes from the event log.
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
const criterion =
  "QA failure follows the return edge to the build node, and tokens and cost are labeled MOCK";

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

function event(seq, kind) {
  return JSON.stringify({
    id: `e${seq}`,
    seq,
    ts_ms: seq,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "ticket",
    kind,
  });
}

const log = [
  event(1, { type: "idea_captured", title: "Ticket" }),
  event(2, {
    type: "spec_approved",
    spec_ref: "openspec/changes/ticket/proposal.md",
    size: "m",
  }),
  event(3, { type: "task_ready" }),
  event(4, {
    type: "agent_started",
    family: "anthropic",
    workspace: { kind: "worktree", path: "/tmp/ticket" },
    branch: "jarvis/ticket-fix",
  }),
  event(5, { type: "agent_finished" }),
  event(6, {
    type: "gate_result",
    gate: "check",
    passed: true,
    evidence: "evidence/check.log",
  }),
  event(7, {
    type: "review_verdict",
    family: "open_ai",
    passed: true,
    head_sha: "abc",
  }),
  event(8, { type: "qa_result", passed: false, evidence: "qa/fail" }),
].join("\n");

const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-workflow-ui-"));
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
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"], {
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
    body: log,
  });
  if (!imported.ok) fail(await imported.text());
  const importedBody = await imported.json();
  if (importedBody.rejections !== 0) fail(JSON.stringify(importedBody));
  await waitForOk(`http://127.0.0.1:${webPort}/factory`);
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  await page.goto(
    `http://127.0.0.1:${webPort}/factory?project=jarvis&card=ticket&now=100&daemon=${encodeURIComponent(`http://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector('[data-node-id="build"][data-state="waiting"]');
  const source = await page.locator("[data-source]").getAttribute("data-source");
  if (source !== "event-log") fail(`source ${source}`);
  const returned = await page.locator("[data-returned-to]").getAttribute("data-returned-to");
  if (returned !== "build") fail(`returned ${returned}`);
  const qa = await page.locator('[data-node-id="qa"]').getAttribute("data-state");
  if (qa !== "failed") fail(`qa ${qa}`);
  const intake = await page.locator('[data-node-id="intake"]').getAttribute("data-state");
  if (intake !== "passed") fail(`intake ${intake}`);
  const detail = await page.locator('[data-node-id="build"]').getAttribute("data-detail");
  if (detail !== "returned from qa") fail(`detail ${detail}`);
  const tokens = await page.locator('[data-node-id="build"] [data-measure="tokens"]').innerText();
  if (!tokens.includes("MOCK")) fail(tokens);
  const cost = await page.locator('[data-node-id="build"] [data-measure="cost"]').innerText();
  if (!cost.includes("MOCK")) fail(cost);
  const elapsed = await page.locator('[data-node-id="build"]').getAttribute("data-elapsed");
  if (elapsed !== "92") fail(`elapsed ${elapsed}`);
  console.log(`PASS: ${criterion}`);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
