// Acceptance: the card inspector PR tab is a read-only diff review.
// - MOCK is on screen and Accept, Reject, and Comment stay disabled
// - a card with no workspace shows "no workspace yet"
// - a workspace with no pull request shows "no pull request" and does not invent a url
// - a recorded pull request lists the local git diff and clicking the MOCK actions posts nothing
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const PR_URL = "https://github.com/acme/sandbox/pull/7";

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

function run(command, args, cwd) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd });
    let stderr = "";
    let stdout = "";
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.stdout?.on("data", (chunk) => {
      stdout += chunk;
    });
    child.on("close", (code) => {
      if (code === 0) resolve(stdout.trim());
      else reject(new Error(`${command} ${args.join(" ")} exited ${code}\n${stderr}`));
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
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function ev(id, seq, card, kind) {
  return {
    id,
    seq,
    ts_ms: seq,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: card,
    kind,
  };
}

function recordWorkspace(data, card, slug, worktree, branch, base, repo) {
  const dir = path.join(data, "records", "R");
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    path.join(dir, `${card}.json`),
    `${JSON.stringify(
      {
        id: `R/${card}`,
        card_id: card,
        repo_id: "R",
        slug,
        path: worktree,
        branch,
        base_commit: base,
        repo_path: repo,
        state: "running",
      },
      null,
      2,
    )}\n`,
  );
}

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-pr-review-"));
const repo = path.join(root, "repo");
const data = path.join(root, "data");
await run("git", ["init", "-b", "main", repo], root);
await run("git", ["config", "user.email", "jarvis@example.com"], repo);
await run("git", ["config", "user.name", "Jarvis"], repo);
writeFileSync(path.join(repo, "README"), "base\n");
await run("git", ["add", "README"], repo);
await run("git", ["commit", "-m", "base"], repo);
const base = await run("git", ["rev-parse", "HEAD"], repo);

const liveTree = path.join(data, "worktrees", "R", "live");
const quietTree = path.join(data, "worktrees", "R", "quiet");
await run("git", ["worktree", "add", "-b", "jarvis/live-review", liveTree, base], repo);
await run("git", ["worktree", "add", "-b", "jarvis/quiet-review", quietTree, base], repo);
writeFileSync(path.join(liveTree, "notes.txt"), "review me\n");
writeFileSync(path.join(quietTree, "secret-change.txt"), "do not show\n");
recordWorkspace(data, "live", "review", liveTree, "jarvis/live-review", base, repo);
recordWorkspace(data, "quiet", "review", quietTree, "jarvis/quiet-review", base, repo);

await run("cargo", ["build", "-q", "-p", "jarvisd"], repoRoot);
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));
const apiPort = await freePort();
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", data], {
  stdio: "ignore",
});
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const seed = [
    ev("p1", 1, "plain", { type: "idea_captured", title: "No workspace" }),
    ev("q1", 1, "quiet", { type: "idea_captured", title: "No pull request" }),
    ev("q2", 2, "quiet", { type: "spec_approved", spec_ref: "specs/quiet.md", size: "s" }),
    ev("q3", 3, "quiet", { type: "task_ready" }),
    ev("q4", 4, "quiet", {
      type: "agent_started",
      family: "anthropic",
      workspace: { kind: "worktree", path: quietTree },
      branch: "jarvis/quiet-review",
    }),
    ev("l1", 1, "live", { type: "idea_captured", title: "Pull request" }),
    ev("l2", 2, "live", { type: "spec_approved", spec_ref: "specs/live.md", size: "s" }),
    ev("l3", 3, "live", { type: "task_ready" }),
    ev("l4", 4, "live", {
      type: "agent_started",
      family: "anthropic",
      workspace: { kind: "worktree", path: liveTree },
      branch: "jarvis/live-review",
    }),
    ev("l5", 5, "live", { type: "pr_opened", number: 7, url: PR_URL }),
  ];
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: `${seed.map((row) => JSON.stringify(row)).join("\n")}\n`,
  });
  if (!imported.ok) fail(await imported.text());
  const outcome = await imported.json();
  if (outcome.rejections !== 0) fail(`import rejections ${JSON.stringify(outcome)}`);

  await waitForOk("http://127.0.0.1:4173/");
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const openCard = async (id) => {
    const card = page.locator(`[data-card-id="${id}"]`);
    await card.evaluate((element) => {
      element.scrollIntoView({ block: "center", inline: "center" });
      element.click();
    });
    await page.waitForSelector(`[data-inspector="${id}"]`);
  };
  const posts = [];
  page.on("request", (request) => {
    if (request.method() === "POST") posts.push(request.url());
  });
  await page.goto(
    `http://127.0.0.1:4173/board?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );

  await openCard("plain");
  await page.locator('[data-tab="pr"]').click();
  await page.waitForSelector('[data-mock-label="MOCK"]');
  const plainEmpty = await page.locator('[data-empty="pr-review"]').textContent();
  if (plainEmpty !== "no workspace yet") fail(`no workspace empty state ${plainEmpty}`);
  if ((await page.locator("[data-pr-url]").count()) !== 0) fail("plain card invented a pull request url");

  await openCard("quiet");
  await page.locator('[data-tab="pr"]').click();
  await page.waitForSelector('[data-empty="pr-review"]');
  const quietEmpty = await page.locator('[data-empty="pr-review"]').textContent();
  if (quietEmpty !== "no pull request") fail(`no pull request empty state ${quietEmpty}`);
  const quietText = await page.locator("[data-pr-review]").innerText();
  if (quietText.includes("do not show") || quietText.includes("github.com")) {
    fail(`quiet card invented a review: ${quietText}`);
  }

  const before = await fetch(
    `http://127.0.0.1:${apiPort}/v1/cards/live/inspector?project_id=jarvis`,
  ).then((response) => response.json());
  await openCard("live");
  await page.locator('[data-tab="pr"]').click();
  await page.waitForSelector('[data-diff-file="notes.txt"]');
  const liveText = await page.locator("[data-pr-review]").innerText();
  if (!liveText.includes("MOCK")) fail(`missing MOCK label: ${liveText}`);
  if (!liveText.includes("review me")) fail(`missing git diff line: ${liveText}`);
  if (!liveText.includes("Local git diff")) fail(`missing git source note: ${liveText}`);
  const href = await page.locator("[data-pr-url]").getAttribute("href");
  if (href !== PR_URL) fail(`pull request url ${href}`);
  for (const action of ["accept", "reject", "comment"]) {
    const button = page.locator(`[data-action="${action}"]`);
    if ((await button.getAttribute("data-mock")) !== "true") fail(`${action} is not labeled MOCK`);
    if (!(await button.isDisabled())) fail(`${action} is enabled`);
    await button.evaluate((element) => {
      element.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });
  }
  const posted = posts.filter((url) => url.includes("/v1/events") || url.includes("/pr-review"));
  if (posted.length !== 0) fail(`MOCK actions posted ${posted.join(", ")}`);
  const after = await fetch(
    `http://127.0.0.1:${apiPort}/v1/cards/live/inspector?project_id=jarvis`,
  ).then((response) => response.json());
  if (after.events.length !== before.events.length) {
    fail(`review wrote events ${before.events.length} -> ${after.events.length}`);
  }

  await browser.close();
  console.log("pr review pane is read-only, labeled MOCK, and shows the local git diff");
} finally {
  daemon.kill();
  web.kill();
}
