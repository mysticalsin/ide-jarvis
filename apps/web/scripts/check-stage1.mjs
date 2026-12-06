/**
 * US-023 Stage 1 gate. PASS lines are criteria this run actually met.
 * A missing Claude or Codex login is a MOCK stand-in and is not a PASS.
 * Set JARVIS_STAGE1_EVIDENCE to a directory to write the recorded run there.
 */
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const PROJECT = "stage1-gate";

const CRITERIA = {
  recorded:
    "Recorded run (screen capture plus event log) of: create project, connect a repo, two ideas to specs, Claude Code on one card and Codex on the other in separate worktrees, a permission prompt answered from the board, gates run, cross-family review, merge approved",
  replay: "Event log replays to the same final board through `jarvisctl board`",
  issues: "KNOWN_ISSUES.md lists every failure seen during the run",
};

const FAILURES = [
  "claude and codex are not installed and no login is available. The run used MOCK stand-in binaries. Terminals print MOCK. These are not Claude Code or Codex sessions.",
  "The board has no Approve, Deny, or Reply control. US-014 is not on jarvis/stage-1. Typing into the inspector terminal delivered y to the PTY. No agent_needs_input or agent_resumed event was stored, and the card stayed in Working.",
  "sidecars/t4/server emits session.started only. No agent_finished was stored, so gates.json in the worktree was not run. No gate_result event exists.",
  "Cross-family review was refused because the card is not In review.",
  "Merge approval was refused because the card is not Ready to merge. No pull request was opened.",
  "mysticalsin/software-factory is not readable from this session. Factory sync reports factory not connected. No factory ticket is on the board.",
  "The inspector shows \"terminal attach failed\" above a terminal that still contains the MOCK session. React StrictMode mounts the socket twice, and the first close leaves that error on screen.",
];

function fail(detail) {
  console.error(`FAIL: ${detail}`);
  process.exitCode = 1;
  throw new Error(detail);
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

function git(repo, args) {
  const result = spawnSync("git", ["-C", repo, ...args], { encoding: "utf8" });
  if (result.status !== 0) throw new Error(result.stderr || result.stdout);
  return result.stdout.trim();
}

function writeStandIn(file) {
  writeFileSync(
    file,
    `#!/usr/bin/env python3
import os, sys
label = sys.argv[1] if len(sys.argv) > 1 else "agent"
if sys.argv[1:3] == ["auth", "status"]:
    print("MOCK stand-in auth status", flush=True)
    sys.exit(0)
transcript = os.environ.get("MOCK_TRANSCRIPT", "")
def say(line):
    print(line, flush=True)
    if transcript:
        with open(transcript, "a", encoding="utf-8") as handle:
            handle.write(line + "\\n")
say(f"MOCK stand-in for {label}")
say("This process is not Claude Code and not Codex.")
with open("stand-in-edited.txt", "w", encoding="utf-8") as handle:
    handle.write("MOCK\\n")
say("[y/n]")
answer = sys.stdin.readline().strip()
say(f"MOCK received: {answer}")
`,
  );
  chmodSync(file, 0o755);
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
    await new Promise((resolve) => setTimeout(resolve, 80));
  }
}

function laneIds(board, lane) {
  const column = board.lanes.find((item) => item.lane === lane);
  return (column?.cards ?? []).map((card) => card.id);
}

function kindsFor(events, cardId) {
  return events.filter((event) => event.card_id === cardId).map((event) => event.kind.type);
}

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-stage1-"));
const repo = path.join(root, "repo");
const dataDir = path.join(root, "data");
mkdirSync(path.join(repo, "openspec/changes"), { recursive: true });
writeFileSync(path.join(repo, "openspec/changes/claude-card.md"), "# Claude card\n");
writeFileSync(path.join(repo, "openspec/changes/codex-card.md"), "# Codex card\n");
writeFileSync(
  path.join(repo, "gates.json"),
  JSON.stringify({
    commands: [{ id: "echo-ok", argv: ["echo", "stage1"], advisory: false }],
  }),
);
writeFileSync(path.join(repo, "README"), "base\n");
spawnSync("git", ["init", "-b", "main", repo], { stdio: "ignore" });
git(repo, ["config", "user.email", "dev@example.com"]);
git(repo, ["config", "user.name", "Dev"]);
git(repo, ["config", "commit.gpgsign", "false"]);
git(repo, ["add", "."]);
git(repo, ["commit", "-m", "base"]);
const base = git(repo, ["rev-parse", "HEAD"]);

