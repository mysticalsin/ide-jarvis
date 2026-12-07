/**
 * End-to-end Playwright verification for the calm Thread-First Control Plane (/threads):
 * - Hero Draft with Local vs isolated Git Worktree creation
 * - Pin, Inline Rename, Settle, and 5-second Undo Toast restoration
 * - Auto-Edit per-turn checkpoints, live `This Turn` diff, and main-checkout isolation
 * - Mid-thread model handoff with visible handoff badge
 * - Time-travel Revert with real on-disk file restoration
 * - Multi-model Parallel Race spawning separate concurrent threads
 * - Right Inspector: Diff (`This Turn` vs `All Unstaged`) + 1-Click Git Commit & honest Push feedback,
 *   Files (CodeMirror 6), Terminal (live PTY), and Preview (live iframe)
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const captureDir = process.env.JARVIS_CAPTURE_DIR || "";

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
  return execFileSync("git", ["-C", cwd, ...args], { encoding: "utf8", stdio: "pipe" }).trim();
}

// 1. Prepare clean temporary git repo
const tmpBase = mkdtempSync(path.join(os.tmpdir(), "jarvis-threads-e2e-"));
const dataDir = path.join(tmpBase, "data");
const mainRepo = path.join(tmpBase, "repo");
mkdirSync(dataDir, { recursive: true });
mkdirSync(path.join(mainRepo, "src"), { recursive: true });

writeFileSync(
  path.join(mainRepo, "README.md"),
  "# Jarvis Threads E2E Repo\n\nCalm thread-first agent workspace.\n",
);
writeFileSync(
  path.join(mainRepo, "src/math.rs"),
  "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
);

git(mainRepo, ["init", "-b", "main"]);
git(mainRepo, ["config", "user.email", "e2e@jarvis.local"]);
git(mainRepo, ["config", "user.name", "Jarvis E2E"]);
git(mainRepo, ["add", "."]);
git(mainRepo, ["commit", "-m", "initial commit"]);

// 2. Ensure jarvisd debug binary is built
execFileSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

// 3. Multi-model OpenAI-compatible mock LLM responder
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
      const model = String(parsed.model || "gpt-5.4");
      const allText = (parsed.messages || []).map((m) => String(m.content || "")).join("\n");
      const isPlan = allText.includes("PLAN ONLY");
      const reply = isPlan
        ? `Plan from ${model}:\n1. Verify overflow edge cases on i32::MAX.\n2. Keep saturating_add covered by unit tests.`
        : [
            `Hardened math addition using ${model}:`,
            "",
            "```edit:src/math.rs",
            "pub fn add(a: i32, b: i32) -> i32 {",
            "    a.saturating_add(b)",
            "}",
            "```",
          ].join("\n");
      status = 200;
      payload = {
        id: `chatcmpl-${model}`,
        choices: [{ message: { role: "assistant", content: reply } }],
        usage: { prompt_tokens: 48, completion_tokens: 26 },
      };
    } else if (req.method === "GET" && url === "/v1/models") {
      status = 200;
      payload = { data: [{ id: "gpt-5.4" }, { id: "claude-sonnet-4-6" }] };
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
  ],
  {
    cwd: webRoot,
    env: { ...process.env, VITE_JARVISD_URL: `http://127.0.0.1:${apiPort}` },
    stdio: "ignore",
  },
);

const cleanup = () => {
  try {
    web.kill("SIGTERM");
  } catch {}
  try {
    daemon.kill("SIGTERM");
  } catch {}
  try {
    mockLlm.close();
  } catch {}
  try {
    rmSync(tmpBase, { recursive: true, force: true });
  } catch {}
};

process.on("SIGINT", () => {
  cleanup();
  process.exit(1);
});

let browser;
try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk(`http://127.0.0.1:${webPort}/`);

  // Register multi-model provider
  const provRes = await fetch(`http://127.0.0.1:${apiPort}/v1/llm/providers`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      id: "multi-llm",
      name: "Multi LLM",
      protocol: "openai_compatible",
      base_url: `http://127.0.0.1:${llmPort}/v1`,
      default_model: "gpt-5.4",
      models: ["gpt-5.4", "claude-sonnet-4-6"],
      auth_mode: "none",
      is_default: true,
    }),
  });
  if (!provRes.ok) fail(`provider setup failed: ${provRes.status}`);

  browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1480, height: 920 } });
  const errors = [];
  page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(`console.error: ${msg.text()}`);
  });

  // 1. Open /threads Hero Draft
  await page.goto(`http://127.0.0.1:${webPort}/threads?project=demo`, { waitUntil: "networkidle" });
  await page.waitForSelector('[data-surface="threads-workspace"][data-ready="yes"]');
  await page.waitForSelector("[data-threads-hero]");
  pass("calm /threads Hero Draft workspace loads cleanly");

  if (captureDir) {
    mkdirSync(captureDir, { recursive: true });
    await page.screenshot({ path: path.join(captureDir, "threads-hero-dark.png") });
  }

  // 2. Worktree-per-thread + Auto-Edit checkpoint
  await page.click("[data-mode-worktree]");
  await page.fill("[data-worktree-branch]", "fix-math");
  await page.click('[data-perm-btn="auto_edit"]');
  await page.fill("[data-threads-prompt]", "Fix integer overflow in src/math.rs");
  await page.click("[data-threads-send]");

  await page.waitForSelector("[data-turn-auto-applied]");
  const branchAttr = await page.getAttribute("[data-active-branch]", "data-active-branch");
  if (!branchAttr || !branchAttr.startsWith("jarvis/fix-math")) {
    fail(`expected isolated worktree branch jarvis/fix-math*, got ${branchAttr}`);
  }

  // Verify main repo stayed clean while isolated worktree got the edit
  const mainMath = readFileSync(path.join(mainRepo, "src/math.rs"), "utf8");
  if (!mainMath.includes("a + b")) {
    fail(`main checkout should stay untouched, got: ${mainMath}`);
  }
  const diffViewText = await page.textContent("[data-thr-diff-view]");
  if (!diffViewText || !diffViewText.includes("+    a.saturating_add(b)")) {
    fail(`expected per-turn diff in inspector, got: ${diffViewText}`);
  }
  pass("isolated Git worktree + Auto-Edit checkpoint + This Turn diff verified");

  // 3. Pin, Inline Rename, Settle + Undo Toast
  const threadItem = page.locator("[data-thread-item]").first();
  const threadId = await threadItem.getAttribute("data-thread-item");
  if (!threadId) fail("missing thread id in sidebar");

  await page.click(`[data-thread-pin="${threadId}"]`);
  await page.waitForSelector('[data-thread-group="pinned"]');

  await page.click("[data-thread-title]");
  await page.fill("[data-thread-title-input]", "Hardened Math Worktree");
  await page.press("[data-thread-title-input]", "Enter");
  await page.waitForFunction(
    () => document.querySelector("[data-thread-title]")?.textContent?.trim() === "Hardened Math Worktree",
  );

  await page.click(`[data-thread-settle="${threadId}"]`);
  await page.waitForSelector("[data-undo-toast]");
  await page.click("[data-undo-action]");
  await page.waitForSelector('[data-thread-group="pinned"]');
  pass("thread pin, inline rename, settle, and Undo toast verified");

  // 4. Mid-thread model handoff (gpt-5.4 -> claude-sonnet-4-6)
  await page.selectOption("[data-threads-model-select]", "multi-llm::claude-sonnet-4-6");
  await page.selectOption("[data-threads-perm-select]", "plan");
  await page.fill("[data-threads-prompt]", "Review overflow edge cases in plan mode");
  await page.click("[data-threads-send]");

  await page.waitForSelector("[data-turn-handoff]");
  const handoffText = await page.textContent("[data-turn-handoff]");
  if (!handoffText || !handoffText.includes("gpt-5.4")) {
    fail(`expected handoff badge from gpt-5.4, got: ${handoffText}`);
  }
  pass("mid-thread model handoff badge verified");

  if (captureDir) {
    await page.screenshot({ path: path.join(captureDir, "threads-active-dark.png") });
  }

  // 5. Time-travel Revert + Restore Files
  const threadsBeforeRevert = await fetch(`http://127.0.0.1:${apiPort}/v1/code/threads?project=demo`).then((r) =>
    r.json(),
  );
  const wtThread = threadsBeforeRevert.threads.find((t) => t.id === threadId);
  const wtRoot = wtThread.workspace_root;
  const firstUserTurnId = wtThread.messages[0].id;
  if (!readFileSync(path.join(wtRoot, "src/math.rs"), "utf8").includes("saturating_add")) {
    fail("expected worktree src/math.rs to contain saturating_add before revert");
  }

  await page.click(`[data-turn-revert="${firstUserTurnId}"]`);
  await page.click(`[data-revert-files="${firstUserTurnId}"]`);
  await page.waitForSelector("[data-threads-hero]");

  const restoredText = readFileSync(path.join(wtRoot, "src/math.rs"), "utf8");
  if (!restoredText.includes("a + b") || restoredText.includes("saturating_add")) {
    fail(`expected time-travel revert to restore original bytes on disk, got: ${restoredText}`);
  }
  pass("time-travel revert restored original file bytes inside worktree");

  // 6. Multi-Model Parallel Race across gpt-5.4 & claude-sonnet-4-6
  await page.click("[data-new-thread]");
  await page.waitForSelector("[data-threads-hero]");
  await page.click("[data-mode-local]");
  await page.click('[data-perm-btn="auto_edit"]');
  await page.check("[data-parallel-toggle]");
  await page.waitForSelector("[data-parallel-models]");
  const sendBtnLabel = await page.textContent("[data-threads-send]");
  if (!sendBtnLabel || !sendBtnLabel.includes("Race 2 Models")) {
    fail(`expected Race 2 Models CTA, got: ${sendBtnLabel}`);
  }
  await page.fill("[data-threads-prompt]", "Harden local math addition");
  await page.click("[data-threads-send]");

  await page.waitForFunction(
    () => document.querySelectorAll("[data-thread-item]").length >= 3,
    { timeout: 15_000 },
  );
  pass("multi-model parallel race spawned 2 concurrent model threads");

  // 7. Inspector: All Unstaged diff + 1-click Git Commit + honest Push error
  await page.click('[data-diff-scope="unstaged"]');
  await page.waitForSelector("[data-thr-diff-view]");
  await page.fill("[data-git-commit-msg]", "feat: saturate math addition");
  await page.click("[data-git-commit-btn]");
  await page.waitForSelector('[data-git-feedback="ok"]');
  const commitFeedback = await page.textContent('[data-git-feedback="ok"]');
  if (!commitFeedback || !commitFeedback.includes("Committed")) {
    fail(`expected commit confirmation, got: ${commitFeedback}`);
  }
  const latestMsg = git(mainRepo, ["log", "-1", "--pretty=%s"]);
  if (latestMsg !== "feat: saturate math addition") {
    fail(`expected real git commit on main repo, got: ${latestMsg}`);
  }

  await page.click("[data-git-push-btn]");
  await page.waitForSelector('[data-git-feedback="err"]');
  pass("1-click Git Commit created real commit SHA and Push reported honest no-remote error");

  // 8. Inspector Files (CodeMirror 6), Terminal (live PTY), and Preview (iframe)
  await page.click('[data-inspector-tab="files"]');
  await page.click('[data-insp-file="src/math.rs"]');
  await page.waitForSelector(".cm-content");
  const cmText = await page.textContent(".cm-content");
  if (!cmText || !cmText.includes("saturating_add")) {
    fail(`expected CodeMirror editor content, got: ${cmText}`);
  }

  await page.click('[data-inspector-tab="terminal"]');
  await page.waitForSelector(".code-term-dot.is-live", { timeout: 10_000 });

  await page.click('[data-inspector-tab="preview"]');
  await page.waitForSelector("[data-preview-iframe]");
  pass("inspector Files (CodeMirror), Terminal (live PTY), and Preview iframe verified");

  // Light theme Visual QA screenshot if requested
  if (captureDir) {
    await page.click('[data-inspector-tab="diff"]');
    await page.click("[data-theme-switch]");
    await page.waitForTimeout(200);
    await page.screenshot({ path: path.join(captureDir, "threads-active-light.png") });
  }

  // Filter out the expected 400 console log from the intentional Push-with-no-remote check
  const unexpectedErrors = errors.filter((e) => !e.includes("status of 400"));
  if (unexpectedErrors.length > 0) {
    fail(`unexpected browser errors:\n${unexpectedErrors.join("\n")}`);
  }
  pass("zero unexpected console or page errors");
} finally {
  if (browser) await browser.close();
  cleanup();
}
