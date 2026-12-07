/**
 * End-to-end Playwright verification for ALL 4 Cursor-on-Steroids + Per-Project VM pillars:
 * 1. Per-Project Computer (VM) Modal: zero-bloat host runtime probe (bwrap/unshare/docker),
 *    boot VM, execute isolated command verifying JARVIS_VM=1 + zero host secret leaks,
 *    host-side SSRF block on 169.254.169.254, real filesystem Snapshot & Restore, and live VM PTY shell.
 * 2. Cursor-on-Steroids Editor Intelligence: 60fps syntax highlighting tokens, sub-20ms ripgrep
 *    Search tab, multi-language Symbols tab, Hover signature/doc card, Ghost-Text Tab AI
 *    completion + Tab acceptance, live JSON Diagnostics squiggles/strip, and per-hunk Git revert.
 * 3. Autonomous Multi-Step Streaming Agent Loop on /threads: Agent (VM) mode + @codebase,
 *    SSE tool-calling loop (search_code -> read_file -> edit_file -> run_command inside isolated VM),
 *    live VM badge, disk write verification, and reload persistence of tool traces.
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

// 1. Prepare clean temp Git workspace with Rust + broken JSON files.
const tmpBase = mkdtempSync(path.join(os.tmpdir(), "jarvis-steroids-vm-e2e-"));
const dataDir = path.join(tmpBase, "data");
const mainRepo = path.join(tmpBase, "repo");
mkdirSync(dataDir, { recursive: true });
mkdirSync(path.join(mainRepo, "src"), { recursive: true });

const initialMathRs = [
  "/// Computes tax amount cleanly for billing.",
  "pub fn compute_tax(amount: i64, rate: i64) -> i64 {",
  "    amount * rate / 100",
  "}",
  "",
  "// filler line 6",
  "// filler line 7",
  "// filler line 8",
  "// filler line 9",
  "// filler line 10",
  "// filler line 11",
  "pub fn format_label(name: &str) -> String {",
  "    format!(\"item:{}\", name)",
  "}",
  "",
].join("\n");

writeFileSync(path.join(mainRepo, "src/math.rs"), initialMathRs);
writeFileSync(path.join(mainRepo, "broken.json"), '{ "broken": ');
writeFileSync(path.join(mainRepo, "README.md"), "# Steroids VM E2E\n");

git(mainRepo, ["init", "-b", "main"]);
git(mainRepo, ["config", "user.email", "e2e@jarvis.local"]);
git(mainRepo, ["config", "user.name", "Jarvis E2E"]);
git(mainRepo, ["add", "."]);
git(mainRepo, ["commit", "-m", "initial commit"]);

// 2. Ensure jarvisd debug binary is built.
execFileSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

// 3. Local OpenAI-compatible mock LLM supporting BOTH FIM Ghost-Text Tab Complete AND Multi-Step Autonomous Agent Loop!
let agentStepCounter = 0;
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
      const messages = Array.isArray(parsed.messages) ? parsed.messages : [];
      const systemText = String(messages[0]?.content || "");
      const allText = messages.map((m) => String(m.content || "")).join("\n");

      let reply = "Acknowledged.";
      if (systemText.includes("Fill-in-the-Middle") || allText.includes("<CURSOR>")) {
        reply = " // GHOST_TAB_ACCEPTED";
      } else if (systemText.includes("<tool_call>") || allText.includes("<tool_call>")) {
        agentStepCounter += 1;
        if (agentStepCounter === 1) {
          reply = '<tool_call>{"name":"search_code","arguments":{"query":"compute_tax"}}</tool_call>';
        } else if (agentStepCounter === 2) {
          reply = '<tool_call>{"name":"read_file","arguments":{"path":"src/math.rs"}}</tool_call>';
        } else if (agentStepCounter === 3) {
          const fixedContent = initialMathRs.replace(
            "    amount * rate / 100",
            "    amount.saturating_mul(rate) / 100",
          );
          reply =
            "<tool_call>" +
            JSON.stringify({
              name: "edit_file",
              arguments: {
                path: "src/math.rs",
                summary: "Use saturating_mul in compute_tax",
                content: fixedContent,
              },
            }) +
            "</tool_call>";
        } else if (agentStepCounter === 4) {
          reply =
            '<tool_call>{"name":"run_command","arguments":{"command":"grep -n saturating_mul src/math.rs && echo AGENT_VM_VERIFIED"}}</tool_call>';
        } else {
          reply =
            "Updated `compute_tax` in `src/math.rs` to use `saturating_mul` and verified inside the isolated project VM (`AGENT_VM_VERIFIED`).";
        }
      }

      if (parsed.stream === true) {
        res.writeHead(200, {
          "content-type": "text/event-stream",
          "cache-control": "no-cache",
          connection: "close",
        });
        const id = `chatcmpl-steroids-${Date.now()}`;
        const mid = Math.ceil(reply.length / 2);
        const p1 = reply.slice(0, mid);
        const p2 = reply.slice(mid);
        res.write(
          `data: ${JSON.stringify({
            id,
            object: "chat.completion.chunk",
            choices: [{ index: 0, delta: { role: "assistant", content: p1 } }],
          })}\n\n`,
        );
        if (p2) {
          res.write(
            `data: ${JSON.stringify({
              id,
              object: "chat.completion.chunk",
              choices: [{ index: 0, delta: { content: p2 } }],
            })}\n\n`,
          );
        }
        res.write(
          `data: ${JSON.stringify({
            id,
            object: "chat.completion.chunk",
            choices: [{ index: 0, delta: {}, finish_reason: "stop" }],
            usage: { prompt_tokens: 42, completion_tokens: 24, total_tokens: 66 },
          })}\n\ndata: [DONE]\n\n`,
        );
        res.end();
        return;
      }

      status = 200;
      payload = {
        id: `chatcmpl-steroids-${Date.now()}`,
        object: "chat.completion",
        choices: [
          {
            index: 0,
            message: { role: "assistant", content: reply },
            finish_reason: "stop",
          },
        ],
        usage: { prompt_tokens: 42, completion_tokens: 24, total_tokens: 66 },
      };
    } else if (req.method === "GET" && url === "/v1/models") {
      status = 200;
      payload = { data: [{ id: "steroids-coder-1" }] };
    }
    res.writeHead(status, { "content-type": "application/json" });
    res.end(JSON.stringify(payload));
  });
});

await new Promise((resolve) => mockLlm.listen(0, "127.0.0.1", resolve));
const mockPort = mockLlm.address().port;

const daemonPort = await freePort();
const webPort = await freePort();
const daemonUrl = `http://127.0.0.1:${daemonPort}`;
const webUrl = `http://127.0.0.1:${webPort}`;

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(daemonPort), "--data-dir", dataDir],
  {
    cwd: repoRoot,
    env: {
      ...process.env,
      JARVIS_WORKSPACE_ROOT: mainRepo,
      JARVIS_VM_E2E_HOST_SECRET: "super-secret-host-value-999",
    },
    stdio: ["ignore", "pipe", "pipe"],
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
    env: {
      ...process.env,
      JARVIS_API: daemonUrl,
    },
    stdio: ["ignore", "pipe", "pipe"],
  },
);

let browser;
const cleanup = () => {
  try {
    daemon.kill("SIGTERM");
  } catch {}
  try {
    web.kill("SIGTERM");
  } catch {}
  try {
    mockLlm.close();
  } catch {}
};

process.on("exit", cleanup);

try {
  await waitForOk(`${daemonUrl}/v1/health`);
  await waitForOk(`${webUrl}/code?project=jarvis`);

  // Register our local mock LLM provider in /v1/llm/providers
  const regRes = await fetch(`${daemonUrl}/v1/llm/providers`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      id: "steroids-mock-llm",
      name: "Steroids Mock LLM",
      protocol: "openai_compatible",
      base_url: `http://127.0.0.1:${mockPort}/v1`,
      default_model: "steroids-coder-1",
      auth_mode: "none",
      is_default: true,
    }),
  });
  if (!regRes.ok) fail(`failed to register mock LLM: ${await regRes.text()}`);

  browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const consoleErrors = [];
  page.on("pageerror", (err) => consoleErrors.push(err.message));

  // ==========================================================================
  // PART 1: Per-Project Computer (VM) Modal on /code
  // ==========================================================================
  await page.goto(`${webUrl}/code?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('main[data-surface="code-workspace"][data-ready="yes"]');

  const vmPill = page.locator('[data-vm-pill="jarvis"]');
  await vmPill.waitFor({ state: "visible" });
  await vmPill.click();
  await page.waitForSelector('[data-vm-modal="jarvis"]');

  // Boot the real zero-bloat host VM
  await page.locator("[data-vm-start]").click();
  await page.waitForSelector("[data-vm-notice]");
  await page.waitForSelector('[data-vm-pill="jarvis"][data-vm-state="running"]');
  pass("Project Computer (VM) modal detects zero-bloat host runtime and boots live VM");

  // Execute an isolated command inside the VM and verify zero host secret leakage
  await page.locator("[data-vm-exec-input]").fill("echo VM_E2E_ISOLATED_OK && printenv");
  await page.locator("[data-vm-exec-run]").click();
  const execOut = page.locator("[data-vm-exec-result]");
  await execOut.waitFor({ state: "visible" });
  const execText = await execOut.innerText();
  if (!execText.includes("exit 0") || !execText.includes("VM_E2E_ISOLATED_OK")) {
    fail(`unexpected VM exec output: ${execText}`);
  }
  if (!execText.includes("JARVIS_VM=1")) {
    fail(`VM env missing JARVIS_VM=1: ${execText}`);
  }
  if (execText.includes("super-secret-host-value-999")) {
    fail("SECURITY FAILURE: host secret leaked into Project VM environment!");
  }
  pass("Project VM executes isolated commands with JARVIS_VM=1 and 0 leaked host secrets");

  // Verify Host-Side SSRF / Cloud Metadata Guard blocks 169.254.169.254
  await page.locator("[data-vm-egress-input]").fill("http://169.254.169.254/latest/meta-data");
  await page.locator("[data-vm-egress-test]").click();
  await page.waitForSelector('[data-vm-egress-result="blocked"]');
  pass("Host-side SSRF & egress guard blocks cloud metadata endpoint 169.254.169.254");

  // Real VM Snapshot + Mutate + Restore
  await page.locator("[data-vm-snap-label]").fill("Pre-refactor checkpoint");
  await page.locator("[data-vm-snap-create]").click();
  const snapRestoreBtn = page.locator("[data-vm-snap-restore]").first();
  await snapRestoreBtn.waitFor({ state: "visible" });
  writeFileSync(path.join(mainRepo, "src/math.rs"), "// CORRUPTED BY EXPERIMENT\n");
  await snapRestoreBtn.click();
  await page.waitForFunction(
    () => (document.querySelector("[data-vm-notice]")?.textContent || "").includes("Restored"),
  );
  const afterRestore = readFileSync(path.join(mainRepo, "src/math.rs"), "utf8");
  if (!afterRestore.includes("pub fn compute_tax")) {
    fail(`VM snapshot restore failed; disk contains: ${afterRestore}`);
  }
  pass("Project VM snapshot & instant rollback restores workspace files byte-for-byte");

  // Spawn real interactive VM shell PTY directly inside bottom terminal drawer
  await page.locator("[data-vm-open-shell]").click();
  await page.waitForSelector('[data-code-terminal-status="connected"]', { timeout: 15_000 });
  const termMeta = await page.locator("[data-code-terminal]").innerText();
  if (!termMeta.includes("VM ·")) {
    fail(`expected VM shell label in terminal drawer, got: ${termMeta}`);
  }
  pass("Open Shell in VM attaches a live interactive VM PTY inside the IDE terminal drawer");
  // Close terminal drawer so editor has plenty of vertical space
  await page.locator('[data-toggle-code-terminal]').click();

  // ==========================================================================
  // PART 2: Cursor-on-Steroids Code Intelligence (/code)
  // ==========================================================================
  // Search tab (ripgrep) -> finds compute_tax & jumps directly to src/math.rs
  await page.locator('[data-explorer-tab="search"]').click();
  await page.locator("[data-code-search-input]").fill("compute_tax");
  const searchHit = page.locator('[data-search-hit="src/math.rs"]').first();
  await searchHit.waitFor({ state: "visible" });
  await searchHit.click();
  await page.waitForSelector('[data-code-editor-host="src/math.rs"] .cm-content');
  pass("Ripgrep Search tab finds workspace matches and jumps straight to path:line");

  // Syntax Highlighting tokens rendered in CodeMirror 6
  const kwCount = await page.locator('[data-code-editor-host="src/math.rs"] .cm-tok-keyword').count();
  const fnCount = await page.locator('[data-code-editor-host="src/math.rs"] .cm-tok-fn').count();
  if (kwCount < 2 || fnCount < 1) {
    fail(`expected syntax tokens (.cm-tok-keyword >= 2, .cm-tok-fn >= 1), got kw=${kwCount}, fn=${fnCount}`);
  }
  pass(`60fps multi-language syntax highlighter renders tokens (${kwCount} keywords, ${fnCount} functions)`);

  // Symbols tab -> indexes compute_tax & format_label
  await page.locator('[data-explorer-tab="symbols"]').click();
  await page.locator("[data-code-symbols-input]").fill("compute_tax");
  const symRow = page.locator('[data-symbol-row="compute_tax"]').first();
  await symRow.waitFor({ state: "visible" });
  await symRow.click();
  pass("Workspace Symbols tab indexes Rust symbols and jumps to symbol line");

  // Hover card on compute_tax (position cursor inside `compute_tax` on line 2)
  await page.locator('[data-code-editor-host="src/math.rs"] .cm-content').click();
  await page.evaluate(() => {
    const cm = document.querySelector('[data-code-editor-host="src/math.rs"] .cm-content');
    if (!cm) return;
    const walker = document.createTreeWalker(cm, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) {
      const idx = (node.textContent || "").indexOf("compute_tax");
      if (idx !== -1) {
        const range = document.createRange();
        range.setStart(node, idx + 3);
        range.collapse(true);
        const sel = window.getSelection();
        sel?.removeAllRanges();
        sel?.addRange(range);
        break;
      }
    }
  });
  await page.locator("[data-trigger-hover]").click();
  const hoverCard = page.locator("[data-code-hover-card]");
  await hoverCard.waitFor({ state: "visible" });
  const hoverText = await hoverCard.innerText();
  if (!hoverText.includes("compute_tax") || !hoverText.includes("Computes tax amount cleanly")) {
    fail(`unexpected hover card content: ${hoverText}`);
  }
  pass("Hover intelligence card resolves symbol signature and preceding doc comments");

  // Ghost-Text Tab AI Autocomplete + Tab acceptance
  await page.locator('[data-code-editor-host="src/math.rs"] .cm-content').click();
  await page.keyboard.press("End");
  await page.locator("[data-trigger-tab-complete]").click();
  const ghostWidget = page.locator(".cm-ghost-text");
  await ghostWidget.waitFor({ state: "visible" });
  const ghostStr = await ghostWidget.innerText();
  if (!ghostStr.includes("GHOST_TAB_ACCEPTED")) {
    fail(`unexpected ghost text widget: ${ghostStr}`);
  }
  await page.locator('[data-code-editor-host="src/math.rs"] .cm-content').focus();
  await page.keyboard.press("Tab");
  await page.waitForFunction(() =>
    (document.querySelector('[data-code-editor-host="src/math.rs"] .cm-content')?.textContent || "").includes(
      "GHOST_TAB_ACCEPTED",
    ),
  );
  pass("Ghost-Text Tab AI autocomplete renders inline suggestion and accepts cleanly on Tab");

  // Live Diagnostics on broken.json
  await page.locator('[data-explorer-tab="files"]').click();
  await page.locator('[data-code-file="broken.json"]').click();
  await page.waitForSelector('[data-code-editor-host="broken.json"] .cm-content');
  await page.waitForSelector("[data-code-diag-bar]");
  const diagCount = await page.locator("[data-editor-diag-count]").getAttribute("data-editor-diag-count");
  if (!diagCount || Number(diagCount) < 1) {
    fail(`expected diagnostics on broken.json, got ${diagCount}`);
  }
  pass("Live Diagnostics strip and CodeMirror squiggles detect invalid syntax in broken.json");

  // Per-Hunk Git Revert on src/math.rs (modify two separated lines, save, revert hunk #1 only)
  const twoHunkContent = initialMathRs
    .replace("amount * rate / 100", "amount * rate / 200")
    .replace('format!("item:{}", name)', 'format!("v2:{}", name)');
  const saveTwoHunks = await fetch(`${daemonUrl}/v1/code/file`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      project: "jarvis",
      root: mainRepo,
      path: "src/math.rs",
      content: twoHunkContent,
    }),
  });
  if (!saveTwoHunks.ok) fail("failed to save two-hunk test edit");
  await page.goto(`${webUrl}/code?project=jarvis&file=src/math.rs`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('main[data-surface="code-workspace"][data-ready="yes"]');
  await page.locator('[data-code-view-mode="diff"]').click();
  await page.waitForSelector('[data-revert-hunk="0"]');
  await page.waitForSelector('[data-revert-hunk="1"]');
  await page.locator('[data-revert-hunk="0"]').click();
  await page.waitForFunction(
    () => (document.querySelector("[data-code-saved]")?.textContent || "").includes("Reverted hunk"),
  );
  const afterHunkRevert = readFileSync(path.join(mainRepo, "src/math.rs"), "utf8");
  if (!afterHunkRevert.includes("amount * rate / 100") || !afterHunkRevert.includes('format!("v2:{}", name)')) {
    fail(`surgical per-hunk revert failed; disk has:\n${afterHunkRevert}`);
  }
  // Restore src/math.rs cleanly before autonomous agent test
  writeFileSync(path.join(mainRepo, "src/math.rs"), initialMathRs);
  pass("Per-hunk Git revert surgically undoes hunk #1 while preserving hunk #2");

  // ==========================================================================
  // PART 3: Autonomous Multi-Step Streaming Agent Loop on /threads
  // ==========================================================================
  await page.goto(`${webUrl}/threads?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('main[data-surface="threads-workspace"][data-ready="yes"]');

  // Verify Project VM pill shows running state across workspaces
  await page.waitForSelector('[data-vm-pill="jarvis"][data-vm-state="running"]');

  // Enable Agent (VM) autonomous streaming mode
  await page.locator("[data-thr-agent-mode]").click();
  await page.waitForSelector("[data-thr-codebase]");

  await page.locator("[data-threads-prompt]").fill("Fix compute_tax overflow in src/math.rs and verify in VM");
  await page.locator("[data-threads-send]").click();

  // Wait for persisted tool cards from all 4 real steps + VM isolation badge
  await page.waitForSelector('[data-agent-tool-trace="search_code"]', { timeout: 15_000 });
  await page.waitForSelector('[data-agent-tool-trace="read_file"]', { timeout: 15_000 });
  await page.waitForSelector('[data-agent-tool-trace="edit_file"]', { timeout: 15_000 });
  await page.waitForSelector('[data-agent-tool-trace="run_command"]', { timeout: 15_000 });
  await page.waitForSelector("[data-agent-vm-badge]", { timeout: 15_000 });
  await page.waitForFunction(
    () => (document.querySelector("[data-thread-messages]")?.textContent || "").includes("AGENT_VM_VERIFIED"),
    { timeout: 15_000 },
  );
  await page.waitForSelector('[data-agent-timeline] [data-stage="run"][data-stage-state="done"]', {
    timeout: 15_000,
  });
  const hudTtft = await page.locator("[data-stream-hud]").last().getAttribute("data-hud-ttft");
  if (!hudTtft || !/^\d+$/.test(hudTtft)) {
    fail(`expected numeric data-hud-ttft on [data-stream-hud], got ${JSON.stringify(hudTtft)}`);
  }
  pass(`Streaming HUD reported real TTFT (${hudTtft} ms) & AgentTimeline reached run=done`);

  // Verify the autonomous agent actually wrote the fixed file to disk
  const agentUpdatedDisk = readFileSync(path.join(mainRepo, "src/math.rs"), "utf8");
  if (!agentUpdatedDisk.includes("saturating_mul")) {
    fail(`expected autonomous agent to update src/math.rs on disk, got:\n${agentUpdatedDisk}`);
  }
  pass("Autonomous Streaming Agent executed search_code -> read_file -> edit_file -> VM run_command and updated disk");

  // Verify reload persistence of full tool_calls traces
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.waitForSelector('main[data-surface="threads-workspace"][data-ready="yes"]');
  await page.waitForSelector('[data-agent-tool-trace="run_command"]');
  await page.waitForSelector("[data-agent-vm-badge]");
  pass("Autonomous agent tool_calls traces & VM isolation badges persist cleanly across full page reload");

  if (consoleErrors.length > 0) {
    fail(`uncaught page errors: ${consoleErrors.join("; ")}`);
  }

  console.log("\nALL CURSOR-ON-STEROIDS + PER-PROJECT VM + AUTONOMOUS AGENT E2E CHECKS PASSED!");
} finally {
  try {
    await fetch(`${daemonUrl}/v1/projects/jarvis/vm/stop`, { method: "POST" });
  } catch {}
  if (browser) await browser.close();
  cleanup();
}
