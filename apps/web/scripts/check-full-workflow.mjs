/**
 * End-to-end full-process verification across Agent Builder, 2D Visual Workflow Canvas,
 * Backlog triage (Board + List + Inspector), full card lifecycle through Merged, and all IDE views.
 */
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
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
      // Server still booting.
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function git(repo, args) {
  const result = spawnSync("git", ["-C", repo, ...args], { encoding: "utf8" });
  if (result.status !== 0) throw new Error(result.stderr || result.stdout);
  return result.stdout.trim();
}

execFileSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-full-workflow-"));
const repo = path.join(root, "repo");
const data = path.join(root, "data");
mkdirSync(path.join(repo, "openspec/changes"), { recursive: true });
spawnSync("git", ["init", "-b", "main", repo], { stdio: "ignore" });
git(repo, ["config", "user.email", "dev@example.com"]);
git(repo, ["config", "user.name", "Jarvis Dev"]);
git(repo, ["config", "commit.gpgsign", "false"]);
writeFileSync(path.join(repo, "openspec/changes/full-flow.md"), "# Full workflow\n");
writeFileSync(path.join(repo, "README.md"), "base\n");
git(repo, ["add", "."]);
git(repo, ["commit", "-m", "base"]);
const base = git(repo, ["rev-parse", "HEAD"]);

// Real local CLI binary for the agent PTY: writes a file in the worktree, then waits for input.
const fakeClaude = path.join(root, "fake-claude");
writeFileSync(
  fakeClaude,
  `#!/usr/bin/env python3
import os, sys, time
from pathlib import Path
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
Path("feature.txt").write_text("implemented by live agent\\n")
print("Allow command? [y/N]", flush=True)
try:
    line = sys.stdin.readline()
    print(f"received: {line.strip()}", flush=True)
except Exception:
    pass
parent = os.getppid()
while os.getppid() == parent:
    time.sleep(0.2)
`,
);
chmodSync(fakeClaude, 0o755);

const ghServer = http.createServer((req, res) => {
  req.resume();
  req.on("end", () => {
    const body = JSON.stringify({
      sha: "mergedsha123456",
      merged: true,
      message: "Pull Request successfully merged",
    });
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(body);
  });
});
const ghPort = await new Promise((resolve) => {
  ghServer.listen(0, "127.0.0.1", () => {
    const addr = ghServer.address();
    resolve(typeof addr === "object" && addr ? addr.port : 0);
  });
});

const apiPort = await freePort();
const webPort = await freePort();

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", data],
  {
    cwd: repoRoot,
    env: {
      ...process.env,
      JARVIS_AGENTS: "claude-code,codex",
      JARVIS_CLAUDE_BIN: fakeClaude,
      JARVIS_ORG_TOKENS: "dev=amaris",
      JARVIS_GITHUB_API: `http://127.0.0.1:${ghPort}`,
      JARVIS_GITHUB_TOKEN: "test-token",
    },
    stdio: "ignore",
  },
);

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

