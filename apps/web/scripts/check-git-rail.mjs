/**
 * End-to-end Playwright verification for Phase P2-2 Visual Git Rail:
 * - SVG commit graph + branch ahead/behind indicators + commit history rows
 * - Branch creation & switching in UI
 * - Two-commit Squash updating real git rev-list count and commit message
 * - Rebase onto main after main advances, updating branch parentage cleanly
 * - Worktree creation + stale worktree Prune cleanup
 * - Honest PR / CI status strip without fake green checkmarks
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
      // Starting up.
    }
    if (Date.now() - started > 25_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function git(cwd, args) {
  return execFileSync("git", ["-C", cwd, ...args], { stdio: "pipe", encoding: "utf8" }).trim();
}

// 1. Seed a real git repo with multiple commits and a side branch for graph topology.
const tmpBase = mkdtempSync(path.join(os.tmpdir(), "jarvis-git-rail-e2e-"));
const dataDir = path.join(tmpBase, "data");
const mainRepo = path.join(tmpBase, "repo-main");
mkdirSync(dataDir, { recursive: true });
mkdirSync(path.join(mainRepo, "src"), { recursive: true });

writeFileSync(path.join(mainRepo, "README.md"), "# Git Rail E2E\n");
writeFileSync(path.join(mainRepo, "src/lib.rs"), "pub fn v() -> i32 { 1 }\n");

git(mainRepo, ["init", "-b", "main"]);
git(mainRepo, ["config", "user.email", "rail@jarvis.local"]);
git(mainRepo, ["config", "user.name", "Jarvis Rail"]);
git(mainRepo, ["add", "."]);
git(mainRepo, ["commit", "-m", "root commit"]);

writeFileSync(path.join(mainRepo, "src/lib.rs"), "pub fn v() -> i32 { 2 }\n");
git(mainRepo, ["add", "src/lib.rs"]);
git(mainRepo, ["commit", "-m", "second commit on main"]);

// Side branch with 1 ahead commit so graph renders multiple lanes + ahead/behind badge.
git(mainRepo, ["checkout", "-b", "feat/side-lane", "HEAD~1"]);
writeFileSync(path.join(mainRepo, "src/side.rs"), "pub fn side() -> i32 { 7 }\n");
git(mainRepo, ["add", "src/side.rs"]);
git(mainRepo, ["commit", "-m", "side lane commit"]);
git(mainRepo, ["checkout", "main"]);

execFileSync("cargo", ["build", "--locked", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

const apiPort = await freePort();
const webPort = await freePort();

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  {
    cwd: repoRoot,
    env: { ...process.env, JARVIS_WORKSPACE_ROOT: mainRepo },
    stdio: "ignore",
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
    "--bypass-lock",
  ],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
    stdio: ["ignore", "pipe", "pipe"],
  },
);

let webLog = "";
web.stdout?.on("data", (c) => {
  webLog += c;
});
web.stderr?.on("data", (c) => {
  webLog += c;
});

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/code`), viteDied]);

  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1480, height: 920 } });
  const pageErrors = [];
  page.on("pageerror", (err) => pageErrors.push(err.message));

  await page.goto(`http://127.0.0.1:${webPort}/code?project=git-rail-e2e`);
  await page.waitForSelector('[data-surface="code-workspace"][data-ready="yes"]');

  // Open Git Rail in left explorer
  await page.locator('[data-explorer-tab="git"]').click();
  await page.waitForSelector("[data-git-rail]");
  await page.waitForSelector("[data-git-graph-svg] circle");
  await page.waitForSelector("[data-git-commit]");

  // 1. Verify SVG commit graph + branch ahead/behind indicator + honest PR status
  const commitRowCount = await page.locator("[data-git-commit]").count();
  if (commitRowCount < 3) fail(`expected >= 3 commits in graph, found ${commitRowCount}`);
  const aheadCount = await page.locator("[data-git-branch-ahead], [data-git-branch-behind]").count();
  if (aheadCount < 1) fail("expected ahead/behind pills on diverged branches");

  const prText = await page.locator("[data-git-pr-status]").innerText();
  if (!prText.trim() || /all checks pass/i.test(prText)) {
    fail(`expected honest PR/remote status message, got: ${prText}`);
  }
  pass("Git Rail renders SVG commit graph, ahead/behind pills, commit rows, and honest PR status");

  // 2. Create and switch to `feat/rail-test`, add 2 real commits, and Squash them
  await page.locator("[data-git-branch-create-input]").fill("feat/rail-test");
  await page.locator("[data-git-branch-create-btn]").click();
  await page.waitForSelector('[data-git-branch-switch="feat/rail-test"]');
  if (git(mainRepo, ["branch", "--show-current"]) !== "feat/rail-test") {
    fail("branch create did not switch HEAD to feat/rail-test");
  }

  writeFileSync(path.join(mainRepo, "src/feature_a.rs"), "pub fn a() -> i32 { 10 }\n");
  git(mainRepo, ["add", "src/feature_a.rs"]);
  git(mainRepo, ["commit", "-m", "rail feat part 1"]);

  writeFileSync(path.join(mainRepo, "src/feature_b.rs"), "pub fn b() -> i32 { 20 }\n");
  git(mainRepo, ["add", "src/feature_b.rs"]);
  git(mainRepo, ["commit", "-m", "rail feat part 2"]);

  const beforeSquashCount = Number(git(mainRepo, ["rev-list", "--count", "HEAD"]));
  // Trigger refresh by toggling back or wait for poll / switch tab
  await page.locator("[data-git-squash-toggle]").click();
  await page.waitForSelector("[data-git-squash-form]");
  await page.locator("[data-git-squash-count]").fill("2");
  await page.locator("[data-git-squash-msg]").fill("squash rail commits");
  await page.locator("[data-git-squash-run]").click();
  await page.waitForFunction(() => {
    const fb = document.querySelector("[data-git-rail-feedback]")?.textContent ?? "";
    return fb.toLowerCase().includes("squashed");
  });
  const afterSquashCount = Number(git(mainRepo, ["rev-list", "--count", "HEAD"]));
  const lastSubject = git(mainRepo, ["log", "-1", "--pretty=%s"]);
  if (afterSquashCount !== beforeSquashCount - 1 || lastSubject !== "squash rail commits") {
    fail(`squash failed: count ${beforeSquashCount} -> ${afterSquashCount}, HEAD=${lastSubject}`);
  }
  pass("Branch create/switch and 2-commit Squash update git history & graph");

  // 3. Advance `main` by 1 independent commit, then Rebase `feat/rail-test` onto `main`
  await page.locator('[data-git-branch-switch="main"]').click();
  await page.waitForFunction(() => {
    const row = document.querySelector('[data-git-branch="main"]');
    return row?.classList.contains("is-current");
  });
  writeFileSync(path.join(mainRepo, "main_advance.txt"), "main advanced commit\n");
  git(mainRepo, ["add", "main_advance.txt"]);
  git(mainRepo, ["commit", "-m", "advance main"]);

  await page.locator('[data-git-branch-switch="feat/rail-test"]').click();
  await page.waitForFunction(() => {
    const row = document.querySelector('[data-git-branch="feat/rail-test"]');
    return row?.classList.contains("is-current");
  });
  await page.locator("[data-git-rebase-select]").selectOption("main");
  await page.locator("[data-git-rebase-btn]").click();
  await page.waitForFunction(() => {
    const fb = document.querySelector("[data-git-rail-feedback]")?.textContent ?? "";
    return fb.toLowerCase().includes("rebased");
  });
  // Verify main is now an ancestor of feat/rail-test
  git(mainRepo, ["merge-base", "--is-ancestor", "main", "HEAD"]);
  pass("Rebase onto main replays branch cleanly onto updated main");

  // 4. Create a worktree in UI, verify listing & directory, then delete dir & Prune stale entry
  await page.locator("[data-git-worktree-branch]").fill("feat/wt-rail");
  await page.locator("[data-git-worktree-create]").click();
  await page.waitForFunction(() =>
    [...document.querySelectorAll("[data-git-worktree-row]")].some((el) =>
      el.textContent?.includes("feat/wt-rail"),
    ),
  );
  const wtListRaw = git(mainRepo, ["worktree", "list", "--porcelain"]);
  const wtLine = wtListRaw
    .split("\n")
    .find((line) => line.startsWith("worktree ") && line.includes("feat-wt-rail"));
  if (!wtLine) fail(`worktree not registered in git: ${wtListRaw}`);
  const createdWtPath = wtLine.slice("worktree ".length).trim();

  // Remove the directory on disk to test stale worktree Prune
  rmSync(createdWtPath, { recursive: true, force: true });
  await page.locator("[data-git-worktree-prune]").click();
  await page.waitForFunction(() =>
    ![...document.querySelectorAll("[data-git-worktree-row]")].some((el) =>
      el.textContent?.includes("feat/wt-rail"),
    ),
  );
  const wtListAfterPrune = git(mainRepo, ["worktree", "list", "--porcelain"]);
  if (wtListAfterPrune.includes("feat-wt-rail")) {
    fail(`worktree prune did not clean stale registration: ${wtListAfterPrune}`);
  }
  pass("Worktree create registers new worktree and Prune cleans stale entries");

  if (pageErrors.length > 0) fail(`unhandled page errors: ${pageErrors.join(" | ")}`);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
