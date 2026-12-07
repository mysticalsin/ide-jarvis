/**
 * End-to-end Playwright verification for Phase P2 Editor & Diff features:
 * - P2-1: Unified / Split DiffView toggle (persisted across reload), syntax tokens,
 *   file tree sidebar, collapsible file sections, per-hunk revert, and /threads diff view.
 * - P2-3: LSP References (Shift+F12) & cross-file Rename Symbol (F2) with fallback & disk verification.
 * - P2-4: Debounced Ghost Text completion, word-by-word Alt+ArrowRight & Tab acceptance,
 *   and Control+i streamed SSE Inline Edit inside editor without toggling Composer.
 * - P2-5: Multi-Cursor (Control+d + cursor count badge), interactive AST Breadcrumbs,
 *   Sticky Scroll header stack, and toggleable syntax-colored Canvas Minimap.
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

// 1. Prepare a real git repo with multi-file uncommitted diffs and long nested scopes.
const tmpBase = mkdtempSync(path.join(os.tmpdir(), "jarvis-diff-split-e2e-"));
const dataDir = path.join(tmpBase, "data");
const mainRepo = path.join(tmpBase, "repo-main");
mkdirSync(dataDir, { recursive: true });
mkdirSync(path.join(mainRepo, "src"), { recursive: true });
mkdirSync(path.join(mainRepo, "openspec/changes"), { recursive: true });

const engineBodyLines = [
  "pub struct Engine {",
  "    pub base: i32,",
  "}",
  "",
  "impl Engine {",
  "    pub fn compute_score(x: i32) -> i32 {",
  "        // hunk-one-alpha",
  "        let score_val = x * 2;",
  "        let doubled = score_val + score_val;",
];
for (let i = 1; i <= 55; i += 1) {
  engineBodyLines.push(`        let _step_${i} = doubled + ${i};`);
}
engineBodyLines.push(
  "        // hunk-two-alpha",
  "        doubled + 1",
  "    }",
  "",
  "    pub fn render_summary(x: i32) -> i32 {",
  "        Engine::compute_score(x)",
  "    }",
  "}",
  "",
);

const initialEngine = engineBodyLines.join("\n");
const initialCaller = [
  "use crate::engine::Engine;",
  "",
  "// caller-hunk-alpha",
  "pub fn run_all() -> i32 {",
  "    Engine::compute_score(10) + Engine::compute_score(20)",
  "}",
  "",
].join("\n");

writeFileSync(path.join(mainRepo, "README.md"), "# P2 Split Diff & Editor E2E\n");
writeFileSync(
  path.join(mainRepo, "openspec/changes/p2-card.md"),
  "# Upgrade compute score\n\n## touched-paths\n- src/engine.rs\n- src/caller.rs\n",
);
writeFileSync(path.join(mainRepo, "src/engine.rs"), initialEngine);
writeFileSync(path.join(mainRepo, "src/caller.rs"), initialCaller);

git(mainRepo, ["init", "-b", "main"]);
git(mainRepo, ["config", "user.email", "p2@jarvis.local"]);
git(mainRepo, ["config", "user.name", "Jarvis P2"]);
git(mainRepo, ["add", "."]);
git(mainRepo, ["commit", "-m", "initial commit"]);

// Add two separated uncommitted hunks in src/engine.rs + one in src/caller.rs.
const modifiedEngine = initialEngine
  .replace("// hunk-one-alpha", "// hunk-one-beta")
  .replace("// hunk-two-alpha", "// hunk-two-beta");
const modifiedCaller = initialCaller.replace("// caller-hunk-alpha", "// caller-hunk-beta");
writeFileSync(path.join(mainRepo, "src/engine.rs"), modifiedEngine);
writeFileSync(path.join(mainRepo, "src/caller.rs"), modifiedCaller);

execFileSync("cargo", ["build", "--locked", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

// 2. Local OpenAI-compatible mock LLM supporting Ghost Text completion and SSE Inline Edit streaming.
const mockLlm = http.createServer((req, res) => {
  let raw = "";
  req.on("data", (chunk) => {
    raw += chunk;
  });
  req.on("end", () => {
    const url = req.url || "/";
    if (req.method === "GET" && url === "/v1/models") {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ data: [{ id: "gpt-5.4" }] }));
      return;
    }
    if (req.method === "POST" && url === "/v1/chat/completions") {
      const parsed = JSON.parse(raw || "{}");
      const allText = (parsed.messages || []).map((m) => String(m.content || "")).join("\n");
      if (allText.includes("<CURSOR>")) {
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(
          JSON.stringify({
            id: "chatcmpl-complete",
            choices: [{ message: { role: "assistant", content: "bonus_points + 7;" } }],
          }),
        );
        return;
      }
      if (allText.includes("SELECTED LINES TO REPLACE") && parsed.stream) {
        res.writeHead(200, {
          "Content-Type": "text/event-stream",
          "Cache-Control": "no-cache",
          Connection: "keep-alive",
        });
        const chunks = [
          "```rust\n",
          "        let hardened = x.saturating_add(42);\n",
          "        hardened\n",
          "```",
        ];
        chunks.forEach((part, idx) => {
          setTimeout(() => {
            res.write(`data: ${JSON.stringify({ choices: [{ delta: { content: part } }] })}\n\n`);
            if (idx === chunks.length - 1) {
              res.write("data: [DONE]\n\n");
              res.end();
            }
          }, idx * 25);
        });
        return;
      }
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          id: "chatcmpl-p2-default",
          choices: [
            {
              message: {
                role: "assistant",
                content: "let hardened = x.saturating_add(42);\nhardened",
              },
            },
          ],
        }),
      );
      return;
    }
    res.writeHead(404, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ error: "unhandled" }));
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
    env: { ...process.env, JARVIS_WORKSPACE_ROOT: mainRepo, JARVIS_LSP_RUST_BIN: "" },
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
      id: "p2-e2e-llm",
      name: "P2 Local LLM",
      protocol: "openai_compatible",
      base_url: `http://127.0.0.1:${llmPort}/v1`,
      default_model: "gpt-5.4",
      auth_mode: "none",
      is_default: true,
    }),
  });
  if (!provRes.ok) fail(`failed to register LLM provider: ${await provRes.text()}`);

  const ideaRes = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/p2-e2e/commands`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      action: "idea",
      org_id: "local",
      card_id: "p2-card",
      title: "Upgrade compute score",
    }),
  });
  if (!ideaRes.ok) fail(`failed to seed board card: ${await ideaRes.text()}`);

  const specRes = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/p2-e2e/commands`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      action: "spec",
      org_id: "local",
      card_id: "p2-card",
      repo_path: mainRepo,
      spec_ref: "openspec/changes/p2-card.md",
      size: "S",
      touched_paths: ["src/engine.rs", "src/caller.rs"],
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

  // ========================================================================
  // P2-1: Unified/Split DiffView, syntax highlighting, file tree, collapse, revert, and /threads diff
  // ========================================================================
  await page.goto(`http://127.0.0.1:${webPort}/code?project=p2-e2e`);
  await page.waitForSelector('[data-surface="code-workspace"][data-ready="yes"]');
  await page.locator('[data-code-file="src/engine.rs"]').click();
  await page.waitForSelector('[data-code-editor-host="src/engine.rs"] .cm-content');

  await page.locator('[data-code-view-mode="diff"]').click();
  await page.waitForSelector('[data-code-diff-view="src/engine.rs"]');
  const tokCount = await page.locator('[data-code-diff-view="src/engine.rs"] [class*="tok-"]').count();
  if (tokCount < 3) fail(`expected syntax tokens inside DiffView, found ${tokCount}`);

  await page.waitForSelector('[data-diff-file-tree]');
  await page.locator('[data-diff-file-toggle="src/engine.rs"]').click();
  const collapsedYes = await page
    .locator('[data-diff-file="src/engine.rs"]')
    .getAttribute("data-collapsed");
  if (collapsedYes !== "yes") fail(`expected file to collapse, got ${collapsedYes}`);
  await page.locator('[data-diff-file-toggle="src/engine.rs"]').click();

  await page.locator('[data-diff-mode-toggle="split"]').click();
  await page.waitForSelector('[data-code-diff-view="src/engine.rs"][data-diff-layout="split"]');
  const splitCells = await page.locator(".diff-split-row").first().locator(".diff-split-cell").count();
  if (splitCells !== 2) fail(`expected 2 split cells per row, got ${splitCells}`);

  // Reload to confirm Split preference persists in localStorage
  await page.reload();
  await page.waitForSelector('[data-surface="code-workspace"][data-ready="yes"]');
  await page.locator('[data-code-file="src/engine.rs"]').click();
  await page.waitForSelector('[data-code-editor-host="src/engine.rs"] .cm-content');
  await page.locator('[data-code-view-mode="diff"]').click();
  await page.waitForSelector('[data-code-diff-view="src/engine.rs"][data-diff-layout="split"]');

  // Per-hunk revert of hunk 0 removes hunk-one-beta on disk while preserving hunk-two-beta
  await page.locator('[data-revert-hunk="0"]').click();
  await page.waitForFunction(() => {
    const el = document.querySelector('[data-code-diff-view="src/engine.rs"]');
    return el && !el.textContent?.includes("hunk-one-beta");
  });
  const afterHunkRevert = readFileSync(path.join(mainRepo, "src/engine.rs"), "utf8");
  if (afterHunkRevert.includes("hunk-one-beta") || !afterHunkRevert.includes("hunk-two-beta")) {
    fail("per-hunk revert did not isolate hunk 0 cleanly on disk");
  }

  // Verify /threads Diff inspector also renders multi-file DiffView + Split toggle
  await page.goto(`http://127.0.0.1:${webPort}/threads?project=p2-e2e`);
  await page.waitForSelector('[data-surface="threads-workspace"][data-ready="yes"]');
  await page.locator('[data-inspector-tab="diff"]').click();
  await page.locator('[data-diff-scope="unstaged"]').click();
  await page.waitForSelector('[data-thr-diff-view][data-diff-layout="split"]');
  await page.waitForSelector('[data-diff-tree-file="src/caller.rs"]');
  pass("P2-1: Unified/Split DiffView persists, highlights tokens, collapses files, and reverts single hunks across /code & /threads");

  // ========================================================================
  // P2-3: LSP References (Shift+F12) & Rename Symbol (F2)
  // ========================================================================
  await page.goto(`http://127.0.0.1:${webPort}/code?project=p2-e2e`);
  await page.waitForSelector('[data-surface="code-workspace"][data-ready="yes"]');
  await page.locator('[data-code-file="src/engine.rs"]').click();
  await page.waitForSelector('[data-code-editor-host="src/engine.rs"] .cm-content');

  // Position cursor onto `compute_score` via Search jump
  await page.locator('[data-explorer-tab="search"]').click();
  await page.locator("[data-code-search-input]").fill("pub fn compute_score");
  await page.locator('[data-search-hit="src/engine.rs"]').first().click();
  await page.waitForTimeout(180);
  await page.keyboard.press("Home");
  for (let i = 0; i < 13; i += 1) {
    await page.keyboard.press("ArrowRight");
  }

  await page.locator("[data-trigger-refs]").click();
  await page.waitForSelector("[data-code-refs-card]");
  const refsText = await page.locator("[data-code-refs-card]").innerText();
  if (!refsText.includes("src/engine.rs") || !refsText.includes("src/caller.rs")) {
    fail(`expected references in src/engine.rs & src/caller.rs, got: ${refsText}`);
  }

  // Trigger Rename (F2 / button) and rename compute_score -> calculate_score across files
  await page.locator("[data-trigger-rename]").click();
  await page.waitForSelector("[data-code-rename-bar]");
  await page.locator("[data-code-rename-input]").fill("calculate_score");
  await page.locator("[data-code-rename-apply]").click();
  await page.waitForFunction(() => document.querySelector("[data-code-rename-bar]") === null);
  const renamedEngine = readFileSync(path.join(mainRepo, "src/engine.rs"), "utf8");
  const renamedCaller = readFileSync(path.join(mainRepo, "src/caller.rs"), "utf8");
  if (
    !renamedEngine.includes("calculate_score") ||
    renamedEngine.includes("compute_score") ||
    !renamedCaller.includes("calculate_score") ||
    renamedCaller.includes("compute_score")
  ) {
    fail("cross-file Rename Symbol did not update both src/engine.rs and src/caller.rs on disk");
  }
  pass("P2-3: LSP References & Rename Symbol resolve occurrences and update all workspace files");

  // ========================================================================
  // P2-4: Debounced Ghost Text + Word Accept (Alt+ArrowRight) + Tab + Ctrl+I SSE Inline Edit
  // ========================================================================
  await page.locator('[data-code-editor-host="src/engine.rs"] .cm-content').click();
  await page.keyboard.press("Control+Home");
  for (let i = 0; i < 6; i += 1) {
    await page.keyboard.press("ArrowDown");
  }
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("let next_val = ");
  // Wait for 650ms debounce to trigger ghost text automatically without Alt+]
  await page.waitForSelector("[data-ghost-text]", { timeout: 6_000 });
  const ghostBefore = await page.locator("[data-ghost-text]").innerText();
  if (!ghostBefore.includes("bonus_points")) {
    fail(`expected debounced ghost text suggestion, got: ${ghostBefore}`);
  }

  // Accept one word with Alt+ArrowRight
  await page.keyboard.press("Alt+ArrowRight");
  await page.waitForFunction(() => {
    const cm = document.querySelector(".cm-content")?.textContent ?? "";
    const ghost = document.querySelector("[data-ghost-text]")?.textContent ?? "";
    return cm.includes("bonus_points") && ghost.includes("7");
  });
  // Accept remaining suffix with Tab
  await page.keyboard.press("Tab");
  await page.waitForFunction(() => {
    const cm = document.querySelector(".cm-content")?.textContent ?? "";
    return document.querySelector("[data-ghost-text]") === null && cm.includes("bonus_points + 7;");
  });

  // Control+i inside CodeMirror opens Inline Edit without toggling Composer closed
  await page.keyboard.press("Control+i");
  await page.waitForSelector("[data-inline-edit-bar]");
  if ((await page.locator("[data-composer-input]").count()) === 0) {
    fail("Control+i inside editor toggled Composer closed instead of staying focused on Inline Edit");
  }
  await page.locator("[data-inline-edit-input]").fill("Harden score computation");
  await page.locator("[data-inline-edit-run]").click();
  await page.waitForSelector("[data-inline-edit-preview]");
  const previewText = await page.locator("[data-inline-edit-preview]").innerText();
  if (!previewText.includes("saturating_add(42)")) {
    fail(`expected streamed inline edit preview with saturating_add, got: ${previewText}`);
  }
  await page.locator("[data-inline-edit-accept]").click();
  await page.waitForFunction(() => document.querySelector("[data-inline-edit-bar]") === null);
  const afterSseInline = readFileSync(path.join(mainRepo, "src/engine.rs"), "utf8");
  if (!afterSseInline.includes("saturating_add(42)")) {
    fail("SSE Inline Edit Accept & Apply did not persist proposed edit to disk");
  }
  pass("P2-4: Debounced Ghost Text, word-by-word Alt+ArrowRight & Tab accept, and Control+i streamed SSE Inline Edit work");

  // ========================================================================
  // P2-5: Multi-Cursor (Ctrl+D), AST Breadcrumbs, Sticky Scroll & Canvas Minimap
  // ========================================================================
  // Place cursor on `score_val` using search hit jump on src/engine.rs
  await page.locator('[data-explorer-tab="search"]').click();
  await page.locator("[data-code-search-input]").fill("let score_val");
  await page.locator('[data-search-hit="src/engine.rs"]').first().click();
  await page.waitForTimeout(180);
  await page.keyboard.press("Home");
  for (let i = 0; i < 15; i += 1) {
    await page.keyboard.press("ArrowRight");
  }

  // Breadcrumbs show path segments and active scope
  const breadcrumbText = await page.locator("[data-editor-breadcrumbs]").innerText();
  if (!breadcrumbText.includes("src") || !breadcrumbText.includes("engine.rs")) {
    fail(`expected path segments in breadcrumbs, got: ${breadcrumbText}`);
  }
  if (!breadcrumbText.includes("calculate_score") && !breadcrumbText.includes("Engine")) {
    fail(`expected active enclosing scope in breadcrumbs, got: ${breadcrumbText}`);
  }

  // Press Control+d twice -> selects `score_val` and adds next occurrence (`2 cursors`)
  await page.keyboard.press("Control+d");
  await page.keyboard.press("Control+d");
  await page.waitForSelector("[data-editor-cursors]");
  const cursorAttr = await page.locator("[data-editor-cursors]").getAttribute("data-editor-cursors");
  if (Number(cursorAttr) < 2) {
    fail(`expected >= 2 multi-cursors after Control+d twice, got ${cursorAttr}`);
  }
  await page.keyboard.type("multi_score_x");
  await page.waitForFunction(() => {
    const txt = document.querySelector(".cm-content")?.textContent ?? "";
    return (txt.match(/multi_score_x/g) ?? []).length >= 2;
  });

  // Reset single selection and scroll deep inside calculate_score to trigger Sticky Scroll
  await page.keyboard.press("Escape");
  await page.evaluate(() => {
    const scroller = document.querySelector('[data-code-editor-host="src/engine.rs"] .cm-scroller');
    if (scroller) scroller.scrollTop = 520;
  });
  await page.waitForSelector("[data-editor-sticky-scroll] [data-sticky-scope]", { timeout: 5_000 });
  const stickyScopes = await page.locator("[data-editor-sticky-scroll] [data-sticky-scope]").allInnerTexts();
  if (!stickyScopes.some((t) => t.includes("calculate_score") || t.includes("Engine"))) {
    fail(`expected sticky scroll to show calculate_score/Engine, got: ${JSON.stringify(stickyScopes)}`);
  }

  // Verify Canvas Minimap dimensions, painted pixels, and toggle button
  await page.waitForSelector("canvas[data-editor-minimap]");
  const minimapCheck = await page.evaluate(() => {
    const canvas = document.querySelector("canvas[data-editor-minimap]");
    if (!(canvas instanceof HTMLCanvasElement)) return { ok: false, reason: "not a canvas" };
    const rect = canvas.getBoundingClientRect();
    const ctx = canvas.getContext("2d");
    if (!ctx || canvas.width === 0 || canvas.height === 0) {
      return { ok: false, reason: `empty dimensions ${canvas.width}x${canvas.height}` };
    }
    const img = ctx.getImageData(0, 0, canvas.width, Math.min(canvas.height, 260)).data;
    let nonZero = 0;
    for (let i = 3; i < img.length; i += 4) {
      if (img[i] > 0) nonZero += 1;
    }
    return { ok: rect.width >= 60 && rect.height >= 120 && nonZero > 10, width: rect.width, height: rect.height, nonZero };
  });
  if (!minimapCheck.ok) {
    fail(`canvas minimap invalid: ${JSON.stringify(minimapCheck)}`);
  }
  await page.locator("[data-toggle-minimap]").click();
  await page.waitForFunction(() => document.querySelector("canvas[data-editor-minimap]") === null);
  await page.locator("[data-toggle-minimap]").click();
  await page.waitForSelector("canvas[data-editor-minimap]");
  pass("P2-5: Multi-Cursor (Ctrl+D), AST Breadcrumbs, Sticky Scroll, and Canvas Minimap work end-to-end");

  if (pageErrors.length > 0) fail(`unhandled page errors: ${pageErrors.join(" | ")}`);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
  mockLlm.close();
}