const claudeBin = path.join(root, "claude-stand-in");
const codexBin = path.join(root, "codex-stand-in");
const claudeTranscript = path.join(root, "claude-transcript.txt");
const codexTranscript = path.join(root, "codex-transcript.txt");
writeStandIn(claudeBin);
writeStandIn(codexBin);

const apiPort = await freePort();
const webPort = await freePort();
execFileSync("cargo", ["build", "-p", "jarvisd", "-p", "jarvisctl"], {
  cwd: repoRoot,
  stdio: "inherit",
});

const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  env: {
    ...process.env,
    JARVIS_CLAUDE_BIN: claudeBin,
    JARVIS_CODEX_BIN: codexBin,
    MOCK_TRANSCRIPT: "",
    PATH: "/usr/bin:/bin",
  },
  stdio: "ignore",
});
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: "ignore",
});

function api(method, pathname, body) {
  return fetch(`http://127.0.0.1:${apiPort}${pathname}`, {
    method,
    headers: body ? { "content-type": "application/json" } : undefined,
    body,
  });
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk(`http://127.0.0.1:${webPort}/board`);
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const params = new URLSearchParams({
    project: PROJECT,
    repo,
    base,
    stream: `ws://127.0.0.1:${apiPort}`,
  });
  await page.goto(`http://127.0.0.1:${webPort}/board?${params}`);
  await page.locator("h1").click();

  async function captureIdea(title) {
    await page.keyboard.press("n");
    await page.locator("[data-idea-title]").fill(title);
    await page.locator("[data-new-idea] button").click();
    const id = title.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
    await page.waitForSelector(`[data-title="${title}"]`);
    return id;
  }

  const claudeId = await captureIdea("Claude card");
  const codexId = await captureIdea("Codex card");
  if (claudeId !== "claude-card" || codexId !== "codex-card") {
    fail(`card ids were ${claudeId} and ${codexId}`);
  }

  for (const id of [claudeId, codexId]) {
    await page.locator(`[data-spec-ref="${id}"]`).fill(`openspec/changes/${id}.md`);
    await page.locator(`[data-spec-size="${id}"]`).selectOption("M");
    await page.locator(`[data-approve-spec="${id}"]`).click();
    await page.waitForSelector(`[data-lane="specced"] [data-card-id="${id}"]`);
    await page.locator(`[data-mark-ready="${id}"]`).click();
    await page.waitForSelector(`[data-lane="ready"] [data-card-id="${id}"]`);
  }

  await page.locator(`[data-start-claude="${claudeId}"]`).click();
  await page.waitForSelector(`[data-lane="working"] [data-card-id="${claudeId}"]`, { timeout: 8000 });

  const codexStart = await api(
    "POST",
    `/v1/cards/${codexId}/start`,
    JSON.stringify({
      agent_id: "codex",
      project_id: PROJECT,
      org_id: "amaris",
      repo_id: "stage1",
      repo_path: repo,
      slug: codexId,
      base_commit: base,
    }),
  );
  if (codexStart.status !== 201) fail(`codex start ${codexStart.status} ${await codexStart.text()}`);
  await page.waitForSelector(`[data-lane="working"] [data-card-id="${codexId}"]`, { timeout: 8000 });

  const boardBefore = await (await api("GET", `/v1/projects/${PROJECT}/board`)).json();
  if (boardBefore.factory_status !== "factory not connected") {
    fail(`factory status ${boardBefore.factory_status}`);
  }
  const factory = await api(
    "POST",
    "/v1/factory/sync",
    JSON.stringify({ org_id: "amaris", project_id: PROJECT }),
  );
  const factoryBody = await factory.json();
  if (factoryBody.connected !== false || factoryBody.error !== "factory not connected") {
    fail(`factory sync ${JSON.stringify(factoryBody)}`);
  }

  await page.locator(`[data-card-id="${claudeId}"]`).click();
  await page.waitForSelector("[data-inspector='claude-card']");
  await page.locator("[data-tab='terminal']").click();
  await page.waitForSelector("[data-terminal]");
  const terminalId = await page.locator("[data-terminal]").getAttribute("data-terminal");
  if (!terminalId) fail("inspector has no terminal");

  const transcript = await readTerminal(apiPort, terminalId, "[y/n]");
  if (!transcript.includes("MOCK stand-in for claude-code") || !transcript.includes("[y/n]")) {
    fail(`claude terminal did not show the MOCK prompt: ${transcript}`);
  }
  await page.locator(".xterm-screen").click();
  await page.keyboard.type("y");
  await page.keyboard.press("Enter");
  const answered = await readTerminal(apiPort, terminalId, "MOCK received: y");
  if (!answered.includes("MOCK received: y")) {
    fail(`board terminal did not receive y: ${answered}`);
  }

  const review = await api("POST", `/v1/cards/${claudeId}/review`, JSON.stringify({ project_id: PROJECT }));
  const reviewText = await review.text();
  if (review.status !== 409) fail(`review ${review.status} ${reviewText}`);
  const merge = await api(
    "POST",
    `/v1/cards/${claudeId}/merge`,
    JSON.stringify({ project_id: PROJECT, by: "tony" }),
  );
  const mergeText = await merge.text();
  if (merge.status !== 409) fail(`merge ${merge.status} ${mergeText}`);

  const board = await (await api("GET", `/v1/projects/${PROJECT}/board`)).json();
  const working = laneIds(board, "working").sort();
  if (working.join() !== "claude-card,codex-card") fail(`working lanes ${working}`);
  if ((board.factory_tickets ?? []).length !== 0) fail("factory tickets appeared without a checkout");
  const permissionButtons = await page.locator("button", { hasText: /Approve|Deny|Reply/ }).count();
  if (permissionButtons !== 0) fail("unexpected permission controls");

  const evidenceDir = process.env.JARVIS_STAGE1_EVIDENCE;
  let shotBoard = "";
  let shotInspector = "";

  const events = exportEvents(dataDir);
  const expected = ["idea_captured", "spec_approved", "task_ready", "agent_started"];
  for (const card of ["claude-card", "codex-card"]) {
    const kinds = kindsFor(events, card);
    if (kinds.join() !== expected.join()) fail(`${card} kinds ${kinds}`);
  }
  const forbidden = ["agent_needs_input", "agent_resumed", "agent_finished", "gate_result", "review_verdict", "merge_approved", "merged"];
  for (const event of events) {
    if (forbidden.includes(event.kind.type)) fail(`unexpected event ${event.kind.type}`);
  }
  const replayPath = path.join(root, "events.jsonl");
  writeFileSync(replayPath, events.map((event) => JSON.stringify(event)).join("\n") + "\n");
  const now = String(Math.max(...events.map((event) => event.ts_ms)));
  const ctl = execFileSync(path.join(repoRoot, "target/debug/jarvisctl"), ["board", replayPath, "--now", now, "--json"], {
    encoding: "utf8",
  });
  const replay = JSON.parse(ctl);
  for (const card of ["claude-card", "codex-card"]) {
    if (replay.cards[card].lane !== "working") fail(`jarvisctl lane ${card} ${replay.cards[card].lane}`);
    const httpLane = board.lanes.find((column) => column.cards.some((item) => item.id === card));
    if (!httpLane || httpLane.lane !== replay.cards[card].lane) fail(`board lane drifted for ${card}`);
  }
  pass(CRITERIA.replay);
  const issues = readFileSync(path.join(repoRoot, "KNOWN_ISSUES.md"), "utf8");
  for (const failure of FAILURES) {
    if (!issues.includes(failure)) fail(`KNOWN_ISSUES.md is missing: ${failure}`);
  }
  pass(CRITERIA.issues);
  const claudeStarted = events.find((event) => event.card_id === "claude-card" && event.kind.type === "agent_started");
  const codexStarted = events.find((event) => event.card_id === "codex-card" && event.kind.type === "agent_started");
  if (claudeStarted.kind.family !== "anthropic" || codexStarted.kind.family !== "open_ai") {
    fail(`families ${claudeStarted.kind.family} ${codexStarted.kind.family}`);
  }
  if (claudeStarted.kind.workspace.path === codexStarted.kind.workspace.path) fail("worktrees are not separate");
  for (const event of [claudeStarted, codexStarted]) {
    const edited = path.join(event.kind.workspace.path, "stand-in-edited.txt");
    if (readFileSync(edited, "utf8") !== "MOCK\n") fail(`worktree file ${edited}`);
    if (!readFileSync(path.join(event.kind.workspace.path, "gates.json"), "utf8").includes("echo-ok")) {
      fail("gates.json missing from worktree");
    }
  }

  const codexTerminal = await codexTerminalText(apiPort, codexId);
  if (!codexTerminal.includes("MOCK stand-in for codex")) fail(`codex terminal ${codexTerminal}`);

  if (evidenceDir) {
    mkdirSync(evidenceDir, { recursive: true });
    shotBoard = path.join(evidenceDir, "board.png");
    shotInspector = path.join(evidenceDir, "inspector-claude.png");
    await page.screenshot({ path: shotBoard, fullPage: true });
    await page.locator("[data-inspector='claude-card']").screenshot({ path: shotInspector });
    const jsonl = events.map((event) => JSON.stringify(event)).join("\n") + "\n";
    const eventsPath = path.join(evidenceDir, "events.jsonl");
    writeFileSync(eventsPath, jsonl);
    writeFileSync(path.join(evidenceDir, "board.json"), JSON.stringify(board, null, 2) + "\n");
    writeFileSync(path.join(evidenceDir, "terminal-claude.txt"), answered);
    writeFileSync(path.join(evidenceDir, "terminal-codex.txt"), codexTerminal);
    const text = execFileSync(path.join(repoRoot, "target/debug/jarvisctl"), ["board", eventsPath, "--now", now, "--json"], {
      encoding: "utf8",
    });
    const plain = execFileSync(path.join(repoRoot, "target/debug/jarvisctl"), ["board", eventsPath, "--now", now], {
      encoding: "utf8",
    });
    writeFileSync(path.join(evidenceDir, "jarvisctl.json"), text);
    writeFileSync(path.join(evidenceDir, "jarvisctl.txt"), plain);
    const report = {
      story: "US-023",
      criteria_passed: false,
      project_id: PROJECT,
      repo_connected: repo,
      base_commit: base,
      screen_capture: [path.basename(shotBoard), path.basename(shotInspector)],
      failures: FAILURES,
      review_status: review.status,
      review_body: reviewText,
      merge_status: merge.status,
      merge_body: mergeText,
      factory: factoryBody,
      permission_buttons: permissionButtons,
      note: "Exit 0 means the record matches the daemon. It does not mean US-023 passed.",
    };
    writeFileSync(path.join(evidenceDir, "report.json"), JSON.stringify(report, null, 2) + "\n");
  }

  if (process.env.JARVIS_STAGE1_EVIDENCE) {
    console.log("RECORDED: screen capture and event log written. Compound run is not a PASS.");
    console.log(`FAIL: ${CRITERIA.recorded}`);
  } else {
    console.log("CHECKED: stage 1 path without writing evidence. Compound run is not a PASS.");
    console.log(`FAIL: ${CRITERIA.recorded}`);
  }
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}

