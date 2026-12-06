// Merge approval 409 UX when the card is still Working.
//
// A card that never left Working has no Approve merge button, and the API
// returns 409 naming that lane. A card that was Ready to merge can go back to
// Working (red CI) while the board is still showing the button. The click
// hits the real daemon. The board then says the card is still Working and
// does not print the raw JSON. The card stays in Working.

import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const SENTENCE = "Merge refused. This card is still Working.";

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

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // still starting
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function event(card, seq, kind) {
  return JSON.stringify({
    id: `${card}-${seq}`,
    seq,
    ts_ms: seq,
    org_id: "amaris",
    project_id: "merge409",
    card_id: card,
    kind,
  });
}

function workingLog(card) {
  const kinds = [
    { type: "idea_captured", title: card },
    { type: "spec_approved", spec_ref: "openspec/changes/merge", size: "s" },
    { type: "task_ready" },
    {
      type: "agent_started",
      family: "anthropic",
      workspace: { kind: "worktree", path: "/tmp/merge" },
      branch: "jarvis/merge",
    },
  ];
  return `${kinds.map((kind, index) => event(card, index + 1, kind)).join("\n")}\n`;
}

function readyLog(card) {
  const kinds = [
    { type: "idea_captured", title: card },
    { type: "spec_approved", spec_ref: "openspec/changes/merge", size: "s" },
    { type: "task_ready" },
    {
      type: "agent_started",
      family: "anthropic",
      workspace: { kind: "worktree", path: "/tmp/merge" },
      branch: "jarvis/merge",
    },
    { type: "agent_finished" },
    { type: "review_verdict", family: "open_ai", passed: true, head_sha: "head" },
    { type: "qa_result", passed: true, evidence: "qa" },
    { type: "pr_opened", number: 7, url: "https://github.com/acme/sandbox/pull/7" },
    { type: "ci_result", passed: true },
  ];
  return `${kinds.map((kind, index) => event(card, index + 1, kind)).join("\n")}\n`;
}

function laneOf(board, cardId) {
  for (const column of board.lanes ?? []) {
    if ((column.cards ?? []).some((card) => card.id === cardId)) return column.lane;
  }
  return "";
}

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/board/merge-refusal.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`merge refusal message checks exited ${unit.status}`);

await new Promise((resolve, reject) => {
  const child = spawn("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
  child.on("exit", (code) => (code === 0 ? resolve() : reject(new Error(`cargo build exited ${code}`))));
});

const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-merge-409-"));
const apiPort = await freePort();
const webPort = await freePort();
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { cwd: repoRoot, stdio: "ignore" },
);
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);

async function importLog(body) {
  const response = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/merge409/import`, {
    method: "POST",
    body,
  });
  if (!response.ok) fail(`import failed: ${response.status} ${await response.text()}`);
}

let browser;
try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await importLog(workingLog("still-working"));
  await importLog(readyLog("stale"));
  const before = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/merge409/board`);
  const beforeBoard = await before.json();
  if (laneOf(beforeBoard, "still-working") !== "working") {
    fail(`still-working started in ${laneOf(beforeBoard, "still-working")}`);
  }
  if (laneOf(beforeBoard, "stale") !== "ready_to_merge") {
    fail(`stale started in ${laneOf(beforeBoard, "stale")}`);
  }
  const direct = await fetch(`http://127.0.0.1:${apiPort}/v1/cards/still-working/merge`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ project_id: "merge409", by: "tony" }),
  });
  const directBody = await direct.json();
  if (direct.status !== 409 || directBody.lane !== "working" || directBody.error !== SENTENCE) {
    fail(`direct Working merge was ${direct.status} ${JSON.stringify(directBody)}`);
  }
  const afterDirect = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/merge409/board`);
  const afterDirectBoard = await afterDirect.json();
  if (laneOf(afterDirectBoard, "still-working") !== "working") {
    fail("direct 409 moved the Working card");
  }
  console.log(
    "PASS Given a card still in Working, when merge approval is requested, then the response is 409 and the card stays in Working",
  );

  await waitForOk(`http://127.0.0.1:${webPort}/board`);
  browser = await chromium.launch();
  const page = await browser.newPage();
  await page.addInitScript(() => {
    const native = window.WebSocket;
    window.__holdJarvisStream = false;
    function HeldSocket(url, protocols) {
      const socket = protocols === undefined ? new native(url) : new native(url, protocols);
      socket.addEventListener("message", (event) => {
        if (window.__holdJarvisStream) event.stopImmediatePropagation();
      });
      return socket;
    }
    HeldSocket.CONNECTING = native.CONNECTING;
    HeldSocket.OPEN = native.OPEN;
    HeldSocket.CLOSING = native.CLOSING;
    HeldSocket.CLOSED = native.CLOSED;
    window.WebSocket = HeldSocket;
  });
  await page.goto(
    `http://127.0.0.1:${webPort}/board?project=merge409&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector('[data-lane="ready_to_merge"] [data-approve-merge="stale"]');
  if ((await page.locator('[data-approve-merge="still-working"]').count()) !== 0) {
    fail("Approve merge is offered while the card is still Working");
  }
  console.log("PASS A card that is still Working does not offer Approve merge");

  await page.evaluate(() => {
    window.__holdJarvisStream = true;
  });
  await importLog(`${event("stale", 10, { type: "ci_result", passed: false })}\n`);
  const moved = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/merge409/board`);
  const movedBoard = await moved.json();
  if (laneOf(movedBoard, "stale") !== "working") {
    fail(`red CI left stale in ${laneOf(movedBoard, "stale")}`);
  }
  if ((await page.locator('[data-approve-merge="stale"]').count()) !== 1) {
    fail("the board refreshed before the stale merge click");
  }

  const mergeResponse = page.waitForResponse(
    (response) => response.url().includes("/v1/cards/stale/merge") && response.request().method() === "POST",
  );
  await page.locator('[data-approve-merge="stale"]').click();
  const response = await mergeResponse;
  const payload = await response.json();
  if (response.status() !== 409 || payload.lane !== "working" || payload.error !== SENTENCE) {
    fail(`stale click was ${response.status()} ${JSON.stringify(payload)}`);
  }
  await page.waitForFunction(
    (sentence) => {
      const card = document.querySelector('[data-card-id="stale"]');
      const lane = card?.closest("[data-lane]")?.getAttribute("data-lane");
      const note = card?.querySelector('[data-merge-refused="working"]');
      const banner = document.querySelector('.banner[data-merge-refused="working"]');
      const cardText = note?.textContent ?? "";
      const bannerText = banner?.textContent ?? "";
      return (
        lane === "working" &&
        cardText.includes(sentence) &&
        bannerText.includes(sentence) &&
        !cardText.includes("{") &&
        !bannerText.includes('"lane"')
      );
    },
    SENTENCE,
    { timeout: 10000 },
  );
  if ((await page.locator('[data-lane="merged"] [data-card-id="stale"]').count()) !== 0) {
    fail("refused card landed in Merged");
  }
  const stayed = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/merge409/board`);
  const stayedBoard = await stayed.json();
  if (laneOf(stayedBoard, "stale") !== "working") {
    fail(`after the click stale is in ${laneOf(stayedBoard, "stale")}`);
  }
  console.log(
    "PASS The board shows the Working refusal in words after a 409 and does not show the raw JSON",
  );
} finally {
  if (browser) await browser.close();
  daemon.kill();
  web.kill();
}
