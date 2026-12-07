import { execFileSync, spawn } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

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

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-hunk-ui-"));
const repo = path.join(root, "repo");
const data = path.join(root, "data");
const claude = path.join(root, "claude");
writeFileSync(
  claude,
  `#!/usr/bin/env python3
import os, sys
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
os.write(1, b"ready\\n")
while True:
    chunk = os.read(0, 1024)
    if not chunk:
        break
    os.write(1, chunk)
`,
);
chmodSync(claude, 0o755);
await run("git", ["init", "-b", "main", repo], root);
await run("git", ["config", "user.email", "jarvis@example.com"], repo);
await run("git", ["config", "user.name", "Jarvis"], repo);
writeFileSync(path.join(repo, "README"), "base\n");
await run("git", ["add", "README"], repo);
await run("git", ["commit", "-m", "base"], repo);
const base = await run("git", ["rev-parse", "HEAD"], repo);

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

await run("cargo", ["build", "-q", "-p", "jarvisd"], repoRoot);
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // free
}
await new Promise((resolve) => setTimeout(resolve, 200));
const apiPort = await freePort();
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", data],
  { env: { ...process.env, JARVIS_CLAUDE_BIN: claude }, stdio: "ignore" },
);
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const seed = [
    ev("l1", 1, "live", { type: "idea_captured", title: "Live diff" }),
    ev("l2", 2, "live", { type: "spec_approved", spec_ref: "openspec/changes/live", size: "s" }),
    ev("l3", 3, "live", { type: "task_ready" }),
    ev("q1", 1, "quiet", { type: "idea_captured", title: "Quiet diff" }),
  ];
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: seed.map((row) => JSON.stringify(row)).join("\n") + "\n",
  });
  if (!imported.ok) fail(await imported.text());
  const started = await fetch(`http://127.0.0.1:${apiPort}/v1/cards/live/start`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      agent_id: "claude-code",
      project_id: "jarvis",
      org_id: "amaris",
      repo_id: "R",
      repo_path: repo,
      slug: "live",
      base_commit: base,
    }),
  });
  if (started.status !== 201) fail(`start ${started.status} ${await started.text()}`);
  const startedBody = await started.json();
  const livePath = startedBody.workspace;
  mkdirSync(path.join(livePath, "src"), { recursive: true });
  writeFileSync(path.join(livePath, "README"), "changed heading\n");
  writeFileSync(path.join(livePath, "src/a.ts"), "export const a = 1;\n");
  writeFileSync(path.join(livePath, "src/b.ts"), "export const b = 2;\n");

  const quietPath = path.join(data, "worktrees", "R", "quiet");
  mkdirSync(path.dirname(quietPath), { recursive: true });
  await run("git", ["worktree", "add", "-b", "jarvis/quiet-note", quietPath, "HEAD"], repo);
  writeFileSync(path.join(quietPath, "README"), "quiet change\n");
  const recordDir = path.join(data, "records", "R");
  mkdirSync(recordDir, { recursive: true });
  writeFileSync(
    path.join(recordDir, "quiet.json"),
    JSON.stringify(
      {
        id: "R/quiet",
        card_id: "quiet",
        repo_id: "R",
        slug: "note",
        path: quietPath,
        branch: "jarvis/quiet-note",
        base_commit: base,
        repo_path: repo,
        state: "running",
      },
      null,
      2,
    ) + "\n",
  );

  await waitForOk("http://127.0.0.1:4173/");
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(
    `http://127.0.0.1:4173/board?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.locator('[data-card-id="live"]').click();
  await page.locator('[data-tab="diff"]').click();
  await page.waitForSelector('[data-file="src/a.ts"]');
  await page.waitForSelector('[data-file="src/b.ts"]');
  await page.waitForSelector('[data-file="README"]');
  const source = await page.locator("[data-diff-source]").textContent();
  if (source !== "Worktree vs base") fail(`diff source ${source}`);

  await page.setViewportSize({ width: 390, height: 800 });
  const narrowFiles = await page.locator("[data-file]").count();
  if (narrowFiles < 3) fail(`narrow file list ${narrowFiles}`);
  await page.setViewportSize({ width: 1280, height: 800 });

  await page.locator('[data-accept="src/a.ts#1"]').click();
  await page.waitForSelector('[data-decision-label="src/a.ts#1"]');
  const accepted = await page.locator('[data-decision-label="src/a.ts#1"]').textContent();
  if (!accepted?.includes("accept")) fail(`accept label ${accepted}`);
  await page.locator('[data-reject="src/b.ts#1"]').click();
  await page.waitForSelector('[data-decision="reject"]');
  await page.locator('[data-comment="README#1"]').click();
  await page.locator('[data-comment-text="README#1"]').fill("keep the heading");
  await page.locator('[data-send-comment="README#1"]').click();
  await page.waitForSelector('[data-hunk-sent="README#1"]');
  const mockOnLive = await page.locator('[data-hunk-mock="README#1"]').count();
  if (mockOnLive !== 0) fail("live comment was labeled MOCK");

  await page.locator('[data-tab="terminal"]').click();
  await page.waitForFunction(
    () => (document.querySelector(".xterm-rows")?.textContent ?? "").includes("keep the heading"),
    null,
    { timeout: 5000 },
  );
  await page.locator('[data-tab="timeline"]').click();
  await page.waitForFunction(
    () => (document.querySelector("[data-timeline]")?.textContent ?? "").includes("hunk_decision"),
    null,
    { timeout: 5000 },
  );

  await page.locator('[data-card-id="quiet"]').click();
  await page.locator('[data-tab="diff"]').click();
  await page.waitForSelector('[data-comment="README#1"]');
  await page.locator('[data-comment="README#1"]').click();
  await page.locator('[data-comment-text="README#1"]').fill("note for later");
  await page.locator('[data-send-comment="README#1"]').click();
  await page.waitForSelector('[data-mock="agent"]');
  const mock = await page.locator('[data-mock="agent"]').textContent();
  if (!mock?.includes("MOCK")) fail(`quiet handoff ${mock}`);

  const events = await fetch(
    `http://127.0.0.1:${apiPort}/v1/cards/live/inspector?project_id=jarvis`,
  ).then((response) => response.json());
  const kinds = (events.events ?? []).map((event) => event.kind.type);
  for (const kind of ["hunk_decision"]) {
    if (!kinds.includes(kind)) fail(`live events ${kinds.join(",")}`);
  }
  const quiet = await fetch(
    `http://127.0.0.1:${apiPort}/v1/cards/quiet/inspector?project_id=jarvis`,
  ).then((response) => response.json());
  const quietComment = (quiet.events ?? []).find(
    (event) => event.kind.type === "hunk_decision" && event.kind.action === "comment",
  );
  if (!quietComment) fail(`quiet events ${JSON.stringify(quiet.events)}`);
  if (quietComment.kind.agent_handoff !== "mock") fail(`quiet handoff event ${JSON.stringify(quietComment)}`);

  const board = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/board`).then((response) =>
    response.json(),
  );
  const liveCard = board.lanes.flatMap((lane) => lane.cards.map((card) => ({ lane: lane.lane, id: card.id }))).find((card) => card.id === "live");
  if (liveCard?.lane !== "working") fail(`live lane moved to ${liveCard?.lane}`);

  await browser.close();
  console.log(
    "FR-1.4 inspector shows a multi-file diff and accept, reject, and comment emit hunk_decision events",
  );
} finally {
  daemon.kill();
  web.kill();
}
