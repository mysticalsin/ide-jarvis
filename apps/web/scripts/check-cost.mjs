import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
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

function run(command, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: repoRoot });
    let stderr = "";
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${command} ${args.join(" ")} exited ${code}\n${stderr}`));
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
      // The server is still starting.
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/cost/acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`cost telemetry acceptance checks exited ${unit.status}`);

await run("cargo", ["build", "-p", "jarvisd"]);

const log = `{"id":"idea-1","seq":1,"ts_ms":1700000000000,"org_id":"local","project_id":"costlab","card_id":"card-a","kind":{"type":"idea_captured","title":"Cost card"}}
{"id":"use-1","seq":2,"ts_ms":1700000000000,"org_id":"local","project_id":"costlab","card_id":"card-a","agent_id":"devon","kind":{"type":"usage_recorded","label":"MOCK","call_id":"call-1","model":"mock-model","input_tokens":100,"output_tokens":40,"cost_micro_usd":250000}}
`;
const second = {
  label: "MOCK",
  call_id: "call-2",
  org_id: "local",
  card_id: "card-a",
  agent_id: "devon",
  model: "mock-model",
  input_tokens: 10,
  output_tokens: 0,
  cost_micro_usd: 10000,
};

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-cost-"));
const daemonBin = path.join(repoRoot, "target/debug/jarvisd");

function startDaemon(flag) {
  const env = { ...process.env };
  delete env.JARVIS_COST_TELEMETRY;
  if (flag) env.JARVIS_COST_TELEMETRY = flag;
  const child = spawn(daemonBin, ["--port", String(apiPort), "--data-dir", dataDir], {
    cwd: repoRoot,
    env,
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stderr?.on("data", (chunk) => {
    process.stderr.write(chunk);
  });
  return child;
}

function exited(child) {
  if (child.exitCode != null || child.signalCode != null) return Promise.resolve();
  return new Promise((resolve) => {
    child.once("exit", () => resolve());
  });
}

let daemon = startDaemon(undefined);
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort", "--bypass-lock"],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
    stdio: ["ignore", "pipe", "pipe"],
  },
);
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

const upstream = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/costlab/import`, {
    method: "POST",
    headers: { "content-type": "application/x-ndjson" },
    body: log,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);

  const refused = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/costlab/telemetry/usage`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(second),
  });
  const refusedBody = await refused.text();
  if (refused.status !== 404 || !refusedBody.includes("cost telemetry flag is off")) {
    fail(`flag off expected 404, got ${refused.status} ${refusedBody}`);
  }

  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const offUrl = `http://127.0.0.1:${webPort}/board?project=costlab&now=1700000000000`;
  await page.goto(offUrl);
  await page.waitForSelector('[data-card-id="card-a"]');
  if ((await page.locator("[data-cost-chip]").count()) !== 0) {
    fail("cost chip is visible while the feature flag is off");
  }
  const offText = await page.locator("body").innerText();
  if (upstream.some((name) => offText.includes(name))) fail("upstream editor branding on the board");
  console.log("cost chip stays hidden while the flag is off");

  await page.goto(`${offUrl}&cost=1`);
  await page.waitForSelector('[data-cost-chip="card-a"]');
  const chip = page.locator('[data-cost-chip="card-a"]');
  const text = (await chip.innerText()).trim();
  if (text !== "MOCK 140 tok $0.25") fail(`chip text ${text}`);
  if ((await chip.getAttribute("data-cost-label")) !== "MOCK") fail("chip label is not MOCK");
  if ((await chip.getAttribute("data-cost-tokens")) !== "140") fail("chip token total");
  if ((await chip.getAttribute("data-cost-micro")) !== "250000") fail("chip micro-USD");
  const title = (await chip.getAttribute("title")) ?? "";
  if (!title.includes("MOCK") || !title.toLowerCase().includes("stub")) {
    fail(`chip title ${title}`);
  }
  const onText = await page.locator("body").innerText();
  if (!onText.includes("MOCK 140 tok $0.25")) fail("chip text is not on screen");
  if (upstream.some((name) => onText.includes(name))) fail("upstream editor branding on the cost chip");
  console.log("cost chip shows MOCK totals while the flag is on");

  daemon.kill();
  await exited(daemon);
  daemon = startDaemon("1");
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);

  const added = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/costlab/telemetry/usage`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(second),
  });
  if (added.status !== 201) fail(`collect failed: ${added.status} ${await added.text()}`);

  const live = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/costlab/telemetry/usage`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ ...second, label: "live", call_id: "call-live" }),
  });
  const liveBody = await live.text();
  if (live.status !== 422 || !liveBody.includes("usage label must be MOCK")) {
    fail(`non-MOCK sample expected 422, got ${live.status} ${liveBody}`);
  }

  await page.reload();
  await page.waitForSelector('[data-cost-chip="card-a"]');
  const summed = (await page.locator('[data-cost-chip="card-a"]').innerText()).trim();
  if (summed !== "MOCK 150 tok $0.26") fail(`summed chip text ${summed}`);
  if ((await page.locator('[data-cost-label="live"]').count()) !== 0) {
    fail("a non-MOCK sample was shown on a chip");
  }
  console.log("cost chip sums a collected MOCK sample and hides a refused label");

  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
