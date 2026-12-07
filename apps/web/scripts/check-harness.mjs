/**
 * FR-11.2 harness version diff is on screen.
 * Frozen eval, recorded replay (0 model calls), and the default 50% gray rollout are visible.
 * Live fleet metrics and promotion deploy are labeled MOCK.
 */
import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const criterion =
  "FR-11.2 harness diff is shown; frozen eval, 0-model-call replay, and 50% gray rollout are visible; live fleet metrics and promotion deploy are labeled MOCK";

function fail(detail) {
  const error = new Error(typeof detail === "string" ? detail : String(detail));
  throw error;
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

function file(version, instructions) {
  return {
    id: "default",
    version,
    instructions,
    model_routing: "frontier: plan",
    context_policy: "surgical",
    memory_policy: "names the banks a role may read",
    skills: ["review"],
    tools: ["shell"],
    permissions: ["workspace-write"],
    loop_budgets: { max_iterations: 8, max_tokens: 20000 },
    stop_conditions: ["tests-pass"],
  };
}

const human = { kind: "human", id: "owner" };

const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-harness-ui-"));
const apiPort = await freePort();
const webPort = await freePort();
await new Promise((resolve, reject) => {
  const child = spawn("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
  child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`cargo ${code}`))));
});

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { stdio: "ignore" },
);
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
    stdio: "ignore",
  },
);

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // starting
    }
    if (Date.now() - started > 20_000) fail(`timed out ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
}

async function post(pathName, body) {
  const response = await fetch(`http://127.0.0.1:${apiPort}${pathName}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const text = await response.text();
  if (!response.ok) fail(`${pathName} ${response.status} ${text}`);
  return text ? JSON.parse(text) : null;
}

let browser;
try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await post("/v1/projects/demo/harness/versions", {
    actor: human,
    file: file("1.0.0", "baseline instructions"),
  });
  await post("/v1/projects/demo/harness/promote", {
    actor: human,
    version: "1.0.0",
    evidence: "initial human approval",
  });
  await post("/v1/projects/demo/harness/versions", {
    actor: human,
    file: file("1.1.0", "candidate instructions"),
  });
  await post("/v1/projects/demo/harness/eval-set/freeze", {
    actor: human,
    cases: [
      {
        id: "keep",
        title: "keep",
        mandatory: true,
        input: "input keep",
        tool_calls: ["tool"],
        model_responses: ["response"],
      },
    ],
  });
  await post("/v1/projects/demo/harness/traces", {
    version: "1.0.0",
    case_id: "keep",
    passed: false,
    cost: 9,
    tokens: 90,
    duration_ms: 40,
    tool_calls: ["tool"],
    model_responses: ["no"],
  });
  await post("/v1/projects/demo/harness/traces", {
    version: "1.1.0",
    case_id: "keep",
    passed: true,
    cost: 4,
    tokens: 40,
    duration_ms: 20,
    tool_calls: ["tool"],
    model_responses: ["yes"],
  });
  await post("/v1/projects/demo/harness/replay", { candidate: "1.1.0" });
  await post("/v1/projects/demo/harness/rollout", { candidate: "1.1.0" });

  await waitForOk(`http://127.0.0.1:${webPort}/studio`);
  browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  await page.goto(
    `http://127.0.0.1:${webPort}/studio?project=demo&from=1.0.0&to=1.1.0`,
  );
  await page.waitForSelector('[data-surface="harness-studio"][data-ready="yes"]');
  const failed = await page.locator("[data-error='yes']").count();
  if (failed) fail(await page.locator("[data-error='yes']").innerText());

  const before = await page.locator('[data-diff-field="instructions"] [data-diff-before]').innerText();
  const after = await page.locator('[data-diff-field="instructions"] [data-diff-after]').innerText();
  if (before !== "baseline instructions" || after !== "candidate instructions") {
    fail(`diff ${before} -> ${after}`);
  }
  const frozen = await page.locator("[data-agents-can-edit]").innerText();
  if (!frozen.includes("Agents cannot edit")) fail(frozen);
  const calls = await page.locator("[data-replay-model-calls]").innerText();
  if (calls !== "0") fail(`model calls ${calls}`);
  const share = await page.locator("[data-rollout-share]").innerText();
  if (share !== "50") fail(`share ${share}`);
  const live = await page.locator('[data-mock="live-fleet"]').innerText();
  const deploy = await page.locator('[data-mock="promotion-deploy"]').innerText();
  if (live !== "MOCK" || deploy !== "MOCK") fail(`labels ${live} ${deploy}`);
  const effect = await page.locator("[data-promotion-effect]").innerText();
  if (effect !== "stub") fail(effect);
  const deployed = await page.locator("[data-deployed-to-live-agents]").innerText();
  if (deployed !== "false") fail(deployed);
  const production = await page.locator("[data-production]").innerText();
  if (production !== "1.0.0") fail(production);
  const approval = await page.locator('[data-approval="1.0.0"]').innerText();
  if (!approval.includes("initial human approval")) fail(approval);

  console.log(`PASS: ${criterion}`);
} catch (err) {
  console.error(`FAIL: ${criterion}`);
  console.error(err instanceof Error ? err.message : err);
  process.exitCode = 1;
} finally {
  if (browser) await browser.close();
  daemon.kill();
  web.kill();
}
