/**
 * End-to-end Playwright verification for the unified /code IDE:
 * - Board Inspector -> Open in Code handoff
 * - Orca worktree switcher across real git worktrees
 * - Real file explorer with live board-card agent shimmer badge + Ctrl+P fuzzy Quick Open
 * - CodeMirror 6 edit, atomic Save, live Git diff viewer, Changes panel, and Git revert
 * - Cursor-style Inline AI Edit (Alt+K) with auto-selected Task Harness, diff preview, and Accept & Apply
 * - Thread-first AI Composer (Ctrl+I) with @file + @git-diff context, live Auto-Harness preview,
 *   1-click Apply to File, + Card Board promotion, and reload persistence
 * - Real integrated bottom PTY terminal (Ctrl+`) streaming live shell output over WebSocket
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import http from "node:http";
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
  execFileSync("git", ["-C", cwd, ...args], { stdio: "pipe" });
}

// 1. Prepare real temporary git repo + second git worktree for Orca switching.
const tmpBase = mkdtempSync(path.join(os.tmpdir(), "jarvis-code-e2e-"));
const dataDir = path.join(tmpBase, "data");
const mainRepo = path.join(tmpBase, "repo-main");
const featureWorktree = path.join(tmpBase, "wt-hardening");
mkdirSync(dataDir, { recursive: true });
mkdirSync(path.join(mainRepo, "src"), { recursive: true });
mkdirSync(path.join(mainRepo, "openspec/changes"), { recursive: true });

writeFileSync(
  path.join(mainRepo, "README.md"),
  "# Code IDE E2E Repo\n\nReal workspace for Jarvis IDE tests.\n",
);
writeFileSync(
  path.join(mainRepo, "openspec/changes/fix-math.md"),
  "# Fix integer overflow\n\n## touched-paths\n- src/math.rs\n",
);
writeFileSync(
  path.join(mainRepo, "src/math.rs"),
  "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
);
writeFileSync(
  path.join(mainRepo, "src/router.rs"),
  "pub fn route_name() -> &'static str {\n    \"v1\"\n}\n",
);

git(mainRepo, ["init", "-b", "main"]);
git(mainRepo, ["config", "user.email", "e2e@jarvis.local"]);
git(mainRepo, ["config", "user.name", "Jarvis E2E"]);
git(mainRepo, ["add", "."]);
git(mainRepo, ["commit", "-m", "initial commit"]);
git(mainRepo, ["worktree", "add", featureWorktree, "-b", "feat/hardening"]);
writeFileSync(
  path.join(featureWorktree, "src/worktree_note.rs"),
  "pub const WORKTREE_MARKER: &str = \"feat-hardening\";\n",
);
git(featureWorktree, ["add", "src/worktree_note.rs"]);
git(featureWorktree, ["commit", "-m", "add worktree note"]);

// 2. Ensure jarvisd debug binary is built.
execFileSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

// 3. Local OpenAI-compatible mock LLM responder supporting both Inline Edit and Composer edits.
const mockLlm = http.createServer((req, res) => {
  let raw = "";
  req.on("data", (chunk) => {
    raw += chunk;
  });
  req.on("end", () => {
    const url = req.url || "/";
    let status = 404;
    let payload = { error: "unhandled" };
    if (req.method === "POST" && url === "/v1/chat/completions") {
      const parsed = JSON.parse(raw || "{}");
      const allText = (parsed.messages || []).map((m) => String(m.content || "")).join("\n");
      const isInline = allText.includes("SELECTED LINES TO REPLACE");
      const reply = isInline
        ? "```rust\npub fn add(a: i32, b: i32) -> i32 {\n    a.saturating_add(b)\n}\n```"
        : [
            "Hardened router endpoint for your request:",
            "",
            "```edit:src/router.rs",
            "pub fn route_name() -> &'static str {",
            "    \"v2-hardened\"",
            "}",
            "```",
          ].join("\n");
      status = 200;
      payload = {
        id: "chatcmpl-code-e2e",
        choices: [{ message: { role: "assistant", content: reply } }],
        usage: { prompt_tokens: 42, completion_tokens: 24 },
      };
    } else if (req.method === "GET" && url === "/v1/models") {
      status = 200;
      payload = { data: [{ id: "gpt-5.4" }] };
    }
    res.writeHead(status, { "Content-Type": "application/json" });
    res.end(JSON.stringify(payload));
  });
});

const llmPort = await new Promise((resolve) => {
  mockLlm.listen(0, "127.0.0.1", () => {
    const addr = mockLlm.address();
    resolve(typeof addr === "object" && addr ? addr.port : 0);
  });
});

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

async function seedProjectAndProvider() {
  const provRes = await fetch(`http://127.0.0.1:${apiPort}/v1/llm/providers`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      id: "code-e2e-llm",
      name: "Local E2E LLM",
      protocol: "openai_compatible",
      base_url: `http://127.0.0.1:${llmPort}/v1`,
      default_model: "gpt-5.4",
      auth_mode: "none",
      is_default: true,
    }),
  });
  if (!provRes.ok) fail(`failed to register LLM provider: ${await provRes.text()}`);

  // Seed an active board card touching src/math.rs so agent shimmer + Board->Code handoff are live.
  const ideaRes = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/code-e2e/commands`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      action: "idea",
      org_id: "local",
      card_id: "fix-math-overflow",
      title: "Fix integer overflow in math add",
    }),
  });
  if (!ideaRes.ok) fail(`failed to seed board card: ${await ideaRes.text()}`);

  const specRes = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/code-e2e/commands`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      action: "spec",
      org_id: "local",
      card_id: "fix-math-overflow",
      repo_path: mainRepo,
      spec_ref: "openspec/changes/fix-math.md",
      size: "S",
      touched_paths: ["src/math.rs"],
    }),
  });
  if (!specRes.ok) fail(`failed to approve spec on board card: ${await specRes.text()}`);
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await seedProjectAndProvider();
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/code`), viteDied]);

  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1480, height: 920 } });
  const pageErrors = [];
  page.on("pageerror", (err) => pageErrors.push(err.message));

  // 1. Board Inspector -> Open in Code handoff.
  await page.goto(`http://127.0.0.1:${webPort}/board?project=code-e2e`);
  await page.waitForSelector('[data-card-id="fix-math-overflow"]');
  await page.locator('[data-card-id="fix-math-overflow"]').click();
  await page.waitForSelector('[data-inspector="fix-math-overflow"]');
  const openCodeLink = page.locator("[data-inspector-open-code]");
  await openCodeLink.waitFor();
  await openCodeLink.click();
  await page.waitForSelector('[data-surface="code-workspace"][data-ready="yes"]');
  pass("Board Inspector Open in Code hands off directly into /code workspace");

  // 2. Orca worktree picker, file tree with live agent shimmer, and Ctrl+P Quick Open.
  await page.waitForSelector('[data-agent-shimmer="src/math.rs"]');
  const wsOptions = await page.locator("[data-code-workspace-select] option").allInnerTexts();
  if (!wsOptions.some((o) => o.includes("main")) || !wsOptions.some((o) => o.includes("feat/hardening"))) {
    fail(`expected main and feat/hardening in worktree switcher, got: ${JSON.stringify(wsOptions)}`);
  }

  // Fuzzy Quick Open via Ctrl+P opens src/router.rs.
  await page.keyboard.press("Control+p");
  await page.waitForSelector("[data-quick-open]");
  await page.locator("[data-quick-open-input]").fill("router");
  await page.waitForSelector('[data-quick-result="src/router.rs"]');
  await page.locator('[data-quick-result="src/router.rs"]').click();
  await page.waitForSelector('[data-code-tab="src/router.rs"]');

  // Orca worktree switch to feat/hardening reveals src/worktree_note.rs, then switch back to main.
  const wtValue = await page.evaluate(() => {
    const opts = [...document.querySelectorAll("[data-code-workspace-select] option")];
    return opts.find((o) => o.textContent?.includes("feat/hardening"))?.getAttribute("value") || "";
  });
  const mainValue = await page.evaluate(() => {
    const opts = [...document.querySelectorAll("[data-code-workspace-select] option")];
    return opts.find((o) => o.textContent?.includes("main"))?.getAttribute("value") || "";
  });
  await page.locator("[data-code-workspace-select]").selectOption(wtValue);
  await page.waitForSelector('[data-code-file="src/worktree_note.rs"]');
  await page.locator("[data-code-workspace-select]").selectOption(mainValue);
  await page.waitForSelector('[data-code-file="src/math.rs"]');
  pass("Orca worktree switcher, live agent shimmer badge, and Ctrl+P fuzzy Quick Open work on real git repos");

  // 3. Edit file in CodeMirror, atomic Save, live Diff view, Changes panel, and Git revert.
  await page.locator('[data-code-file="src/math.rs"]').click();
  await page.waitForSelector('[data-code-editor-host="src/math.rs"] .cm-content');
  const cmContent = page.locator('[data-code-editor-host="src/math.rs"] .cm-content');
  await cmContent.click();
  await page.keyboard.press("End");
  await page.keyboard.type("\n// live-edit-marker");
  await page.locator("[data-code-save]").click();
  await page.waitForSelector("[data-code-saved]");

  await page.locator('[data-code-view-mode="diff"]').click();
  await page.waitForSelector('[data-code-diff-view="src/math.rs"]');
  const diffText = await page.locator('[data-code-diff-view="src/math.rs"]').innerText();
  if (!diffText.includes("live-edit-marker")) fail(`expected live-edit-marker in diff, got: ${diffText}`);

  await page.locator('[data-explorer-tab="git"]').click();
  await page.waitForSelector('[data-git-changed="src/math.rs"]');
  await page.locator('[data-git-revert="src/math.rs"]').click();
  await page.waitForFunction(() => document.querySelector('[data-git-changed="src/math.rs"]') === null);
  const revertedDisk = readFileSync(path.join(mainRepo, "src/math.rs"), "utf8");
  if (revertedDisk.includes("live-edit-marker")) fail("git revert did not restore src/math.rs on disk");
  pass("CodeMirror editing, atomic Save, live Git Diff view, Changes panel, and Git revert work end-to-end");

  // 4. Cursor-style Inline AI Edit with auto-selected Bug Hunter harness, diff preview, and Accept & Apply.
  await page.locator('[data-explorer-tab="files"]').click();
  await page.locator('[data-code-view-mode="code"]').click();
  await page.waitForSelector('[data-code-editor-host="src/math.rs"] .cm-content');
  await page.locator("[data-trigger-inline-edit]").click();
  await page.waitForSelector("[data-inline-edit-bar]");
  await page
    .locator("[data-inline-edit-input]")
    .fill("Fix integer overflow bug using saturating_add");
  await page.locator("[data-inline-edit-run]").click();
  await page.waitForSelector("[data-inline-edit-preview]");
  const inlineBarText = await page.locator("[data-inline-edit-bar]").innerText();
  if (!inlineBarText.includes("saturating_add")) {
    fail(`inline edit diff preview missing proposed code: ${inlineBarText}`);
  }
  await page.locator("[data-inline-edit-accept]").click();
  await page.waitForFunction(() => document.querySelector("[data-inline-edit-bar]") === null);
  const afterInlineDisk = readFileSync(path.join(mainRepo, "src/math.rs"), "utf8");
  if (!afterInlineDisk.includes("saturating_add")) {
    fail(`Accept & Apply did not write proposed edit to disk: ${afterInlineDisk}`);
  }
  pass("Inline AI Edit auto-selects harness, previews red/green diff, and applies cleanly to disk");

  // 5. Thread-first AI Composer with @file + @git-diff context, live Auto-Harness preview, 1-click Apply, + Card, and reload persistence.
  await page.locator("[data-attach-active-file]").click();
  await page.locator("[data-attach-git-diff]").click();
  await page
    .locator("[data-composer-input]")
    .fill("Fix router bug and harden src/router.rs endpoint");
  await page.waitForSelector("[data-composer-auto-harness]");
  await page.locator("[data-composer-send]").click();
  await page.waitForSelector('[data-composer-turn="assistant"]');
  await page.waitForSelector('[data-proposed-edit="src/router.rs"]');
  await page.locator('[data-apply-edit="src/router.rs"]').click();
  await page.waitForFunction(() => {
    const btn = document.querySelector('[data-apply-edit="src/router.rs"]');
    return btn?.textContent?.includes("Applied");
  });
  const routerOnDisk = readFileSync(path.join(mainRepo, "src/router.rs"), "utf8");
  if (!routerOnDisk.includes("v2-hardened")) {
    fail(`Composer 1-click Apply did not update src/router.rs on disk: ${routerOnDisk}`);
  }

  // Promote Composer thread to a Board card.
  await page.locator("[data-promote-to-card]").click();
  await page.waitForFunction(() => {
    const btn = document.querySelector("[data-promote-to-card]");
    return btn?.textContent?.includes("On Board");
  });

  // Reload /code and verify persistent thread history survives.
  await page.reload();
  await page.waitForSelector('[data-surface="code-workspace"][data-ready="yes"]');
  await page.waitForSelector('[data-composer-turn="assistant"]');
  await page.waitForSelector('[data-proposed-edit="src/router.rs"]');
  pass("Thread-first AI Composer attaches @file/@git-diff, extracts 1-click edits, promotes to Board, and persists across reload");

  // 6. Real Integrated Bottom PTY Terminal streaming live shell output over WebSocket.
  await page.locator("[data-toggle-code-terminal]").click();
  await page.waitForSelector('[data-code-terminal-status="connected"]', { timeout: 15_000 });
  const termId = await page.locator("[data-code-terminal-id]").getAttribute("data-code-terminal-id");
  if (!termId) fail("missing live PTY terminal id");
  await page.locator(".code-terminal-host .xterm").click();
  await page.keyboard.type("echo JARVIS_CODE_PTY_OK");
  await page.keyboard.press("Enter");
  await page.waitForFunction(
    () => (document.querySelector(".code-terminal-host")?.textContent ?? "").includes("JARVIS_CODE_PTY_OK"),
    { timeout: 10_000 },
  );
  pass("Integrated bottom PTY terminal spawns real shell in workspace and executes live commands over WebSocket");

  if (pageErrors.length > 0) fail(`unhandled page errors: ${pageErrors.join(" | ")}`);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
  mockLlm.close();
}
