/**
 * P1 Playwright end-to-end verification for interactive streaming agent controls:
 * 1. Ask mode run_command Edit & Run + live stdout + real StreamHud TTFT
 * 2. Ask mode edit_file unified diff peek + Reject (disk untouched) + Approve (disk updated + edit diff card)
 * 3. GET /v1/code/threads/{id}/permissions records permission.requested & permission.answered
 * 4. Stop button cancels a long-running VM command cleanly (< 8s) and re-enables the composer
 * 5. Retry turn restores checkpoint files before re-running
 * 6. Welcome wizard step 4 "Run now" opens Threads, consumes query params, and starts agent run automatically
 */
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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
      const addr = server.address();
      const port = typeof addr === "object" && addr ? addr.port : 0;
      server.close(() => resolve(port));
    });
  });
}

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      const res = await fetch(url);
      if (res.ok) return;
    } catch {
      // Starting up.
    }
    if (Date.now() - started > 25_000) fail(`timed out waiting for ${url}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}

function git(cwd, args) {
  return execFileSync("git", ["-C", cwd, ...args], { encoding: "utf8", stdio: "pipe" }).trim();
}

const tmpBase = mkdtempSync(path.join(os.tmpdir(), "jarvis-agent-approvals-e2e-"));
const dataDir = path.join(tmpBase, "data");
const mainRepo = path.join(tmpBase, "repo");
mkdirSync(dataDir, { recursive: true });
mkdirSync(path.join(mainRepo, "src"), { recursive: true });

const baselineLibRs = "pub fn tax(a: i64) -> i64 {\n    a + 1\n}\n";
writeFileSync(path.join(mainRepo, "README.md"), "# Agent Approvals E2E\n");
writeFileSync(path.join(mainRepo, "src/lib.rs"), baselineLibRs);

git(mainRepo, ["init", "-b", "main"]);
git(mainRepo, ["config", "user.email", "approvals@jarvis.local"]);
git(mainRepo, ["config", "user.name", "Jarvis E2E"]);
git(mainRepo, ["add", "."]);
git(mainRepo, ["commit", "-m", "initial commit"]);

execFileSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

let flow5RetryTriggered = false;

const mockLlm = http.createServer((req, res) => {
  let raw = "";
  req.on("data", (chunk) => {
    raw += chunk;
  });
  req.on("end", () => {
    const url = req.url || "/";
    if (req.method === "GET" && url === "/v1/models") {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ data: [{ id: "approvals-coder-1" }] }));
      return;
    }

    if (req.method === "POST" && url === "/v1/chat/completions") {
      const parsed = JSON.parse(raw || "{}");
      const messages = Array.isArray(parsed.messages) ? parsed.messages : [];
      let lastTaskIdx = -1;
      for (let i = messages.length - 1; i >= 0; i -= 1) {
        if (messages[i]?.role === "user") {
          const content = String(messages[i].content || "");
          if (!content.startsWith("Tool execution results")) {
            lastTaskIdx = i;
            break;
          }
        }
      }
      const taskPrompt = lastTaskIdx >= 0 ? String(messages[lastTaskIdx].content || "") : "";
      const stepsCompleted =
        lastTaskIdx >= 0
          ? messages
              .slice(lastTaskIdx + 1)
              .filter(
                (m) =>
                  m?.role === "user" && String(m.content || "").startsWith("Tool execution results"),
              ).length
          : 0;

      let reply = "Acknowledged.";
      if (taskPrompt.includes("FLOW1_ASK_CMD")) {
        if (stepsCompleted === 0) {
          reply =
            '<tool_call>{"name":"run_command","arguments":{"command":"echo ORIG_UI"}}</tool_call>';
        } else {
          reply = "FLOW1_COMPLETE: observed output from edited command.";
        }
      } else if (taskPrompt.includes("FLOW2_ASK_EDITS")) {
        if (stepsCompleted === 0) {
          reply =
            '<tool_call>{"name":"edit_file","arguments":{"path":"reject_me.txt","summary":"Rejected file","content":"SHOULD_NOT_EXIST\\n"}}</tool_call>\n' +
            '<tool_call>{"name":"edit_file","arguments":{"path":"approve_me.txt","summary":"Approved file","content":"APPROVED_BY_UI\\n"}}</tool_call>';
        } else {
          reply = "FLOW2_COMPLETE: handled reject and approve.";
        }
      } else if (taskPrompt.includes("FLOW4_STOP_LONG")) {
        if (stepsCompleted === 0) {
          reply =
            '<tool_call>{"name":"run_command","arguments":{"command":"echo LONG_CMD_STARTED && sleep 30"}}</tool_call>';
        } else {
          reply = "FLOW4_COMPLETE";
        }
      } else if (taskPrompt.includes("FLOW5_RETRY_TURN")) {
        if (!flow5RetryTriggered) {
          if (stepsCompleted === 0) {
            reply =
              '<tool_call>{"name":"edit_file","arguments":{"path":"retry_target.txt","summary":"Create retry target","content":"TEMP_BEFORE_RETRY\\n"}}</tool_call>\n' +
              '<tool_call>{"name":"edit_file","arguments":{"path":"src/lib.rs","summary":"Mutate lib","content":"pub fn tax(a: i64) -> i64 {\\n    a + 999\\n}\\n"}}</tool_call>';
          } else {
            reply = "FLOW5_INITIAL_DONE";
          }
        } else {
          reply = "FLOW5_RETRIED_CLEAN";
        }
      } else if (taskPrompt.includes("Explain how this repository is structured")) {
        if (stepsCompleted === 0) {
          reply = '<tool_call>{"name":"search_code","arguments":{"query":"tax"}}</tool_call>';
        } else {
          reply = "FLOW6_WELCOME_AUTORUN_DONE";
        }
      }

      if (parsed.stream === true) {
        res.writeHead(200, {
          "content-type": "text/event-stream",
          "cache-control": "no-cache",
          connection: "close",
        });
        const id = `chatcmpl-approvals-${Date.now()}`;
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
            usage: { prompt_tokens: 30, completion_tokens: 18, total_tokens: 48 },
          })}\n\ndata: [DONE]\n\n`,
        );
        res.end();
        return;
      }

      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          id: `chatcmpl-approvals-${Date.now()}`,
          object: "chat.completion",
          choices: [
            {
              index: 0,
              message: { role: "assistant", content: reply },
              finish_reason: "stop",
            },
          ],
          usage: { prompt_tokens: 30, completion_tokens: 18, total_tokens: 48 },
        }),
      );
      return;
    }

    res.writeHead(404, { "content-type": "application/json" });
    res.end(JSON.stringify({ error: "not found" }));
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
    env: { ...process.env, JARVIS_API: daemonUrl },
    stdio: ["ignore", "pipe", "pipe"],
  },
);