function exportEvents(dataDir) {
  const db = path.join(dataDir, "events.sqlite");
  const raw = execFileSync("sqlite3", [db, "SELECT body FROM events ORDER BY card_id, seq;"], { encoding: "utf8" });
  return raw
    .split("\n")
    .filter((line) => line.trim())
    .map((line) => JSON.parse(line));
}

async function readTerminal(port, terminalId, marker) {
  const socket = new WebSocket(`ws://127.0.0.1:${port}/v1/terminals/${terminalId}/attach`);
  socket.binaryType = "arraybuffer";
  let text = "";
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => resolve(), 5000);
    socket.addEventListener("message", (event) => {
      const data = event.data;
      if (data instanceof ArrayBuffer) text += Buffer.from(data).toString("utf8");
      else if (typeof data === "string") text += data;
      else if (data instanceof Uint8Array) text += Buffer.from(data).toString("utf8");
      if (text.includes(marker)) {
        clearTimeout(timer);
        resolve();
      }
    });
    socket.addEventListener("error", () => {
      clearTimeout(timer);
      reject(new Error("terminal socket failed"));
    });
  });
  socket.close();
  return text;
}

async function codexTerminalText(port, cardId) {
  const inspector = await (await api("GET", `/v1/cards/${cardId}/inspector?project_id=${PROJECT}`)).json();
  if (!inspector.terminal_id) fail("codex has no terminal");
  return readTerminal(port, inspector.terminal_id, "MOCK stand-in for codex");
}
