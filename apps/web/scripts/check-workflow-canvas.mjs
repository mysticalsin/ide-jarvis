import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

// Acceptance criteria named in the assertions below:
// - The factory page still projects twelve stages from the event log
// - Node library search adds a lesson-capture node
// - Placing and dropping an agent sets its role prompt
// - Editing a workflow node does not rename the projected stage
// - A failed projected stage can record retry and send-back, marked MOCK and not executed
// - Templates, grouping, copy, and paste change the graph
// - A cycle without a Loop node and a gate without a failure edge are refused and name the node
// - Save and reload keep the graph
// - Run stays MOCK and does not move the card
// - The distributed surface has no upstream editor branding

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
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
        id: `wf-qa-${index + 1}`,
        seq: index + 1,
        ts_ms: index * 100,
        org_id: "amaris",
        project_id: "qa-fail",
        card_id: "qa-fail",
        agent_id: "devon",
        kind,
      }),
    )
    .join("\n");
}

await run("cargo", ["build", "-p", "jarvisd"]);
const apiPort = await freePort();
const webPort = 4176;
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-workflow-canvas-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort", "--bypass-lock"],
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
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/qa-fail/import`, {
    method: "POST",
    body: qaFailureLog(),
  });
  if (!imported.ok) fail(`qa import failed: ${imported.status} ${await imported.text()}`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/factory`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const streamUrl = `ws://127.0.0.1:${apiPort}`;
  await page.goto(
    `http://127.0.0.1:${webPort}/factory?project=qa-fail&stream=${encodeURIComponent(streamUrl)}`,
  );
  await page.waitForSelector('[data-stage="working"][data-state="failed"] [data-card-id="qa-fail"]');
  const stageCount = await page.locator("[data-stage]").count();
  if (stageCount !== 12) fail(`expected 12 projected stages, saw ${stageCount}`);
  await page.waitForSelector("[data-workflow-panel]");
  await page.waitForSelector('[data-template-id="software-factory-12-stage"]');

  await page.locator('[data-template-id="software-factory-12-stage"]').click();
  await page.waitForSelector('[data-workflow-template="software-factory-12-stage"]');
  const factoryNodes = await page.locator("[data-workflow-node]").count();
  if (factoryNodes !== 13) fail(`12-stage graph should have 13 nodes, saw ${factoryNodes}`);
  const workingSource = await page.locator('[data-workflow-node="working"]').getAttribute("data-live-source");
  const workingState = await page.locator('[data-workflow-node="working"]').getAttribute("data-live-state");
  if (workingSource !== "event_log" || workingState !== "failed") {
    fail(`working node live ${workingSource} ${workingState}`);
  }
  const rebuild = await page.locator('[data-workflow-node="rebuild"]').getAttribute("data-live-source");
  if (rebuild !== "unbound") fail(`rebuild loop should be unbound, saw ${rebuild}`);

  await page.locator('[data-workflow-node="working"] button').click();
  await page.waitForSelector('[data-editor="working"]');
  await page.waitForFunction(() =>
    [...document.querySelectorAll("[data-send-target] option")].some((option) => option.value === "ready"),
  );
  await page.locator("[data-node-name]").fill("Builder");
  await page.locator("[data-apply-node]").click();
  await page.waitForFunction(() => {
    const label = document.querySelector('[data-workflow-node="working"] button span');
    return label?.textContent === "Builder";
  });
  const stageLabel = await page.locator('[data-stage="working"] .stage-label').innerText();
  if (stageLabel !== "Working") fail(`projection stage was renamed to ${stageLabel}`);

  await page.locator('[data-recover="retry"]').click();
  await page.waitForSelector('[data-plan-action="retry"][data-run-label="MOCK"][data-run-executed="false"]');
  await page.locator("[data-send-target]").selectOption("ready");
  await page.locator('[data-recover="send_back"]').click();
  await page.waitForSelector('[data-plan-action="send_back"][data-run-executed="false"]');
  const stillThere = await page.locator('[data-stage="working"] [data-card-id="qa-fail"]').count();
  if (stillThere !== 1) fail("recovery moved the projected card");

  await page.locator("[data-node-search]").fill("lesson");
  await page.waitForSelector('[data-library-hit="lesson_capture"]');
  const lessonHits = await page.locator("[data-library-hit]").count();
  if (lessonHits !== 1) fail(`lesson search returned ${lessonHits} hits`);
  await page.locator('[data-library-hit="lesson_capture"]').click();
  await page.waitForSelector('[data-node-kind="lesson_capture"]');

  await page.locator('[data-place-agent="claude-code"]').click();
  await page.waitForSelector('[data-workflow-node][data-agent-id="claude-code"]');
  await page.waitForFunction(() => {
    const prompt = document.querySelector("[data-role-prompt]");
    return prompt instanceof HTMLTextAreaElement && prompt.value.includes("worktree");
  });
  const model = await page.locator("[data-model]").inputValue();
  if (model !== "anthropic") fail(`placed model ${model}`);

  await page.locator('[data-agent-id="codex"]').dragTo(page.locator("[data-drop-canvas]"));
  await page.waitForSelector('[data-workflow-node][data-agent-id="codex"]');

  await page.locator('[data-template-id="seven-agent-chain"]').click();
  await page.waitForSelector('[data-workflow-template="seven-agent-chain"]');
  if ((await page.locator("[data-workflow-node]").count()) !== 7) fail("seven-agent chain lost a role");
  await page.locator('[data-pick="researcher"]').check();
  await page.locator('[data-pick="spec-writer"]').check();
  await page.locator("[data-group]").click();
  await page.waitForSelector('[data-node-kind="subflow"]');
  const edgesBefore = await page.locator("[data-workflow-edge]").count();
  await page.locator("[data-copy]").click();
  await page.waitForFunction(() => document.querySelector("[data-paste]")?.disabled === false);
  await page.locator("[data-paste]").click();
  await page.waitForFunction(() => document.querySelectorAll("[data-workflow-node]").length === 10);
  const edgesAfter = await page.locator("[data-workflow-edge]").count();
  if (edgesAfter !== edgesBefore + 1) fail(`paste edges ${edgesBefore} -> ${edgesAfter}`);

  await page.locator('[data-template-id="bug-fix-loop"]').click();
  await page.waitForSelector('[data-workflow-template="bug-fix-loop"]');
  await page.locator("[data-validate]").click();
  await page.waitForSelector('[data-validate-ok="true"]');

  await page.locator("[data-node-search]").fill("");
  await page.waitForSelector('[data-library-hit="agent"]');
  const beforeAdd = await page.locator("[data-workflow-node]").count();
  await page.locator('[data-library-hit="agent"]').click();
  await page.waitForFunction(
    (count) => document.querySelectorAll("[data-workflow-node]").length === count,
    beforeAdd + 1,
  );
  await page.locator('[data-library-hit="agent"]').click();
  await page.waitForFunction(
    (count) => document.querySelectorAll("[data-workflow-node]").length === count,
    beforeAdd + 2,
  );
  const added = await page.locator("[data-workflow-node]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-workflow-node")).filter((id) => id && id.startsWith("n")),
  );
  if (added.length < 2) fail(`expected generated nodes, saw ${added.join(",")}`);
  const [left, right] = added;
  await page.locator("[data-connect-from]").selectOption(left);
  await page.locator("[data-connect-to]").selectOption(right);
  await page.locator("[data-connect-kind]").selectOption("success");
  await page.locator("[data-connect]").click();
  await page.waitForSelector(`[data-edge-from="${left}"][data-edge-to="${right}"][data-edge-kind="success"]`);
  await page.locator("[data-connect-from]").selectOption(right);
  await page.locator("[data-connect-to]").selectOption(left);
  await page.locator("[data-connect]").click();
  await page.waitForSelector(`[data-edge-from="${right}"][data-edge-to="${left}"]`);
  await page.locator("[data-validate]").click();
  await page.waitForSelector('[data-fault-code="cycle_without_loop"]');
  const cycleNode = await page.locator('[data-fault-code="cycle_without_loop"]').getAttribute("data-fault");
  if (cycleNode !== left && cycleNode !== right) fail(`cycle fault pointed at ${cycleNode}`);

  await page.locator("[data-node-search]").fill("gate");
  await page.waitForSelector('[data-library-hit="gate"]');
  await page.locator('[data-library-hit="gate"]').click();
  await page.waitForSelector('[data-node-kind="gate"][data-workflow-node^="n"]');
  const gateId = await page.locator('[data-node-kind="gate"]').last().getAttribute("data-workflow-node");
  await page.locator("[data-validate]").click();
  await page.waitForSelector(`[data-fault="${gateId}"][data-fault-code="gate_without_failure_edge"]`);

  const savedCount = await page.locator("[data-workflow-node]").count();
  await page.locator("[data-save]").click();
  await page.waitForSelector('[data-saved-version="1"]');
  await page.reload();
  await page.waitForFunction(
    (count) => document.querySelectorAll("[data-workflow-node]").length === count,
    savedCount,
  );

  await page.locator("[data-run]").click();
  await page.waitForSelector('[data-run-label="MOCK"][data-run-executed="false"][data-run-reason="refused"]');
  const cardAfterRun = await page.locator('[data-stage="working"] [data-card-id="qa-fail"]').count();
  if (cardAfterRun !== 1) fail("run moved the projected card");
  if ((await page.locator("[data-stage]").count()) !== 12) fail("run changed the stage projection");

  const html = await page.content();
  if (BRAND_NEEDLES.some((needle) => html.includes(needle))) {
    fail("upstream editor branding rendered in the workflow canvas");
  }
  const visible = await page.locator(".factory-shell").innerText();
  if (/\btokens\b/i.test(visible) || /\bcost\b/i.test(visible)) {
    fail(`workflow canvas showed a token or cost figure\n${visible}`);
  }
  if (!visible.includes("MOCK")) fail("mock run was not labelled on screen");
  if (!visible.includes("Elapsed")) fail("projected elapsed time disappeared");

  await browser.close();
  console.log("factory workflow interactions recorded; run stayed MOCK");
} finally {
  daemon.kill();
  web.kill();
}
