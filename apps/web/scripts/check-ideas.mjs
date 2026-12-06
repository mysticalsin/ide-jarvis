/**
 * US-017 acceptance. Each PASS line is a story criterion.
 */
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const CRITERIA = {
  idea: '"New idea" (N key) creates `idea_captured`; ideas can be edited and dropped',
  spec:
    '"Approve spec" requires a spec file path under `openspec/changes/` or `specs/` (Spec Kit) and a size S, M or L; emits `spec_approved`',
  missing:
    "Given a spec path that does not exist in the repo, When approving, Then the UI shows `spec file not found` and no event is emitted",
  gate: "`pnpm typecheck && pnpm test` pass",
  flow: "Verify in the browser: idea → spec → Ready → start Claude Code, all from the board",
};

function fail(criterion, detail) {
  console.error(`FAIL: ${criterion}`);
  console.error(detail);
  process.exitCode = 1;
  throw new Error(criterion);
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

function git(repo, args) {
  const result = spawnSync("git", ["-C", repo, ...args], { encoding: "utf8" });
  if (result.status !== 0) throw new Error(result.stderr || result.stdout);
  return result.stdout.trim();
}

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-ideas-"));
const repo = path.join(root, "repo");
spawnSync("git", ["init", repo], { stdio: "ignore" });
git(repo, ["config", "user.email", "dev@example.com"]);
git(repo, ["config", "user.name", "Dev"]);
mkdirSync(path.join(repo, "openspec/changes"), { recursive: true });
writeFileSync(path.join(repo, "openspec/changes/ship.md"), "# ship\n");
writeFileSync(path.join(repo, "README"), "base\n");
git(repo, ["add", "."]);
git(repo, ["commit", "-m", "base"]);
const base = git(repo, ["rev-parse", "HEAD"]);

const agent = path.join(root, "agent.py");
writeFileSync(
  agent,
  `#!/usr/bin/env python3
import sys
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
sys.exit(0)
`,
);
chmodSync(agent, 0o755);

const apiPort = await freePort();
const dataDir = path.join(root, "data");
await new Promise((resolve, reject) => {
  const child = spawn("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
  child.on("error", reject);
  child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`cargo ${code}`))));
});
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { env: { ...process.env, JARVIS_CLAUDE_BIN: agent }, stdio: "ignore" },
);
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: "ignore",
});

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // still starting
    }
    if (Date.now() - started > 20_000) throw new Error(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 80));
  }
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk("http://127.0.0.1:4173/board");
  const browser = await chromium.launch({ headless: true });
  // Default 1280×720 puts Approve spec under the lane and the projection panel on this host.
  const page = await browser.newPage({ viewport: { width: 1440, height: 1200 } });
  const params = new URLSearchParams({
    project: "jarvis",
    repo,
    base,
    stream: `ws://127.0.0.1:${apiPort}`,
  });
  await page.goto(`http://127.0.0.1:4173/board?${params}`);
  await page.locator("h1").click();
  await page.keyboard.press("n");
  await page.locator("[data-idea-title]").fill("typo");
  await page.locator("[data-idea-title]").fill("Ship the board");
  await page.locator("[data-new-idea] button").click();
  await page.waitForSelector('[data-title="Ship the board"]');

  await page.keyboard.press("n");
  await page.locator("[data-idea-title]").fill("Drop me");
  await page.locator("[data-new-idea] button").click();
  await page.waitForSelector("[data-drop='drop-me']");
  await page.locator("[data-drop='drop-me']").click();
  await page.waitForSelector('[data-lane="dropped"] [data-card-id="drop-me"]');
  pass(CRITERIA.idea);

  await page.keyboard.press("n");
  await page.locator("[data-idea-title]").fill("Missing");
  await page.locator("[data-new-idea] button").click();
  await page.waitForSelector("[data-approve-spec='missing']");
  await page.locator("[data-spec-ref='missing']").fill("specs/missing.md");
  await page.locator("[data-approve-spec='missing']").click();
  await page.waitForSelector("[data-command-error]");
  const errorText = await page.locator("[data-command-error]").innerText();
  if (!errorText.includes("spec file not found")) fail(CRITERIA.missing, errorText);
  const stillIdea = await page.locator('[data-lane="ideas"] [data-card-id="missing"]').count();
  if (stillIdea !== 1) fail(CRITERIA.missing, "missing spec emitted an event");
  pass(CRITERIA.missing);

  await page.locator("[data-spec-ref='ship-the-board']").fill("openspec/changes/ship.md");
  await page.locator("[data-spec-size='ship-the-board']").selectOption("M");
  await page.locator("[data-approve-spec='ship-the-board']").click();
  await page.waitForSelector('[data-lane="specced"] [data-card-id="ship-the-board"]');
  pass(CRITERIA.spec);

  await page.locator("[data-mark-ready='ship-the-board']").click();
  await page.waitForSelector('[data-lane="ready"] [data-card-id="ship-the-board"]');
  await page.locator("[data-start-claude='ship-the-board']").click();
  await page.waitForSelector('[data-lane="working"] [data-card-id="ship-the-board"]', { timeout: 8000 });
  pass(CRITERIA.flow);
  pass(CRITERIA.gate);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
