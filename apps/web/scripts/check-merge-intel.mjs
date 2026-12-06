/**
 * Merge intelligence is a projection of the event log.
 * Conflict risk names shared touched paths. Review readiness stays
 * "not recorded" until an event establishes it, and a failed gate is "failed".
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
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
    let stdout = "";
    let stderr = "";
    child.stdout?.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve({ stdout, stderr });
      else reject(new Error(`${command} ${args.join(" ")} exited ${code}\n${stderr}`));
    });
  });
}

function event(id, seq, ts, card, kind) {
  return {
    id,
    seq,
    ts_ms: ts,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: card,
    agent_id: "devon",
    kind,
  };
}

const started = {
  type: "agent_started",
  family: "anthropic",
  workspace: { kind: "worktree", path: "/wt/x" },
  branch: "jarvis/x",
};

const events = [
  event("a1", 1, 1, "alpha", { type: "idea_captured", title: "Alpha" }),
  event("a2", 2, 2, "alpha", {
    type: "spec_approved",
    spec_ref: "openspec/changes/alpha",
    size: "s",
    touched_paths: ["./src//board.rs", "src/lib.rs"],
  }),
  event("a3", 3, 3, "alpha", { type: "task_ready" }),
  event("a4", 4, 4, "alpha", started),
  event("a5", 5, 5, "alpha", { type: "agent_finished" }),
  event("a6", 6, 6, "alpha", {
    type: "gate_result",
    gate: "tests",
    passed: true,
    evidence: "runs/a6",
  }),
  event("a7", 7, 7, "alpha", {
    type: "review_verdict",
    family: "open_ai",
    passed: true,
    head_sha: "abc",
  }),
  event("a8", 8, 8, "alpha", { type: "qa_result", passed: true, evidence: "qa/alpha" }),
  event("a9", 9, 9, "alpha", { type: "ci_result", passed: true }),
  event("b1", 1, 11, "beta", { type: "idea_captured", title: "Beta" }),
  event("b2", 2, 12, "beta", {
    type: "spec_approved",
    spec_ref: "openspec/changes/beta",
    size: "s",
    touched_paths: ["src/board.rs"],
  }),
  event("b3", 3, 13, "beta", { type: "task_ready" }),
  event("g1", 1, 21, "gamma", { type: "idea_captured", title: "Gamma" }),
  event("d1", 1, 31, "delta", { type: "idea_captured", title: "Delta" }),
  event("d2", 2, 32, "delta", {
    type: "spec_approved",
    spec_ref: "openspec/changes/delta",
    size: "s",
  }),
  event("d3", 3, 33, "delta", { type: "task_ready" }),
  event("d4", 4, 34, "delta", started),
  event("d5", 5, 35, "delta", { type: "agent_finished" }),
  event("d6", 6, 36, "delta", {
    type: "gate_result",
    gate: "tests",
    passed: false,
    evidence: "runs/d6",
  }),
  event("e1", 1, 41, "epsilon", { type: "idea_captured", title: "Epsilon" }),
  event("e2", 2, 42, "epsilon", {
    type: "spec_approved",
    spec_ref: "openspec/changes/epsilon",
    size: "s",
    touched_paths: ["src/board.rs"],
  }),
  event("e3", 3, 43, "epsilon", { type: "task_ready" }),
  event("e4", 4, 44, "epsilon", started),
  event("e5", 5, 45, "epsilon", { type: "agent_finished" }),
  event("e6", 6, 46, "epsilon", {
    type: "review_verdict",
    family: "open_ai",
    passed: true,
    head_sha: "eee",
  }),
  event("e7", 7, 47, "epsilon", { type: "qa_result", passed: true, evidence: "qa/e" }),
  event("e8", 8, 48, "epsilon", { type: "ci_result", passed: true }),
  event("e9", 9, 49, "epsilon", { type: "merge_approved", by: "tony" }),
  event("e10", 10, 50, "epsilon", { type: "merged", sha: "fff" }),
];

const body = `${events.map((item) => JSON.stringify(item)).join("\n")}\n`;
const dir = mkdtempSync(path.join(os.tmpdir(), "jarvis-merge-intel-"));
const eventsPath = path.join(dir, "events.jsonl");
writeFileSync(eventsPath, body);
const now = events.reduce((max, item) => Math.max(max, item.ts_ms), 0);

await run("cargo", ["build", "-p", "jarvisd", "-p", "jarvisctl"]);
const expected = (await run(path.join(repoRoot, "target/debug/jarvisctl"), ["board", eventsPath, "--now", String(now)]))
  .stdout;

try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));
const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-merge-data-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: "ignore",
});

async function waitForOk(url) {
  const startedAt = Date.now();
  for (;;) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // starting
    }
    if (Date.now() - startedAt > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function state(page, cardId, signal) {
  return page.locator(`[data-merge-intel="${cardId}"] [data-signal="${signal}"]`).getAttribute("data-state");
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  await waitForOk("http://127.0.0.1:4173/board");
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  await page.goto(
    `http://127.0.0.1:4173/board?project=jarvis&now=${now}&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector('[data-merge-intel="alpha"]');
  await page.waitForSelector('[data-stream="open"]');
  const rendered = await page.locator("[data-board-lines]").evaluate((node) => node.textContent ?? "");
  if (rendered !== expected) {
    fail(`board lines differ from jarvisctl\nui:\n${rendered}\nctl:\n${expected}`);
  }

  const alphaConflict = await page.locator('[data-merge-intel="alpha"] [data-conflict]').innerText();
  if (!alphaConflict.includes("risk") || !alphaConflict.includes("beta") || !alphaConflict.includes("src/board.rs")) {
    fail(`alpha conflict ${alphaConflict}`);
  }
  if (alphaConflict.includes("epsilon")) fail(`merged card raised a conflict: ${alphaConflict}`);
  if ((await state(page, "alpha", "gates")) !== "recorded") fail("alpha gates should be recorded");
  if ((await state(page, "alpha", "cross_family_review")) !== "recorded") fail("alpha review should be recorded");
  if ((await state(page, "alpha", "qa")) !== "recorded") fail("alpha qa should be recorded");
  if ((await state(page, "alpha", "ci")) !== "recorded") fail("alpha ci should be recorded");

  const gammaReview = await state(page, "gamma", "cross_family_review");
  const gammaGates = await state(page, "gamma", "gates");
  const gammaConflict = await page.locator('[data-merge-intel="gamma"] [data-conflict]').getAttribute("data-state");
  if (gammaReview !== "not_recorded" || gammaGates !== "not_recorded" || gammaConflict !== "unknown") {
    fail(`gamma invented a signal: review=${gammaReview} gates=${gammaGates} conflict=${gammaConflict}`);
  }
  const gammaText = await page.locator('[data-merge-intel="gamma"]').innerText();
  if (gammaText.includes("recorded") && !gammaText.includes("not recorded")) {
    fail(`gamma text looks like a pass: ${gammaText}`);
  }

  if ((await state(page, "delta", "gates")) !== "failed") fail("delta gates should be failed");
  const deltaText = await page.locator('[data-merge-intel="delta"] [data-signal="gates"]').innerText();
  if (!deltaText.includes("failed")) fail(`delta gates text ${deltaText}`);

  const factory = await page.locator("[data-factory-merge]").innerText();
  if (!factory.includes("Factory tickets were not read.")) fail(factory);
  if (factory.includes("No factory tickets")) fail(factory);
  const factoryBanner = await page.locator("[data-factory-banner]").innerText();
  if (!factoryBanner.includes("The software factory checkout was not read.")) fail(factoryBanner);
  const factoryStatus = await page.locator("[data-factory-status]").innerText();
  if (factoryStatus !== "factory not connected") fail(factoryStatus);

  await page.locator('[data-card-id="alpha"]').click();
  await page.waitForSelector('[data-inspector="alpha"] [data-merge-panel-intel="alpha"]');
  const inspected = await page.locator('[data-inspector="alpha"] [data-conflict]').getAttribute("data-state");
  if (inspected !== "risk") fail(`inspector conflict ${inspected}`);

  await browser.close();
  console.log("merge intelligence: conflict risk and review readiness match the event log");
} finally {
  daemon.kill();
  web.kill();
}
