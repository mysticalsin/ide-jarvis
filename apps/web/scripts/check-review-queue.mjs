// Cross-family review queue on the board.
// Each function name is an acceptance criterion.
// The queue is a projection of the event log. This script does not treat a
// reviewer script's stdout as a story verdict.

import { spawn, execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync, chmodSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const prompt = "You review one task's diff for Tony's Software Factory. You change nothing.\n";
const NOW = 1_000_000;
const EXPECTED_ORDER = "risk-wait,unknown-old,fail-clear,calm-long,calm-clear";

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

function run(command, args, options = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: repoRoot, ...options });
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
      // still starting
    }
    if (Date.now() - started > 20_000) throw new Error(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function git(repo, args) {
  execFileSync("git", ["-C", repo, ...args], { stdio: "inherit" });
}

function prepare(root) {
  const repo = path.join(root, "repo");
  mkdirSync(repo, { recursive: true });
  writeFileSync(path.join(repo, "README"), "review queue\n");
  git(repo, ["init", "-b", "main"]);
  git(repo, ["add", "README"]);
  execFileSync(
    "git",
    ["-C", repo, "-c", "user.email=jarvis@example.com", "-c", "user.name=Jarvis", "commit", "-m", "init"],
    { stdio: "inherit" },
  );
  const factory = path.join(root, "factory");
  mkdirSync(path.join(factory, "agents"), { recursive: true });
  writeFileSync(path.join(factory, "agents", "factory-task-reviewer.md"), prompt);
  const codex = path.join(root, "codex");
  writeFileSync(
    codex,
    `#!/usr/bin/env python3
import sys
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    raise SystemExit(0)
print("VERDICT: PASS")
`,
  );
  chmodSync(codex, 0o755);
  return { repo, factory, codex };
}

function event(card, seq, ts, kind) {
  return {
    id: `${card}-${seq}`,
    seq,
    ts_ms: ts,
    org_id: "amaris",
    project_id: "queue",
    card_id: card,
    agent_id: "claude-code",
    kind,
  };
}

function opened(card, title, paths, repo) {
  const spec = {
    type: "spec_approved",
    spec_ref: `openspec/changes/${card}`,
    size: "s",
  };
  if (paths != null) spec.touched_paths = paths;
  return [
    event(card, 1, 1, { type: "idea_captured", title }),
    event(card, 2, 2, spec),
    event(card, 3, 3, { type: "task_ready" }),
    event(card, 4, 4, {
      type: "agent_started",
      family: "anthropic",
      workspace: { kind: "worktree", path: repo },
      branch: `jarvis/${card}`,
    }),
  ];
}

function queueLog(repo) {
  return [
    ...opened("risk-wait", "Risk wait", ["src/shared.rs"], repo),
    event("risk-wait", 5, 910_000, { type: "agent_finished" }),
    event("risk-wait", 6, 910_001, {
      type: "review_verdict",
      family: "anthropic",
      passed: true,
      head_sha: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    }),
    ...opened("unknown-old", "Unknown old", null, repo),
    event("unknown-old", 5, 880_000, { type: "agent_finished" }),
    event("unknown-old", 6, 880_001, { type: "blocked", reason: "no gates configured" }),
    ...opened("fail-clear", "Fail clear", ["src/fail.rs"], repo),
    event("fail-clear", 5, 10, { type: "agent_finished" }),
    event("fail-clear", 6, 11, {
      type: "gate_result",
      gate: "cargo-test",
      passed: false,
      evidence: "fail.log",
    }),
    event("fail-clear", 7, 970_000, { type: "agent_finished" }),
    ...opened("calm-long", "Calm long", ["src/calm-long.rs"], repo),
    event("calm-long", 5, 940_000, { type: "agent_finished" }),
    ...opened("calm-clear", "Calm clear", ["src/calm.rs"], repo),
    event("calm-clear", 5, 990_000, { type: "agent_finished" }),
    ...opened("peer", "Peer", ["src/shared.rs"], repo),
    ...opened("already-qa", "Already reviewed", ["src/qa.rs"], repo),
    event("already-qa", 5, 500_000, { type: "agent_finished" }),
    event("already-qa", 6, 500_001, {
      type: "review_verdict",
      family: "open_ai",
      passed: true,
      head_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    }),
  ];
}

function oneReviewLog(repo) {
  return [
    ...opened("solo", "Solo", ["src/solo.rs"], repo),
    event("solo", 5, 990_000, { type: "agent_finished" }),
  ];
}

async function launch({ root, factory, codex, agents, webPort, body }) {
  const apiPort = await freePort();
  const dataDir = path.join(root, "data");
  mkdirSync(dataDir, { recursive: true });
  const env = {
    ...process.env,
    JARVIS_CODEX_BIN: codex,
    JARVIS_FACTORY: factory,
    JARVIS_ORG_TOKENS: "dev=amaris",
  };
  if (agents) env.JARVIS_AGENTS = agents;
  else delete env.JARVIS_AGENTS;
  const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
    cwd: repoRoot,
    env,
    stdio: ["ignore", "pipe", "pipe"],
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
  let logs = "";
  for (const child of [daemon, web]) {
    child.stdout?.on("data", (chunk) => {
      logs += chunk;
    });
    child.stderr?.on("data", (chunk) => {
      logs += chunk;
    });
  }
  try {
    await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
    await waitForOk(`http://127.0.0.1:${webPort}/board`);
  } catch (err) {
    stop(daemon);
    stop(web);
    fail(`${err instanceof Error ? err.message : err}\n${logs.slice(-4000)}`);
  }
  if (body) {
    const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/queue/import`, {
      method: "POST",
      body,
    });
    const text = await imported.text();
    if (!imported.ok) {
      stop(daemon);
      stop(web);
      fail(`import failed: ${imported.status} ${text}`);
    }
    const outcome = JSON.parse(text);
    return { daemon, web, apiPort, outcome };
  }
  return { daemon, web, apiPort, outcome: null };
}

function stop(child) {
  if (child && !child.killed) child.kill();
}

async function openBoard(page, webPort, apiPort, project) {
  const stream = encodeURIComponent(`ws://127.0.0.1:${apiPort}`);
  await page.goto(`http://127.0.0.1:${webPort}/board?project=${project}&now=${NOW}&stream=${stream}`);
}

async function openQueue(page) {
  const toggle = page.locator("[data-review-queue-toggle]");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  await page.waitForSelector("[data-review-queue]");
}

async function the_review_queue_ranks_in_review_cards_by_conflict_risk_then_gate_failures_then_longest_wait(page) {
  await openQueue(page);
  await page.waitForSelector('[data-review-queue][data-review-queue-count="5"]');
  const order = await page.locator("[data-review-queue]").getAttribute("data-review-queue-order");
  if (order !== EXPECTED_ORDER) fail(`queue order ${order}`);
  const absent = ["peer", "already-qa"];
  for (const id of absent) {
    if ((await page.locator(`[data-review-queue-row="${id}"]`).count()) !== 0) {
      fail(`${id} is not waiting for a cross-family review`);
    }
  }
  if ((await page.locator('[data-lane="working"] [data-card-id="peer"]').count()) !== 1) {
    fail("peer should stay on the board in Working");
  }
  if ((await page.locator('[data-lane="qa"] [data-card-id="already-qa"]').count()) !== 1) {
    fail("already-qa should stay on the board in QA");
  }
  const waits = {
    "risk-wait": "1m",
    "unknown-old": "2m",
    "fail-clear": "30s",
    "calm-long": "60s",
    "calm-clear": "10s",
  };
  for (const [id, wait] of Object.entries(waits)) {
    const badge = await page.locator(`[data-review-queue-row="${id}"] [data-queue-wait]`).getAttribute("data-queue-wait");
    if (badge !== wait) fail(`${id} wait ${badge} expected ${wait}`);
  }
  const failures = await page
    .locator('[data-review-queue-row="fail-clear"] [data-queue-gate-failures]')
    .getAttribute("data-queue-gate-failures");
  if (failures !== "1") fail(`fail-clear gate failures ${failures}`);
  const calmFailures = await page
    .locator('[data-review-queue-row="calm-clear"] [data-queue-gate-failures]')
    .getAttribute("data-queue-gate-failures");
  if (calmFailures !== "0") fail(`calm-clear gate failures ${calmFailures}`);
  console.log(
    "the review queue ranks in-review cards by conflict risk, then gate failures, then longest wait",
  );
}

async function each_row_is_an_evidence_packet_from_the_event_log_with_the_other_family_reviewer(page) {
  const packet = page.locator('[data-evidence-packet="risk-wait"]');
  const label = await packet.locator(".review-packet-label").evaluate((node) => node.textContent);
  if (label !== "Evidence packet") fail(`risk-wait packet label ${label}`);
  const review = await page
    .locator('[data-review-packet="risk-wait"] [data-signal="cross_family_review"]')
    .getAttribute("data-state");
  if (review !== "not_recorded") fail(`risk-wait cross-family signal ${review}`);
  const risk = await page.locator('[data-review-packet="risk-wait"] [data-conflict]').getAttribute("data-state");
  if (risk !== "risk") fail(`risk-wait conflict ${risk}`);
  const unknown = await page
    .locator('[data-review-packet="unknown-old"] [data-conflict]')
    .getAttribute("data-state");
  if (unknown !== "unknown") fail(`unknown-old conflict ${unknown}`);
  const clear = await page.locator('[data-review-packet="fail-clear"] [data-conflict]').getAttribute("data-state");
  if (clear !== "clear") fail(`fail-clear conflict ${clear}`);
  const gate = page.locator('[data-queue-gate="cargo-test"]');
  if ((await gate.getAttribute("data-queue-gate-passed")) !== "false") fail("cargo-test should stay failed");
  if (!(await gate.innerText()).includes("fail.log")) fail("cargo-test evidence path missing");
  const note = await page.locator('[data-queue-gates-note="no gates configured"]').innerText();
  if (note !== "no gates configured") fail(`gates note ${note}`);
  const author = await page.locator('[data-review-queue-row="risk-wait"] [data-queue-author]').getAttribute(
    "data-queue-author",
  );
  if (author !== "anthropic") fail(`author ${author}`);
  const reviewer = await page.locator('[data-review-queue-row="risk-wait"] [data-queue-reviewer]').getAttribute(
    "data-queue-reviewer",
  );
  const family = await page
    .locator('[data-review-queue-row="risk-wait"] [data-queue-reviewer]')
    .getAttribute("data-queue-reviewer-family");
  if (reviewer !== "codex" || family !== "open_ai") fail(`reviewer ${reviewer} ${family}`);
  const source = await page.locator("[data-review-queue]").getAttribute("data-review-queue-source");
  if (source !== "event-log") fail(`queue source ${source}`);
  const text = await page.locator("[data-review-queue]").innerText();
  if (text.includes("MOCK")) fail("the live queue is labeled as a mock");
  console.log("each row is an evidence packet from the event log with the other-family reviewer");
}

async function a_same_family_review_stays_in_the_queue_and_shows_SameFamilyReview(page) {
  const row = page.locator('[data-review-queue-row="risk-wait"]');
  const rejection = row.locator('[data-queue-same-family="SameFamilyReview"]');
  if ((await rejection.count()) !== 1) fail("same-family rejection missing on risk-wait");
  const eventId = await rejection.getAttribute("data-queue-rejection");
  if (eventId !== "risk-wait-6") fail(`rejection event ${eventId}`);
  const lane = await page.locator('[data-lane="review"] [data-card-id="risk-wait"]').count();
  if (lane !== 1) fail("same-family review moved the card");
  console.log("a same-family review stays in the queue and shows SameFamilyReview");
}

async function an_empty_review_lane_shows_an_empty_queue_and_does_not_invent_a_verdict(page) {
  await openQueue(page);
  await page.waitForSelector("[data-review-queue-empty]");
  const count = await page.locator("[data-review-queue]").getAttribute("data-review-queue-count");
  if (count !== "0") fail(`empty queue count ${count}`);
  const text = await page.locator("[data-review-queue-empty]").innerText();
  if (text !== "No cards waiting for a cross-family review") fail(`empty text ${text}`);
  if ((await page.locator("[data-queue-request]").count()) !== 0) fail("empty queue offered a review");
  if (text.includes("PASS") || text.includes("MOCK")) fail("empty queue invented a verdict");
  console.log("an empty review lane shows an empty queue and does not invent a verdict");
}

async function request_review_from_the_queue_moves_the_card_to_qa_and_off_the_queue(page) {
  const button = page.locator('[data-queue-request="calm-clear"]');
  if ((await button.getAttribute("data-review-ready")) !== "yes") fail("queue request should be enabled");
  await button.click();
  await page.waitForSelector('[data-lane="qa"] [data-card-id="calm-clear"]', { timeout: 15000 });
  await page.waitForSelector('[data-review-queue-count="4"]');
  if ((await page.locator('[data-review-queue-row="calm-clear"]').count()) !== 0) {
    fail("calm-clear stayed on the queue after review");
  }
  const order = await page.locator("[data-review-queue]").getAttribute("data-review-queue-order");
  if (order !== "risk-wait,unknown-old,fail-clear,calm-long") fail(`order after review ${order}`);
  console.log("request review from the queue moves the card to QA and off the queue");
}

async function when_no_other_family_is_registered_the_queue_request_is_disabled(page) {
  await page.waitForSelector('[data-agents="1"]');
  await openQueue(page);
  await page.waitForSelector('[data-review-queue-row="solo"]');
  const button = page.locator('[data-queue-request="solo"]');
  if ((await button.isDisabled()) !== true) fail("queue request should be disabled");
  const title = await button.getAttribute("title");
  if (title !== "no reviewer from another model family") fail(`tooltip ${title}`);
  const reviewer = await page.locator('[data-queue-reviewer="none"]').innerText();
  if (reviewer !== "no reviewer from another model family") fail(`reviewer label ${reviewer}`);
  if ((await button.getAttribute("data-review-ready")) !== "no") fail("data-review-ready should be no");
  console.log("when no other family is registered the queue request is disabled");
}

await run("cargo", ["build", "-p", "jarvisd"]);

const browser = await chromium.launch();
const passRoot = mkdtempSync(path.join(os.tmpdir(), "jarvis-review-queue-"));
const prepared = prepare(passRoot);
const pass = await launch({
  root: passRoot,
  factory: prepared.factory,
  codex: prepared.codex,
  webPort: 4194,
  body: `${queueLog(prepared.repo).map((row) => JSON.stringify(row)).join("\n")}\n`,
});
try {
  if (pass.outcome?.rejections !== 1) fail(`expected one same-family rejection, got ${JSON.stringify(pass.outcome)}`);
  const page = await browser.newPage();
  await openBoard(page, 4194, pass.apiPort, "queue");
  await page.waitForSelector('[data-agents="2"]');
  await the_review_queue_ranks_in_review_cards_by_conflict_risk_then_gate_failures_then_longest_wait(page);
  await each_row_is_an_evidence_packet_from_the_event_log_with_the_other_family_reviewer(page);
  await a_same_family_review_stays_in_the_queue_and_shows_SameFamilyReview(page);
  const empty = await browser.newPage();
  await openBoard(empty, 4194, pass.apiPort, "emptyqueue");
  await an_empty_review_lane_shows_an_empty_queue_and_does_not_invent_a_verdict(empty);
  await empty.close();
  await request_review_from_the_queue_moves_the_card_to_qa_and_off_the_queue(page);
  await page.close();
} finally {
  stop(pass.daemon);
  stop(pass.web);
}

const noneRoot = mkdtempSync(path.join(os.tmpdir(), "jarvis-review-queue-none-"));
const nonePrepared = prepare(noneRoot);
const none = await launch({
  root: noneRoot,
  factory: nonePrepared.factory,
  codex: nonePrepared.codex,
  agents: "claude-code",
  webPort: 4195,
  body: `${oneReviewLog(nonePrepared.repo).map((row) => JSON.stringify(row)).join("\n")}\n`,
});
try {
  const page = await browser.newPage();
  await openBoard(page, 4195, none.apiPort, "queue");
  await when_no_other_family_is_registered_the_queue_request_is_disabled(page);
  await page.close();
} finally {
  stop(none.daemon);
  stop(none.web);
  await browser.close();
}
