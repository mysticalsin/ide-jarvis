// US-019 browser check.
// Verify in the browser: Codex reviews a Claude Code card and it moves to QA.
// Given no agent of another family is registered, Then the button is disabled
// with tooltip `no reviewer from another model family`.

import { spawn, execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync, chmodSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const prompt = "You review one task's diff for Tony's Software Factory. You change nothing.\n";

function fail(message) {
  console.error(message);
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

function run(command, args, options = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: repoRoot, ...options });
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
      // still starting
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function git(repo, args) {
  execFileSync("git", ["-C", repo, ...args], { stdio: "inherit" });
}

function prepare(root) {
  const repo = path.join(root, "repo");
  mkdirSync(repo, { recursive: true });
  writeFileSync(path.join(repo, "README"), "review me\n");
  git(repo, ["init", "-b", "main"]);
  git(repo, ["add", "README"]);
  execFileSync(
    "git",
    ["-C", repo, "-c", "user.email=jarvis@example.com", "-c", "user.name=Jarvis", "commit", "-m", "init"],
    { stdio: "inherit" },
  );
  const factory = path.join(root, "factory");
  mkdirSync(path.join(factory, "agents"), { recursive: true });
  writeFileSync(path.join(factory, "agents", "factory-task-reviewer.md"), prompt);
  const codex = path.join(root, "codex");
  writeFileSync(
    codex,
    `#!/usr/bin/env python3
import sys
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    raise SystemExit(0)
print("VERDICT: PASS")
`,
  );
  chmodSync(codex, 0o755);
  const events = [
    { id: "e1", seq: 1, ts_ms: 1, org_id: "amaris", project_id: "review", card_id: "review-card", kind: { type: "idea_captured", title: "Review me" } },
    { id: "e2", seq: 2, ts_ms: 2, org_id: "amaris", project_id: "review", card_id: "review-card", kind: { type: "spec_approved", spec_ref: "openspec/changes/review", size: "s" } },
    { id: "e3", seq: 3, ts_ms: 3, org_id: "amaris", project_id: "review", card_id: "review-card", kind: { type: "task_ready" } },
    {
      id: "e4",
      seq: 4,
      ts_ms: 4,
      org_id: "amaris",
      project_id: "review",
      card_id: "review-card",
      agent_id: "claude-code",
      kind: {
        type: "agent_started",
        family: "anthropic",
        workspace: { kind: "worktree", path: repo },
        branch: "jarvis/review-card",
      },
    },
    { id: "e5", seq: 5, ts_ms: 5, org_id: "amaris", project_id: "review", card_id: "review-card", agent_id: "claude-code", kind: { type: "agent_finished" } },
  ];
  return { factory, codex, body: `${events.map((event) => JSON.stringify(event)).join("\n")}\n` };
}

async function launch({ root, agents, webPort }) {
  const { factory, codex, body } = prepare(root);
  const apiPort = await freePort();
  const dataDir = path.join(root, "data");
  mkdirSync(dataDir, { recursive: true });
  const env = {
    ...process.env,
    JARVIS_CODEX_BIN: codex,
    JARVIS_FACTORY: factory,
    JARVIS_ORG_TOKENS: "dev=amaris",
  };
  if (agents) env.JARVIS_AGENTS = agents;
  else delete env.JARVIS_AGENTS;
  const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
    cwd: repoRoot,
    env,
    stdio: "ignore",
  });
  const web = spawn(
    process.execPath,
    ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort", "--bypass-lock"],
    {
      cwd: webRoot,
      env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
      stdio: "ignore",
    },
  );
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/review/import`, { method: "POST", body });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  await waitForOk(`http://127.0.0.1:${webPort}/board`);
  return { daemon, web, apiPort };
}

await run("cargo", ["build", "-p", "jarvisd"]);
try {
  execFileSync("fuser", ["-k", "4174/tcp"], { stdio: "ignore" });
} catch {
  // nothing listening
}

const browser = await chromium.launch();
const passRoot = mkdtempSync(path.join(os.tmpdir(), "jarvis-us019-pass-"));
const pass = await launch({ root: passRoot, webPort: 4174 });
try {
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:4174/board?project=review&stream=${encodeURIComponent(`ws://127.0.0.1:${pass.apiPort}`)}`);
  await page.waitForSelector('[data-agents="2"]');
  const button = page.locator('[data-request-review="review-card"]');
  if ((await button.getAttribute("data-review-ready")) !== "yes") {
    fail("Request review should be enabled when Codex is registered beside Claude Code");
  }
  await button.click();
  await page.waitForSelector('[data-lane="qa"] [data-card-id="review-card"]', { timeout: 15000 });
  console.log("Codex reviewed a Claude Code card and it moved to QA");
  await page.close();
} finally {
  pass.daemon.kill();
  pass.web.kill();
}

const noneRoot = mkdtempSync(path.join(os.tmpdir(), "jarvis-us019-none-"));
const none = await launch({ root: noneRoot, agents: "claude-code", webPort: 4175 });
try {
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:4175/board?project=review&stream=${encodeURIComponent(`ws://127.0.0.1:${none.apiPort}`)}`);
  await page.waitForSelector('[data-agents="1"]');
  const button = page.locator('[data-request-review="review-card"]');
  if ((await button.isDisabled()) !== true) fail("button should be disabled");
  const title = await button.getAttribute("title");
  if (title !== "no reviewer from another model family") {
    fail(`tooltip ${title}`);
  }
  console.log("button disabled with tooltip no reviewer from another model family");
  await page.close();
} finally {
  none.daemon.kill();
  none.web.kill();
  await browser.close();
}
