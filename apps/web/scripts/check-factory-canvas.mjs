import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

// Acceptance criteria named in the assertions below:
// - Factory route /factory renders twelve stage nodes from the event-log projection
// - Each card sits on the stage of its board lane
// - Live state is idle, running, waiting, passed, failed, or skipped
// - A needs-input card shows waiting on the human-gate stage
// - A QA failure shows the card on the builder stage as failed and the verifier stage idle
// - Elapsed time is shown; token and cost figures are absent
// - The canvas does not write events
// - The view updates from the event stream
// - The distributed surface has no upstream editor branding

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const eventsPath = path.join(repoRoot, "examples/events.jsonl");
const STATES = ["idle", "running", "waiting", "passed", "failed", "skipped"];
// Pieces stay split so this file does not itself carry the upstream name.
const BRAND_NEEDLES = [
  ["T", "3", " Code"].join(""),
  ["T", "3", "'s"].join(""),
  ["t", "3", "code"].join(""),
  ["T", "3", " logo"].join(""),
  ["T", "3", " name"].join(""),
  ["pingdotgg/", "t", "3", "code"].join(""),
];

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

function qaFailureLog() {
  const card = "qa-fail";
  const kinds = [
    { type: "idea_captured", title: "QA failure routing" },
    { type: "spec_approved", spec_ref: "openspec/changes/qa-fail", size: "m" },
    { type: "task_ready" },
    {
      type: "agent_started",
      family: "anthropic",
      workspace: { kind: "worktree", path: "/wt/x" },
      branch: "jarvis/qa-fail",
    },
    { type: "agent_finished" },
    { type: "review_verdict", family: "open_ai", passed: true, head_sha: "abc" },
    { type: "qa_result", passed: false, evidence: "qa/fail" },
  ];
  return kinds
    .map((kind, index) =>
      JSON.stringify({
        id: `qa-${index + 1}`,
        seq: index + 1,
        ts_ms: index * 100,
        org_id: "amaris",
        project_id: "qa-fail",
        card_id: card,
        agent_id: "devon",
        kind,
      }),
    )
    .join("\n");
}

