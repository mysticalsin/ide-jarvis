/**
 * The board shows a factory lane from lane_for and each gates.json row.
 * An unrun gate is not marked passed.
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const criterion =
  "The board shows the factory lane and each gates.json row, and an unrun gate is not marked passed";

function fail(detail) {
  console.error(`FAIL: ${criterion}`);
  console.error(detail);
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

function event(seq, cardId, kind) {
  return {
    id: `e-${cardId}-${seq}`,
    seq,
    ts_ms: seq,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: cardId,
    kind,
  };
}

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-factory-gates-ui-"));
const work = path.join(root, "repo");
mkdirSync(work, { recursive: true });
execFileSync("git", ["init"], { cwd: work, stdio: "ignore" });
writeFileSync(
  path.join(work, "gates.json"),
  JSON.stringify({
    builtin: ["secrets"],
    commands: [
      { id: "unit", argv: ["python3", "-c", "print(1)"] },
      { id: "advice", argv: ["python3", "-c", "raise SystemExit(1)"], advisory: true },
    ],
  }),
);

const dataDir = path.join(root, "data");
const apiPort = await freePort();
await new Promise((resolve, reject) => {
  const child = spawn("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
  child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`cargo ${code}`))));
});
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { stdio: "ignore", env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" } },
);
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: "ignore",
});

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

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const body = [
    event(1, "RM-7", { type: "idea_captured", title: "Factory ticket" }),
    event(2, "RM-7", { type: "factory_observed", machine: "EXECUTION", state: "qa" }),
    event(1, "gates", { type: "idea_captured", title: "Gate card" }),
    event(2, "gates", { type: "spec_approved", spec_ref: "openspec/changes/x", size: "s" }),
    event(3, "gates", { type: "task_ready" }),
    event(4, "gates", {
      type: "agent_started",
      family: "anthropic",
      workspace: { kind: "worktree", path: work },
      branch: "jarvis/gates",
    }),
    event(5, "gates", {
      type: "gate_result",
      gate: "unit",
      passed: true,
      evidence: "runs/unit.log",
    }),
  ]
    .map((row) => JSON.stringify(row))
    .join("\n");
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    headers: { "content-type": "application/x-ndjson" },
    body: `${body}\n`,
  });
  if (!imported.ok) fail(await imported.text());
  const importedBody = await imported.json();
  if (importedBody.rejections !== 0) fail(JSON.stringify(importedBody));
  const board = await (await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/board`)).json();
  const qa = board.lanes.find((column) => column.lane === "qa");
  const ticket = qa?.cards?.find((card) => card.id === "RM-7");
  if (!ticket) fail(JSON.stringify(board.lanes.map((column) => [column.lane, column.cards.map((card) => card.id)])));
  if (ticket.ci_passed != null || ticket.merge_approved_by != null) fail(JSON.stringify(ticket));
  if (ticket.factory_machine !== "EXECUTION" || ticket.factory_state !== "qa") fail(JSON.stringify(ticket));
  const gateCard = board.lanes
    .flatMap((column) => column.cards)
    .find((card) => card.id === "gates");
  const secrets = gateCard?.gates?.find((gate) => gate.id === "secrets");
  const unit = gateCard?.gates?.find((gate) => gate.id === "unit");
  if (!secrets || secrets.passed !== null) fail(JSON.stringify(gateCard?.gates));
  if (!unit || unit.passed !== true) fail(JSON.stringify(gateCard?.gates));
  await waitForOk("http://127.0.0.1:4173/board");
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  await page.goto(
    `http://127.0.0.1:4173/board?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector('[data-lane="qa"] [data-card-id="RM-7"]');
  const machine = await page.locator('[data-card-id="RM-7"]').getAttribute("data-card-id");
  if (machine !== "RM-7") fail(machine);
  const factoryState = await page
    .locator('[data-card-id="RM-7"] [data-factory-state]')
    .getAttribute("data-factory-state");
  if (factoryState !== "qa") fail(factoryState ?? "");
  const factoryLane = await page
    .locator('[data-card-id="RM-7"] [data-factory-lane]')
    .getAttribute("data-factory-lane");
  if (factoryLane !== "qa") fail(factoryLane ?? "");
  const secretsPassed = await page
    .locator('[data-card-id="gates"] [data-gate-id="secrets"]')
    .getAttribute("data-gate-passed");
  if (secretsPassed !== "not-run") fail(secretsPassed ?? "");
  const unitPassed = await page
    .locator('[data-card-id="gates"] [data-gate-id="unit"]')
    .getAttribute("data-gate-passed");
  if (unitPassed !== "true") fail(unitPassed ?? "");
  const advicePassed = await page
    .locator('[data-card-id="gates"] [data-gate-id="advice"]')
    .getAttribute("data-gate-passed");
  if (advicePassed !== "not-run") fail(advicePassed ?? "");
  const approve = await page.locator('[data-card-id="RM-7"] [data-approve-merge]').count();
  if (approve !== 0) fail("factory placement showed Approve merge");
  console.log(`PASS: ${criterion}`);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