async function postEvent(cardId, seq, kind) {
  const response = await fetch(`http://127.0.0.1:${apiPort}/v1/events`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      authorization: "Bearer dev",
    },
    body: JSON.stringify({
      id: `full-${cardId}-${seq}`,
      seq,
      ts_ms: Date.now() + seq,
      org_id: "amaris",
      project_id: "fullflow",
      card_id: cardId,
      agent_id: "claude-code",
      kind,
    }),
  });
  if (!response.ok) {
    fail(`POST /v1/events failed (${response.status}): ${await response.text()}`);
  }
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/board`), viteDied]);

  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 920 } });
  const pageErrors = [];
  page.on("pageerror", (err) => pageErrors.push(err.message));

  // 1. Build a custom agent in Agent Builder Studio (/roster) and verify persistence + Factory dock availability.
  await page.goto(`http://127.0.0.1:${webPort}/roster?project=fullflow`);
  await page.waitForSelector('[data-page="agent-roster"][data-status="ready"]');
  await page.locator('[data-agent-preset="backend"]').click();
  await page.locator("[data-hire-name]").fill("Release Guard");
  await page.locator("[data-hire-avatar]").fill("RG");
  await page.locator("[data-hire-submit]").click();
  await page.waitForSelector("[data-hire-success]");
  await page.waitForSelector('[data-hired-agent="release-guard"]');

  await page.reload();
  await page.waitForSelector('[data-hired-agent="release-guard"]');
  pass("Agent Builder hires and persists custom agent via POST /v1/registry/agents");

  // 2. Navigate to Factory 2D visual workflow canvas, drag custom agent, move node, wire ports, save, reload, disconnect & delete.
  const streamUrl = `ws://127.0.0.1:${apiPort}`;
  await page.goto(
    `http://127.0.0.1:${webPort}/factory?project=fullflow&stream=${encodeURIComponent(streamUrl)}`,
  );
  await page.waitForSelector('[data-agent-id="release-guard"][data-agent-source="hired"]');
  await page.locator('[data-template-id="bug-fix-loop"]').click();
  await page.waitForSelector('[data-workflow-template="bug-fix-loop"]');

  // Drag custom hired agent onto 2D canvas.
  const dropCanvas = page.locator("[data-drop-canvas]");
  await dropCanvas.scrollIntoViewIfNeeded();
  await page
    .locator('[data-agent-id="release-guard"]')
    .dragTo(dropCanvas, { targetPosition: { x: 140, y: 210 } });
  const customNode = page.locator('[data-workflow-node][data-agent-id="release-guard"]');
  await customNode.waitFor();
  const customNodeId = await customNode.getAttribute("data-workflow-node");
  if (!customNodeId) fail("custom agent node had no id");

  // Visually drag node by its drag handle bar to new (x, y) coordinates.
  const startX = Number(await customNode.getAttribute("data-node-x"));
  const startY = Number(await customNode.getAttribute("data-node-y"));
  const handle = page.locator(`[data-node-drag="${customNodeId}"]`);
  const handleBox = await handle.boundingBox();
  if (!handleBox) fail("missing drag handle bounding box");
  await page.mouse.move(handleBox.x + handleBox.width / 2, handleBox.y + handleBox.height / 2);
  await page.mouse.down();
  await page.mouse.move(handleBox.x + handleBox.width / 2 + 120, handleBox.y + handleBox.height / 2 + 70, {
    steps: 8,
  });
  await page.mouse.up();
  await page.waitForFunction(
    ({ id, oldX, oldY }) => {
      const el = document.querySelector(`[data-workflow-node="${id}"]`);
      if (!el) return false;
      const nx = Number(el.getAttribute("data-node-x"));
      const ny = Number(el.getAttribute("data-node-y"));
      return Math.abs(nx - oldX) >= 40 && Math.abs(ny - oldY) >= 25;
    },
    { id: customNodeId, oldX: startX, oldY: startY },
  );
  const movedX = Number(await customNode.getAttribute("data-node-x"));
  const movedY = Number(await customNode.getAttribute("data-node-y"));

  // Visually drag a wire from customNode output port -> ship input port.
  const outPort = page.locator(`[data-port-out="${customNodeId}"]`);
  const inPort = page.locator('[data-port-in="ship"]');
  const outBox = await outPort.boundingBox();
  const inBox = await inPort.boundingBox();
  if (!outBox || !inBox) fail("missing port bounding box for drag-to-connect");
  await page.mouse.move(outBox.x + outBox.width / 2, outBox.y + outBox.height / 2);
  await page.mouse.down();
  await page.mouse.move(inBox.x + inBox.width / 2, inBox.y + inBox.height / 2, { steps: 10 });
  await page.mouse.up();
  const draggedWire = page.locator(`[data-workflow-edge][data-edge-from="${customNodeId}"][data-edge-to="ship"]`);
  await draggedWire.waitFor();

  // Exercise zoom & save + reload persistence.
  await page.locator("[data-zoom-out]").click();
  await page.waitForSelector('[data-zoom-level="85"]');
  await page.locator("[data-zoom-in]").click();
  await page.waitForSelector('[data-zoom-level="100"]');

  await page.locator("[data-save]").click();
  await page.waitForSelector('[data-saved-version="1"]');
  await page.reload();
  await page.waitForSelector(`[data-workflow-node="${customNodeId}"][data-node-x="${movedX}"][data-node-y="${movedY}"]`);
  await page.waitForSelector(`[data-workflow-edge][data-edge-from="${customNodeId}"][data-edge-to="ship"]`);

  // Click wire to disconnect, then remove node from Node Inspector.
  const wireId = await page
    .locator(`[data-workflow-edge][data-edge-from="${customNodeId}"][data-edge-to="ship"]`)
    .getAttribute("data-workflow-edge");
  await page.locator(`[data-workflow-edge="${wireId}"]`).click({ force: true });
  await page.waitForFunction(
    (id) => document.querySelector(`[data-workflow-edge="${id}"]`) === null,
    wireId,
  );
  await page.locator(`[data-workflow-node="${customNodeId}"] button`).click();
  await page.locator(`[data-remove-node="${customNodeId}"]`).click();
  await page.waitForFunction(
    (id) => document.querySelector(`[data-workflow-node="${id}"]`) === null,
    customNodeId,
  );
  pass("2D Visual Workflow Canvas supports custom agent drop, node drag-move, port drag-wire, zoom, save/reload, disconnect, and node deletion");

  // 3. Backlog triage (Board + List + Inspector) & Full Lifecycle: Idea -> Specced -> Ready -> Working -> Live Diff/PTY -> Needs You Approve -> Review -> QA -> CI -> Approve Merge -> Merged.
  const boardParams = new URLSearchParams({
    project: "fullflow",
    repo,
    base,
    stream: streamUrl,
  });
  await page.goto(`http://127.0.0.1:${webPort}/board?${boardParams}`);
  await page.waitForSelector('[data-empty="board"]');

  // Capture 2 backlog ideas.
  await page.locator("h1").click();
  await page.keyboard.press("n");
  await page.locator("[data-idea-title]").fill("Ship visual workflow");
  await page.locator("[data-new-idea] button").click();
  await page.waitForSelector('[data-card-id="ship-visual-workflow"]');

  await page.keyboard.press("n");
  await page.locator("[data-idea-title]").fill("Drop outdated flag");
  await page.locator("[data-new-idea] button").click();
  await page.waitForSelector('[data-card-id="drop-outdated-flag"]');

  // Filter Backlog + switch to Macro List view -> drop one idea & spec-approve the other via Inspector!
  await page.locator('[data-triage="backlog"]').click();
  await page.locator('[data-view-mode="list"]').click();
  await page.waitForSelector('[data-list-card="ship-visual-workflow"]');
  await page.waitForSelector('[data-list-card="drop-outdated-flag"]');
  await page
    .locator('[data-list-card="drop-outdated-flag"] button', { hasText: "Drop" })
    .click();
  await page.waitForFunction(
    () => document.querySelector('[data-list-card="drop-outdated-flag"]') === null,
  );

  await page
    .locator('[data-list-card="ship-visual-workflow"] button', { hasText: "Spec & approve" })
    .click();
  await page.waitForSelector('[data-inspector="ship-visual-workflow"]');
  await page.locator('[data-inspector-spec-ref="ship-visual-workflow"]').fill("openspec/changes/full-flow.md");
  await page.locator('[data-inspector-touched-paths="ship-visual-workflow"]').fill("feature.txt");
  await page.locator('[data-inspector-approve-spec="ship-visual-workflow"]').click();
  await page.waitForSelector('[data-inspector-lane="specced"]');

  // Switch back to Board + All filter, verify Dropped + Specced lanes, mark ready, start Claude Code!
  await page.locator('[data-triage="all"]').click();
  await page.locator('[data-view-mode="board"]').click();
  await page.waitForSelector('[data-lane="dropped"] [data-card-id="drop-outdated-flag"]');
  await page.waitForSelector('[data-lane="specced"] [data-card-id="ship-visual-workflow"]');

  // Drag Specced -> Ready via real drag-and-drop!
  await page
    .locator('[data-drag-handle="ship-visual-workflow"]')
    .dragTo(page.locator('[data-lane="ready"]'));
  await page.waitForSelector('[data-lane="ready"] [data-card-id="ship-visual-workflow"]');

  // Start real agent process (writes feature.txt and emits permission prompt).
  await page.locator('[data-start-claude="ship-visual-workflow"]').click();
  await page.waitForSelector('[data-lane="needs_you"] [data-card-id="ship-visual-workflow"]', {
    timeout: 12_000,
  });

  // Verify live diff appears in Inspector!
  await page.locator('[data-tab="diff"]').click();
  await page.waitForFunction(() => {
    const diff = document.querySelector("[data-diff]")?.textContent ?? "";
    return diff.includes("implemented by live agent");
  });

  // Answer Needs You prompt from the board -> resumes Working!
  await page.locator('[data-answer-approve="ship-visual-workflow"]').click();
  await page.waitForSelector('[data-lane="working"] [data-card-id="ship-visual-workflow"]', {
    timeout: 8_000,
  });

  // Fetch current max seq for card so we advance cleanly through Review -> QA -> Ready to merge -> Merged.
  const inspRes = await fetch(
    `http://127.0.0.1:${apiPort}/v1/cards/ship-visual-workflow/inspector?project_id=fullflow`,
  );
  const inspBody = await inspRes.json();
  let seq = Math.max(...inspBody.events.map((e) => e.seq));

  await postEvent("ship-visual-workflow", ++seq, { type: "agent_finished" });
  await postEvent("ship-visual-workflow", ++seq, {
    type: "gate_result",
    gate: "cargo-test",
    passed: true,
    evidence: "exit 0",
  });
  await page.waitForSelector('[data-lane="review"] [data-card-id="ship-visual-workflow"]');

  await postEvent("ship-visual-workflow", ++seq, {
    type: "review_verdict",
    family: "open_ai",
    passed: true,
    head_sha: base,
  });
  await page.waitForSelector('[data-lane="qa"] [data-card-id="ship-visual-workflow"]');

  await postEvent("ship-visual-workflow", ++seq, {
    type: "qa_result",
    passed: true,
    evidence: "playwright green",
  });
  await postEvent("ship-visual-workflow", ++seq, {
    type: "pr_opened",
    number: 42,
    url: "https://github.com/acme/repo/pull/42",
  });
  await postEvent("ship-visual-workflow", ++seq, {
    type: "ci_result",
    passed: true,
    url: "https://ci.example/1",
  });
  await page.waitForSelector('[data-approve-merge="ship-visual-workflow"]');
  await page.locator('[data-approve-merge="ship-visual-workflow"]').click();
  await page.waitForSelector('[data-lane="merged"] [data-card-id="ship-visual-workflow"]');
  pass("Full Backlog triage & end-to-end card lifecycle works from Idea through Live Agent, Diff, Needs-You Approve, Cross-Family Review, QA, CI, and Merge");

  // 4. Smoke-verify every remaining IDE mode renders cleanly with zero runtime page errors.
  const routes = [
    "/control-room",
    "/studio?project=fullflow",
    "/lessons?project=fullflow",
    "/registry",
    "/audit",
    "/settings?project=fullflow",
    "/crash-bundle?project=fullflow",
    "/universe?universe=1&project=fullflow",
    "/codemirror?lines=200",
  ];
  for (const route of routes) {
    await page.goto(`http://127.0.0.1:${webPort}${route}`, { waitUntil: "domcontentloaded" });
    await page.waitForSelector("[data-app-shell]");
    await page.waitForTimeout(250);
  }
  if (pageErrors.length > 0) {
    fail(`unhandled page errors across IDE routes: ${pageErrors.join(" | ")}`);
  }
  pass("All 12 IDE modes load cleanly with zero unhandled runtime errors");

  await browser.close();
} finally {
  daemon.kill();
  web.kill();
  ghServer.close();
}
