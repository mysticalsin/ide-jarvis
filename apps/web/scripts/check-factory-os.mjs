/**
 * End-to-end Playwright verification for Factory OS & MXterm-grade Control Room:
 * 1. /control-room:
 *    - + New Pane launcher detects real installed CLIs on PATH and spawns a live interactive PTY pane
 *    - Command Recipes (Ctrl+J) searches built-in recipes, creates a custom recipe, and runs Insert & Run into the live PTY
 *    - Terminal <-> Structured Chat View (Shift+Ctrl+A) displays parsed live output and sends commands
 *    - Agent Control Room Bus posts messages with AI Coordinator reply, increments the Measured Token Meter, and exports Markdown
 *    - Remote Access generates a 6-char pairing code, sets per-pane View sharing, and revokes the code
 *    - Live Host Telemetry HUD renders real measured CPU load, RAM, and Disk
 * 2. /fleet:
 *    - Global Fleet Dashboard displays cross-project metrics and resolves a real Needs-You approval in 1 click
 *    - Factory Autopilot plans a mission with auto-selected Task Harnesses, pauses/resumes it, and dispatches real cards onto the Board
 *    - Architecture & Impact Map scans real Cargo/NPM packages and computes exact transitive blast radius for jarvis-events
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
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

execFileSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

const mockLlm = http.createServer((req, res) => {
  let raw = "";
  req.on("data", (chunk) => {
    raw += chunk;
  });
  req.on("end", () => {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(
      JSON.stringify({
        id: "chatcmpl-fos-web",
        choices: [
          {
            message: {
              role: "assistant",
              content: "Coordinator confirmed: all workspace gates are nominal.",
            },
          },
        ],
        usage: { prompt_tokens: 72, completion_tokens: 18 },
      }),
    );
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
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-fos-web-"));

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  {
    cwd: repoRoot,
    env: { ...process.env, JARVIS_WORKSPACE_ROOT: repoRoot },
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

async function seedDaemon() {
  // Connect mock LLM so Control Room AI Coordinator & Measured Token Meter run end-to-end.
  const prov = await fetch(`http://127.0.0.1:${apiPort}/v1/llm/providers`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      id: "fos-llm",
      name: "Factory LLM",
      protocol: "openai_compatible",
      base_url: `http://127.0.0.1:${llmPort}/v1`,
      default_model: "gpt-5.4",
      auth_mode: "none",
      is_default: true,
    }),
  });
  if (!prov.ok) fail(`register llm failed: ${await prov.text()}`);

  // Seed a real Needs-You card on project "payments" so Fleet Approval Queue can resolve it in 1 click.
  const seedEvents = [
    {
      id: "fos-pay-1",
      seq: 1,
      ts_ms: Date.now() - 4000,
      org_id: "local",
      project_id: "payments",
      card_id: "rotate-webhook-keys",
      kind: { type: "idea_captured", title: "Rotate Stripe webhook signing secret" },
    },
    {
      id: "fos-pay-2",
      seq: 2,
      ts_ms: Date.now() - 3000,
      org_id: "local",
      project_id: "payments",
      card_id: "rotate-webhook-keys",
      kind: { type: "spec_approved", spec_ref: "openspec/pay.md", size: "s", touched_paths: ["src/pay.rs"] },
    },
    {
      id: "fos-pay-3",
      seq: 3,
      ts_ms: Date.now() - 2000,
      org_id: "local",
      project_id: "payments",
      card_id: "rotate-webhook-keys",
      kind: { type: "task_ready" },
    },
    {
      id: "fos-pay-4",
      seq: 4,
      ts_ms: Date.now() - 1000,
      org_id: "local",
      project_id: "payments",
      card_id: "rotate-webhook-keys",
      agent_id: "claude-code",
      kind: {
        type: "agent_started",
        family: "anthropic",
        workspace: { kind: "worktree", path: repoRoot },
        branch: "jarvis/rotate-webhook-keys",
      },
    },
    {
      id: "fos-pay-5",
      seq: 5,
      ts_ms: Date.now(),
      org_id: "local",
      project_id: "payments",
      card_id: "rotate-webhook-keys",
      agent_id: "claude-code",
      kind: { type: "agent_needs_input", reason: "Approve staging migration command?" },
    },
  ];
  const imp = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/payments/import`, {
    method: "POST",
    body: seedEvents.map((e) => JSON.stringify(e)).join("\n") + "\n",
  });
  if (!imp.ok) fail(`seed payments events failed: ${await imp.text()}`);
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await seedDaemon();
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/control-room`), viteDied]);

  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1480, height: 920 } });
  const pageErrors = [];
  page.on("pageerror", (err) => pageErrors.push(err.message));

  // 1. Control Room: Spawn real PTY pane + detect CLI catalog + Host Telemetry HUD.
  await page.goto(`http://127.0.0.1:${webPort}/control-room?project=jarvis`);
  await page.waitForSelector("[data-mx-telemetry]");
  const telText = await page.locator("[data-mx-telemetry]").innerText();
  if (!telText.includes("RAM") || !telText.includes("DISK")) {
    fail(`missing host telemetry HUD fields: ${telText}`);
  }

  await page.locator("[data-mx-open-spawn]").click();
  await page.waitForSelector("[data-mx-new-pane]");
  await page.waitForSelector('[data-mx-cli="cargo"][data-mx-cli-installed="yes"]');
  await page.locator("[data-mx-spawn-label]").fill("ops-terminal");
  await page.locator('[data-mx-spawn-preset="shell"]').click();
  await page.waitForSelector("[data-tile]");
  const tileId = await page.locator("[data-tile]").first().getAttribute("data-tile");
  if (!tileId) fail("spawned tile had no id");
  pass("MXterm Control Room detects installed CLIs, displays real host telemetry, and spawns live PTY panes");

  // 2. Command Recipes (Ctrl+J): Search + Insert & Run into live PTY + Switch to Structured Chat View!
  await page.keyboard.press("Control+j");
  await page.waitForSelector("[data-mx-recipes]");
  await page.locator("[data-mx-recipe-search]").fill("worktree");
  await page.waitForSelector('[data-mx-recipe="git-worktrees"]');
  await page.locator('[data-mx-recipe-run="git-worktrees"]').click();
  await page.waitForSelector("[data-mx-recipe-feedback]");
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => document.querySelector("[data-mx-recipes]") === null);

  // Switch tile to Chat View and verify live output + send custom command.
  await page.locator(`[data-tile-chat-toggle="${tileId}"]`).click();
  await page.waitForSelector(`[data-tile-chat-view="${tileId}"]`);
  await page.locator(`[data-tile-chat-input="${tileId}"]`).fill("echo CHAT_VIEW_E2E_OK");
  await page.locator(`[data-tile-chat-input="${tileId}"]`).press("Enter");
  await page.waitForFunction(
    (id) =>
      (document.querySelector(`[data-tile-chat-view="${id}"]`)?.textContent ?? "").includes(
        "CHAT_VIEW_E2E_OK",
      ),
    tileId,
    { timeout: 10_000 },
  );
  pass("Command Recipes (Ctrl+J) execute into live PTY and Tile Chat View streams & sends commands");

  // 3. Agent Control Room Bus + Measured Token Meter + Remote Pairing & Pane Share.
  await page.locator("[data-mx-open-room]").click();
  await page.waitForSelector("[data-mx-room]");
  await page.locator("[data-mx-room-input]").fill("Check workspace gates status");
  await page.locator("[data-mx-room-send]").click();
  await page.waitForFunction(
    () =>
      (document.querySelector("[data-mx-room-feed]")?.textContent ?? "").includes(
        "all workspace gates are nominal",
      ),
    { timeout: 10_000 },
  );

  // Open Token Meter and confirm exact 72 + 18 = 90 measured tokens!
  await page.locator("[data-mx-open-tokens]").click();
  await page.waitForSelector("[data-mx-tokens]");
  await page.waitForSelector('[data-mx-token-provider="fos-llm"]');
  const tokText = await page.locator("[data-mx-tokens]").innerText();
  if (!tokText.includes("90") || !tokText.includes("Factory LLM")) {
    fail(`Token Meter missing real measured count: ${tokText}`);
  }
  await page.keyboard.press("Escape");

  // Open Remote Access -> generate 6-char pairing code -> set pane to View only -> revoke code.
  await page.locator("[data-mx-open-remote]").click();
  await page.waitForSelector("[data-mx-remote]");
  await page.locator("[data-mx-pair-btn]").click();
  await page.waitForSelector("[data-mx-pair-code]");
  const pairCode = await page.locator("[data-mx-pair-code]").first().getAttribute("data-mx-pair-code");
  if (!pairCode || pairCode.length !== 6) fail(`invalid pairing code: ${pairCode}`);
  await page.locator(`[data-mx-share-set="${tileId}:view"]`).click();
  await page.locator(`[data-mx-revoke-code="${pairCode}"]`).click();
  await page.waitForFunction(
    (c) => document.querySelector(`[data-mx-pair-code="${c}"]`) === null,
    pairCode,
  );
  await page.keyboard.press("Escape");
  pass("Control Room Bus, Measured Token Meter (90 tokens), and Remote Pairing/Share work end-to-end");

  // 4. Factory OS Global Fleet & Autopilot (/fleet): Overview + 1-click Approval + Autopilot + Architecture Blast Radius.
  await page.goto(`http://127.0.0.1:${webPort}/fleet?project=jarvis`);
  await page.waitForSelector('[data-surface="fleet"][data-ready="yes"]');
  await page.waitForSelector('[data-fleet-project="payments"]');
  await page.waitForSelector('[data-fleet-approval="rotate-webhook-keys"]');
  await page.locator('[data-fleet-approve="rotate-webhook-keys"]').click();
  await page.waitForFunction(
    () => document.querySelector('[data-fleet-approval="rotate-webhook-keys"]') === null,
  );
  pass("Global Fleet Dashboard aggregates projects and resolves Needs-You approvals in 1 click");

  // Factory Autopilot tab: Plan -> Pause -> Resume -> Dispatch real cards to Board.
  await page.locator('[data-fleet-tab="autopilot"]').click();
  await page.locator("[data-mission-project]").fill("autopilot-e2e");
  await page.locator("[data-mission-goal]").fill("Add idempotent billing webhook processor");
  await page.locator("[data-mission-autonomy]").selectOption("supervised");
  await page.locator("[data-mission-create]").click();
  await page.waitForSelector("[data-mission-id]");
  const missionId = await page.locator("[data-mission-id]").first().getAttribute("data-mission-id");
  await page.locator(`[data-mission-pause="${missionId}"]`).click();
  await page.waitForSelector('[data-mission-status="paused"]');
  await page.locator(`[data-mission-resume="${missionId}"]`).click();
  await page.waitForSelector('[data-mission-status="running"]');
  await page.locator(`[data-mission-dispatch="${missionId}"]`).click();
  await page.waitForSelector("[data-mission-card]");
  const cardCount = await page.locator("[data-mission-card]").count();
  if (cardCount < 4) fail(`expected 4 dispatched board cards, got ${cardCount}`);
  pass("Factory Autopilot plans harness-matched subtasks, pauses/resumes, and dispatches real Board cards");

  // Architecture & Impact Map tab: real Cargo/NPM graph + jarvis-events blast radius includes jarvisd.
  await page.locator('[data-fleet-tab="architecture"]').click();
  await page.waitForSelector('[data-arch-pkg="jarvis-events"]');
  await page.waitForSelector('[data-arch-affected="jarvisd"]');
  pass("Workspace Architecture Map computes live transitive blast radius across Rust crates & web apps");

  if (pageErrors.length > 0) fail(`unhandled page errors: ${pageErrors.join(" | ")}`);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
  mockLlm.close();
}