await run("cargo", ["build", "-p", "jarvisd"]);
const events = readFileSync(eventsPath, "utf8");
const apiPort = await freePort();
const webPort = 4174;
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-factory-canvas-"));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  {
    cwd: repoRoot,
    env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
    stdio: "ignore",
  },
);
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

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/factory`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const posts = [];
  page.on("request", (request) => {
    if (request.method() === "POST") posts.push(request.url());
  });

  const streamUrl = `ws://127.0.0.1:${apiPort}`;
  await page.goto(
    `http://127.0.0.1:${webPort}/factory?project=stream-demo&stream=${encodeURIComponent(streamUrl)}`,
  );
  await page.waitForSelector("[data-factory-canvas] [data-stage]");
  await page.waitForSelector('[data-stream="open"]');
  const idleCount = await page.locator("[data-stage]").count();
  if (idleCount !== 12) fail(`expected 12 stages before any events, saw ${idleCount}`);
  const idleStates = await page.locator("[data-stage]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-state")),
  );
  if (idleStates.some((state) => state !== "idle")) {
    fail(`empty log must project every stage idle, saw ${idleStates.join(",")}`);
  }

  const started = Date.now();
  const posted = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/stream-demo/import`, {
    method: "POST",
    body: `${JSON.stringify({
      id: "stream-1",
      seq: 1,
      ts_ms: 1,
      org_id: "amaris",
      project_id: "stream-demo",
      card_id: "stream-card",
      agent_id: "tony",
      kind: { type: "idea_captured", title: "Streamed idea" },
    })}\n`,
  });
  if (!posted.ok) fail(`stream import failed: ${posted.status} ${await posted.text()}`);
  try {
    await page.waitForFunction(
      () => document.querySelector('[data-stage="ideas"] [data-card-id="stream-card"]'),
      null,
      { timeout: 1000 },
    );
  } catch (error) {
    const count = await page.locator("[data-stream]").getAttribute("data-stream-count");
    fail(
      `event stream did not update the canvas (${error instanceof Error ? error.message : error}); count=${count}\n${webLog}`,
    );
  }
  const elapsed = Date.now() - started;
  if (elapsed > 1000) fail(`canvas update took ${elapsed} ms`);

  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: events,
  });
  if (!imported.ok) fail(`sample import failed: ${imported.status} ${await imported.text()}`);
  await page.goto(
    `http://127.0.0.1:${webPort}/factory?project=jarvis&stream=${encodeURIComponent(streamUrl)}`,
  );
  await page.waitForSelector('[data-stage="needs_you"][data-state="waiting"] [data-card-id="pty-pool"]');
  const disconnectedBanner = await page.locator("[data-factory-banner]").innerText();
  const expectedBanner =
    "factory not connected. The software factory checkout was not read. No live roadmap was loaded. This canvas is the event log, not factory tickets.";
  if (disconnectedBanner !== expectedBanner) fail(`factory banner ${disconnectedBanner}`);
  if (disconnectedBanner.includes("MOCK")) fail("event-log canvas labeled MOCK");

  const compared = await page.evaluate(async () => {
    const [boardResponse, factoryResponse] = await Promise.all([
      fetch(`/v1/projects/jarvis/board?t=${Date.now()}`, { cache: "no-store" }),
      fetch(`/v1/projects/jarvis/factory?t=${Date.now()}`, { cache: "no-store" }),
    ]);
    const board = await boardResponse.json();
    const factory = await factoryResponse.json();
    const mismatches = [];
    if (factory.source !== "event_log") mismatches.push(`source ${factory.source}`);
    if (factory.template !== "Software factory 12-stage") mismatches.push(`template ${factory.template}`);
    if (factory.stages.length !== 12) mismatches.push(`stages ${factory.stages.length}`);
    const factoryText = JSON.stringify(factory);
    if (factoryText.includes("tokens") || factoryText.includes("cost")) {
      mismatches.push("projection invented tokens or cost");
    }
    for (const column of board.lanes) {
      const stage = factory.stages.find((item) => item.id === column.lane);
      if (!stage) {
        mismatches.push(`missing stage ${column.lane}`);
        continue;
      }
      const fromBoard = column.cards.map((card) => card.id).join(",");
      const fromStage = stage.cards.map((card) => card.id).join(",");
      if (fromBoard !== fromStage) mismatches.push(`${column.lane}: board [${fromBoard}] canvas [${fromStage}]`);
      const node = document.querySelector(`[data-stage="${column.lane}"]`);
      const domIds = [...(node?.querySelectorAll("[data-card-id]") ?? [])].map((item) =>
        item.getAttribute("data-card-id"),
      );
      if (domIds.join(",") !== fromStage) {
        mismatches.push(`${column.lane}: api [${fromStage}] dom [${domIds.join(",")}]`);
      }
      if (node?.getAttribute("data-state") !== stage.state) {
        mismatches.push(`${column.lane}: dom state ${node?.getAttribute("data-state")} api ${stage.state}`);
      }
      if (!["idle", "running", "waiting", "passed", "failed", "skipped"].includes(stage.state)) {
        mismatches.push(`${column.lane}: illegal state ${stage.state}`);
      }
      const elapsedAttr = node?.getAttribute("data-elapsed-ms") ?? "";
      if (!/^\d+$/.test(elapsedAttr)) {
        mismatches.push(`${column.lane}: elapsed ${elapsedAttr} is not a duration from the projection`);
      }
    }
    return { mismatches, factory };
  });
  if (compared.mismatches.length > 0) fail(compared.mismatches.join("\n"));

  const learned = compared.factory.stages.find((stage) => stage.id === "learned");
  if (learned?.state !== "passed") fail(`learned stage should be passed, saw ${learned?.state}`);
  const human = compared.factory.stages.find((stage) => stage.id === "needs_you");
  if (human?.role !== "human gate" || human?.state !== "waiting") {
    fail(`human gate ${human?.role} ${human?.state}`);
  }
  const pty = human?.cards.find((card) => card.id === "pty-pool");
  if (pty?.needs_input !== "permission: run docker compose up" || pty?.state !== "waiting") {
    fail(`pty-pool projection ${JSON.stringify(pty)}`);
  }

  await page.locator('[data-stage="needs_you"]').click();
  const inspector = await page.locator("[data-inspector-stage]").getAttribute("data-inspector-stage");
  if (inspector !== "needs_you") fail(`inspector ${inspector}`);
  const waitingText = await page.locator("[data-inspector]").innerText();
  if (!waitingText.includes("permission: run docker compose up")) {
    fail(`inspector missing the needs-input text: ${waitingText}`);
  }

  const qaImported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/qa-fail/import`, {
    method: "POST",
    body: qaFailureLog(),
  });
  if (!qaImported.ok) fail(`qa import failed: ${qaImported.status} ${await qaImported.text()}`);
  await page.goto(
    `http://127.0.0.1:${webPort}/factory?project=qa-fail&stream=${encodeURIComponent(streamUrl)}`,
  );
  await page.waitForSelector('[data-stage="working"][data-state="failed"] [data-card-id="qa-fail"][data-card-state="failed"]');
  const verifierState = await page.locator('[data-stage="qa"]').getAttribute("data-state");
  const verifierCards = await page.locator('[data-stage="qa"] [data-card-id]').count();
  if (verifierState !== "idle" || verifierCards !== 0) {
    fail(`verifier stage should be idle after QA sent work back, state=${verifierState} cards=${verifierCards}`);
  }
  const returnEdge = await page.locator('[data-from="qa"][data-to="working"][data-kind="return"]').count();
  if (returnEdge !== 1) fail(`missing QA return edge (${returnEdge})`);
  await page.locator('[data-stage="working"]').click();
  const builderRole = await page.locator('[data-stage="working"]').getAttribute("data-role");
  if (builderRole !== "builder") fail(`builder role ${builderRole}`);

  const html = await page.content();
  if (BRAND_NEEDLES.some((needle) => html.includes(needle))) {
    fail("upstream editor branding rendered in the factory canvas");
  }
  const visible = await page.locator(".factory-shell").innerText();
  if (/\btokens\b/i.test(visible) || /\bcost\b/i.test(visible)) {
    fail(`canvas showed a token or cost figure\n${visible}`);
  }
  if (!visible.includes("Elapsed")) fail("elapsed time is not shown");
  const renderedStates = await page.locator("[data-stage]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-state")),
  );
  if (renderedStates.some((state) => !STATES.includes(state))) {
    fail(`rendered state outside the contract: ${renderedStates.join(",")}`);
  }
  if (posts.length > 0) fail(`canvas wrote events: ${posts.join(", ")}`);

  await browser.close();
  console.log(`factory canvas projection matches the event log; stream updated in ${elapsed} ms`);
} finally {
  daemon.kill();
  web.kill();
}