function cleanup() {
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
}

process.on("SIGINT", () => {
  cleanup();
  process.exit(1);
});

let browser;
try {
  await waitForOk(`${daemonUrl}/v1/health`);
  await waitForOk(`${webUrl}/`);

  const regRes = await fetch(`${daemonUrl}/v1/llm/providers`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      id: "approvals-llm",
      name: "Approvals E2E LLM",
      protocol: "openai_compatible",
      base_url: `http://127.0.0.1:${mockPort}/v1`,
      default_model: "approvals-coder-1",
      auth_mode: "none",
      is_default: true,
    }),
  });
  if (!regRes.ok) fail(`failed to register LLM provider: ${regRes.status}`);

  browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 920 } });
  const pageErrors = [];
  page.on("pageerror", (err) => pageErrors.push(`pageerror: ${err.message}`));
  page.on("console", (msg) => {
    if (msg.type() === "error") pageErrors.push(`console.error: ${msg.text()}`);
  });

  // Flow 1: Ask mode run_command Edit+Run + live/trace stdout + numeric HUD TTFT
  await page.goto(`${webUrl}/threads?project=jarvis&nowelcome=1`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('main[data-surface="threads-workspace"][data-ready="yes"]');
  await page.click("[data-thr-agent-mode]");
  await page.click("[data-thr-agent-approval-mode]");
  await page.waitForSelector('[data-thr-agent-approval-mode="ask"]');

  await page.fill("[data-threads-prompt]", "FLOW1_ASK_CMD");
  await page.click("[data-threads-send]");

  await page.waitForSelector('[data-agent-approval-card][data-approval-tool="run_command"]', {
    timeout: 15_000,
  });
  await page.fill("[data-approval-edit-command]", "echo UI_EDITED_STREAM");
  await page.click("[data-approval-edit]");

  await page.waitForFunction(
    () => (document.querySelector("[data-thread-messages]")?.textContent || "").includes("FLOW1_COMPLETE"),
    { timeout: 15_000 },
  );
  await page.waitForSelector("[data-agent-live]", { state: "detached", timeout: 10_000 });

  const traceText = await page.locator('[data-agent-tool-trace="run_command"]').last().innerText();
  if (!traceText.includes("UI_EDITED_STREAM") || traceText.includes("ORIG_UI")) {
    fail(`expected edited command output UI_EDITED_STREAM without ORIG_UI, got:\n${traceText}`);
  }
  const hudTtft = await page.locator("[data-stream-hud]").last().getAttribute("data-hud-ttft");
  if (!hudTtft || !/^\d+$/.test(hudTtft)) {
    fail(`expected numeric data-hud-ttft on [data-stream-hud], got ${JSON.stringify(hudTtft)}`);
  }
  pass(`Flow 1: Ask mode Edit & Run executed edited VM command with HUD TTFT=${hudTtft}ms`);

  // Flow 2: Ask mode edit_file diff peek + Reject + Approve
  await page.waitForSelector('[data-thr-agent-approval-mode="ask"]');
  await page.fill("[data-threads-prompt]", "FLOW2_ASK_EDITS");
  await page.click("[data-threads-send]");

  await page.waitForSelector('[data-agent-approval-card][data-approval-tool="edit_file"]', {
    timeout: 15_000,
  });
  await page.waitForSelector("[data-approval-diff-peek]", { timeout: 10_000 });
  const rejectPeek = await page.locator("[data-approval-diff-peek]").innerText();
  if (!rejectPeek.includes("SHOULD_NOT_EXIST")) {
    fail(`expected reject diff peek to show SHOULD_NOT_EXIST, got:\n${rejectPeek}`);
  }
  await page.click("[data-approval-reject]");

  await page.waitForFunction(
    () =>
      (document.querySelector("[data-approval-diff-peek]")?.textContent || "").includes(
        "APPROVED_BY_UI",
      ),
    { timeout: 15_000 },
  );
  await page.click("[data-approval-approve]");

  await page.waitForFunction(
    () => (document.querySelector("[data-thread-messages]")?.textContent || "").includes("FLOW2_COMPLETE"),
    { timeout: 15_000 },
  );
  await page.waitForSelector("[data-agent-live]", { state: "detached", timeout: 10_000 });

  if (existsSync(path.join(mainRepo, "reject_me.txt"))) {
    fail("rejected file reject_me.txt must not exist on disk");
  }
  const approvedPath = path.join(mainRepo, "approve_me.txt");
  if (!existsSync(approvedPath) || !readFileSync(approvedPath, "utf8").includes("APPROVED_BY_UI")) {
    fail("approved file approve_me.txt must be written to disk");
  }
  await page.waitForSelector('[data-agent-edit-diff="approve_me.txt"]', { timeout: 10_000 });
  pass("Flow 2: Ask mode edit_file diff peek + Reject (disk untouched) + Approve (disk updated & diff shown)");

  // Flow 3: Permission log records permission.requested & permission.answered
  const threadId = new URL(page.url()).searchParams.get("thread");
  if (!threadId) fail(`missing thread query parameter in URL ${page.url()}`);
  const permRes = await fetch(
    `${daemonUrl}/v1/code/threads/${encodeURIComponent(threadId)}/permissions?project=jarvis`,
  );
  if (!permRes.ok) fail(`permissions fetch failed: ${permRes.status}`);
  const permBody = await permRes.json();
  const permEvents = Array.isArray(permBody.events) ? permBody.events : [];
  if (
    !permEvents.some((e) => e.type === "permission.requested") ||
    !permEvents.some((e) => e.type === "permission.answered" && e.decision === "edit") ||
    !permEvents.some((e) => e.type === "permission.answered" && e.decision === "reject") ||
    !permEvents.some((e) => e.type === "permission.answered" && e.decision === "approve")
  ) {
    fail(`incomplete permission event log: ${JSON.stringify(permEvents)}`);
  }
  pass("Flow 3: GET /v1/code/threads/{id}/permissions recorded edit, reject, and approve decisions");

  // Flow 4: Stop long-running command cleanly (< 8s) and re-enable composer
  await page.click("[data-thr-agent-approval-mode]");
  await page.waitForSelector('[data-thr-agent-approval-mode="auto"]');
  await page.fill("[data-threads-prompt]", "FLOW4_STOP_LONG");
  await page.click("[data-threads-send]");

  await page.waitForFunction(
    () =>
      (document.querySelector("[data-agent-live-output]")?.textContent || "").includes(
        "LONG_CMD_STARTED",
      ),
    { timeout: 15_000 },
  );
  const stopStarted = Date.now();
  await page.click("[data-agent-stop]");
  await page.waitForSelector("[data-agent-live]", { state: "detached", timeout: 8_000 });
  const stopElapsed = Date.now() - stopStarted;
  if (stopElapsed >= 8_000) fail(`Stop took too long: ${stopElapsed}ms`);
  await page.fill("[data-threads-prompt]", "check-enabled");
  if (!(await page.locator("[data-threads-send]").isEnabled())) {
    fail("composer send button stayed disabled after Stop");
  }
  await page.fill("[data-threads-prompt]", "");
  pass(`Flow 4: Stop cancelled long VM command in ${stopElapsed}ms and re-enabled composer`);

  // Flow 5: Retry turn restores checkpoints before re-running
  await page.click("[data-new-thread]");
  await page.waitForSelector('[data-thr-agent-approval-mode="auto"]');
  await page.fill("[data-threads-prompt]", "FLOW5_RETRY_TURN");
  await page.click("[data-threads-send]");

  await page.waitForFunction(
    () => (document.querySelector("[data-thread-messages]")?.textContent || "").includes("FLOW5_INITIAL_DONE"),
    { timeout: 15_000 },
  );
  await page.waitForSelector("[data-agent-live]", { state: "detached", timeout: 10_000 });

  const retryTarget = path.join(mainRepo, "retry_target.txt");
  if (!existsSync(retryTarget)) fail("retry_target.txt must exist before Retry turn");
  if (!readFileSync(path.join(mainRepo, "src/lib.rs"), "utf8").includes("999")) {
    fail("src/lib.rs must contain mutated value before Retry turn");
  }

  flow5RetryTriggered = true;
  await page.locator("[data-agent-retry-turn]").last().click();
  await page.waitForFunction(
    () => (document.querySelector("[data-thread-messages]")?.textContent || "").includes("FLOW5_RETRIED_CLEAN"),
    { timeout: 15_000 },
  );
  await page.waitForSelector("[data-agent-live]", { state: "detached", timeout: 10_000 });

  if (existsSync(retryTarget)) {
    fail("retry_target.txt must be removed when Retry restores checkpoints");
  }
  const restoredLibRs = readFileSync(path.join(mainRepo, "src/lib.rs"), "utf8");
  if (!restoredLibRs.includes("a + 1") || restoredLibRs.includes("999")) {
    fail(`src/lib.rs was not restored on Retry:\n${restoredLibRs}`);
  }
  pass("Flow 5: Retry turn restored file checkpoints before re-running");

  // Flow 6: Welcome step 4 "Run now" opens Threads, drops query params, and runs automatically
  await page.goto(`${webUrl}/board?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector("[data-rail]", { timeout: 15_000 });
  await page.keyboard.press("Control+k");
  await page.locator("[data-palette-query]").fill("open welcome");
  await page.keyboard.press("Enter");
  await page.waitForSelector('[data-welcome] [data-welcome-step="1"]', { timeout: 15_000 });
  await page.click("[data-welcome-next]");
  await page.waitForSelector('[data-welcome] [data-welcome-step="2"]');
  await page.click("[data-welcome-next]");
  await page.waitForSelector('[data-welcome] [data-welcome-step="3"]');
  await page.click("[data-welcome-next]");
  await page.waitForSelector('[data-welcome] [data-welcome-step="4"]');

  await page.click('[data-welcome-run-now="explain-repo"]');
  await page.waitForURL(/\/threads/, { timeout: 15_000 });
  await page.waitForSelector('main[data-surface="threads-workspace"][data-ready="yes"]');
  if (page.url().includes("prompt=") || page.url().includes("autorun=")) {
    fail(`expected ?prompt= and ?autorun= stripped from URL, got ${page.url()}`);
  }
  await page.waitForFunction(
    () =>
      (document.querySelector("[data-thread-messages]")?.textContent || "").includes(
        "FLOW6_WELCOME_AUTORUN_DONE",
      ),
    { timeout: 15_000 },
  );
  pass("Flow 6: Welcome step 4 'Run now' opened Threads, stripped query params, and ran agent automatically");

  if (pageErrors.length > 0) {
    fail(`uncaught page errors: ${pageErrors.join("; ")}`);
  }

  console.log("\nALL P1 INTERACTIVE STREAMING AGENT APPROVAL, STOP, RETRY & AUTORUN E2E CHECKS PASSED!");
} finally {
  try {
    await fetch(`${daemonUrl}/v1/projects/jarvis/vm/stop`, { method: "POST" });
  } catch {}
  if (browser) await browser.close();
  cleanup();
}
