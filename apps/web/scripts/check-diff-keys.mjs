import { execFileSync, spawn, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/board/diffKeys.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) {
  process.exit(unit.status ?? 1);
}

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

async function focusedHunk(page) {
  return page.locator("[data-hunk-review]").getAttribute("data-focused-hunk");
}

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-diff-keys-"));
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
mkdirSync(path.join(repo, "src"), { recursive: true });
const lines = Array.from({ length: 40 }, (_, index) => `line ${index + 1}`);
writeFileSync(path.join(repo, "README"), "base\n");
writeFileSync(path.join(repo, "src/a.ts"), `${lines.join("\n")}\n`);
await run("git", ["add", "README", "src/a.ts"], repo);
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
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const seed = [
    ev("l1", 1, "live", { type: "idea_captured", title: "Live diff keys" }),
    ev("l2", 2, "live", { type: "spec_approved", spec_ref: "openspec/changes/live", size: "s" }),
    ev("l3", 3, "live", { type: "task_ready" }),
    ev("q1", 1, "quiet", { type: "idea_captured", title: "Quiet diff keys" }),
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
  const edited = lines.slice();
  edited[0] = "line 1 changed";
  edited[30] = "line 31 changed";
  writeFileSync(path.join(livePath, "src/a.ts"), `${edited.join("\n")}\n`);
  writeFileSync(path.join(livePath, "src/b.ts"), "export const b = 2;\n");

  const quietPath = path.join(data, "worktrees", "R", "quiet");
  mkdirSync(path.dirname(quietPath), { recursive: true });
  await run("git", ["worktree", "add", "-b", "jarvis/quiet-keys", quietPath, "HEAD"], repo);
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
        branch: "jarvis/quiet-keys",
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
  await page.waitForSelector('[data-hunk="src/a.ts#1"]');
  await page.waitForSelector('[data-hunk="src/a.ts#2"]');
  await page.waitForSelector('[data-file="src/b.ts"]');
  const legend = await page.locator("[data-diff-keys]").textContent();
  if (!legend?.includes("hunk") || !legend.includes("accept") || !legend.includes("comment")) {
    fail(`shortcut legend ${legend}`);
  }
  await page.locator("[data-hunk-review]").focus();
  await page.waitForFunction(
    () => document.querySelector("[data-hunk-review]")?.getAttribute("data-focused-hunk") === "src/a.ts#1",
  );

  await page.keyboard.press("j");
  if ((await focusedHunk(page)) !== "src/a.ts#2") fail(`j and ArrowDown move focus to the next hunk across files: j landed on ${await focusedHunk(page)}`);
  await page.keyboard.press("ArrowDown");
  if ((await focusedHunk(page)) !== "src/b.ts#1") {
    fail(`j and ArrowDown move focus to the next hunk across files: ArrowDown landed on ${await focusedHunk(page)}`);
  }
  await page.keyboard.press("ArrowUp");
  if ((await focusedHunk(page)) !== "src/a.ts#2") fail(`k and ArrowUp move focus to the previous hunk and stop on the first: ArrowUp landed on ${await focusedHunk(page)}`);
  await page.keyboard.press("k");
  if ((await focusedHunk(page)) !== "src/a.ts#1") fail(`k and ArrowUp move focus to the previous hunk and stop on the first: k landed on ${await focusedHunk(page)}`);
  await page.keyboard.press("k");
  if ((await focusedHunk(page)) !== "src/a.ts#1") fail(`k and ArrowUp move focus to the previous hunk and stop on the first: extra k landed on ${await focusedHunk(page)}`);

  await page.keyboard.press("]");
  if ((await focusedHunk(page)) !== "src/b.ts#1") fail(`] moves focus to the first hunk of the next file and stays on the last file: ] landed on ${await focusedHunk(page)}`);
  const fileFocus = await page.locator('[data-file="src/b.ts"]').getAttribute("data-file-focus");
  if (fileFocus !== "true") fail(`] moves focus to the first hunk of the next file and stays on the last file: file focus ${fileFocus}`);
  await page.keyboard.press("]");
  if ((await focusedHunk(page)) !== "src/b.ts#1") fail(`] moves focus to the first hunk of the next file and stays on the last file: extra ] landed on ${await focusedHunk(page)}`);

  await page.keyboard.press("[");
  if ((await focusedHunk(page)) !== "src/a.ts#1") fail(`[ moves focus to the first hunk of the previous file and stays on the first file: [ landed on ${await focusedHunk(page)}`);
  await page.keyboard.press("j");
  await page.keyboard.press("[");
  if ((await focusedHunk(page)) !== "src/a.ts#2") {
    fail(`[ moves focus to the first hunk of the previous file and stays on the first file: extra [ landed on ${await focusedHunk(page)}`);
  }
  await page.keyboard.press("k");

  await page.keyboard.press("a");
  await page.waitForSelector('[data-decision-label="src/a.ts#1"]');
  const accepted = await page.locator('[data-decision-label="src/a.ts#1"]').textContent();
  if (!accepted?.includes("accept")) fail(`a r and c map to accept reject and comment when the comment field is not focused: accept ${accepted}`);
  await page.keyboard.press("j");
  await page.keyboard.press("r");
  await page.waitForFunction(
    () => document.querySelector('[data-hunk="src/a.ts#2"]')?.getAttribute("data-decision") === "reject",
  );

  await page.keyboard.press("]");
  await page.keyboard.press("c");
  await page.waitForSelector('[data-comment-text="src/b.ts#1"]');
  await page.locator('[data-comment-text="src/b.ts#1"]').fill("keep the export jk");
  if ((await focusedHunk(page)) !== "src/b.ts#1") {
    fail(`keys do nothing while a comment is being typed: focus moved to ${await focusedHunk(page)}`);
  }
  await page.locator('[data-send-comment="src/b.ts#1"]').click();
  await page.waitForSelector('[data-hunk-sent="src/b.ts#1"]');
  const mockOnLive = await page.locator('[data-hunk-mock="src/b.ts#1"]').count();
  if (mockOnLive !== 0) fail("live comment was labeled MOCK");

  await page.locator('[data-card-id="quiet"]').click();
  await page.locator('[data-tab="diff"]').click();
  await page.waitForSelector('[data-hunk="README#1"]');
  await page.locator("[data-hunk-review]").focus();
  await page.keyboard.press("c");
  await page.locator('[data-comment-text="README#1"]').fill("note for later");
  await page.locator('[data-send-comment="README#1"]').click();
  await page.waitForSelector('[data-mock="agent"]');
  const mock = await page.locator('[data-mock="agent"]').textContent();
  if (!mock?.includes("MOCK")) fail(`quiet handoff ${mock}`);

  await browser.close();
  console.log(
    "multi-file diff keyboard navigation moves between hunks and files and accepts, rejects, and comments the focused hunk",
  );
} finally {
  daemon.kill();
  web.kill();
}
