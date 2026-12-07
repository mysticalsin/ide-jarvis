import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const eventsPath = path.join(repoRoot, "examples/events.jsonl");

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

const events = readFileSync(eventsPath, "utf8");
const now = events
  .split("\n")
  .filter((line) => line.trim())
  .reduce((max, line) => Math.max(max, JSON.parse(line).ts_ms), 0);

await run("cargo", ["build", "-p", "jarvisd", "-p", "jarvisctl"]);
const expected = (
  await run(path.join(repoRoot, "target/debug/jarvisctl"), ["board", eventsPath])
).stdout;

try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));
const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-board-"));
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
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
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
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: events,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk("http://127.0.0.1:4173/board"), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(
    `http://127.0.0.1:4173/board?project=jarvis&now=${now}&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector("[data-board-lines]", { state: "attached" });
  await page.waitForSelector('[data-stream="open"]');
  await page.waitForTimeout(400);
  await page.waitForSelector('[data-stream="open"]');
  const rendered = await page.locator("[data-board-lines]").evaluate((node) => node.textContent ?? "");
  if (rendered !== expected) {
    const left = rendered.split("\n");
    const right = expected.split("\n");
    const count = Math.max(left.length, right.length);
    const diffs = [];
    for (let i = 0; i < count; i += 1) {
      if (left[i] !== right[i]) diffs.push(`${i + 1}\n  ui: ${JSON.stringify(left[i])}\n  ctl: ${JSON.stringify(right[i])}`);
    }
    fail(`board lines differ from jarvisctl\n${diffs.slice(0, 12).join("\n")}`);
  }

  const card = page.locator('[data-card-id="pty-pool"]');
  const fields = {
    title: await card.locator("[data-title]").getAttribute("data-title"),
    agent: await card.locator("[data-agent]").getAttribute("data-agent"),
    family: await card.locator("[data-family]").getAttribute("data-family"),
    branch: await card.locator("[data-branch]").getAttribute("data-branch"),
    last: await card.locator("[data-last-message]").getAttribute("data-last-message"),
    gates: await card.locator("[data-gate-failures]").getAttribute("data-gate-failures"),
    eta: await card.locator("[data-eta]").getAttribute("data-eta"),
  };
  if (fields.title !== "PTY pool") fail(`title ${fields.title}`);
  if (fields.agent !== "devon-2") fail(`agent ${fields.agent}`);
  if (fields.family !== "anthropic") fail(`family ${fields.family}`);
  if (fields.branch !== "jarvis/x") fail(`branch ${fields.branch}`);
  if (fields.last !== "permission: run docker compose up") fail(`last message ${fields.last}`);
  if (fields.gates !== "0") fail(`gate failures ${fields.gates}`);
  if (!fields.eta?.includes("not enough history")) fail(`eta ${fields.eta}`);

  const working = page.locator('[data-lane="working"] [data-card-id="auth-fix"] [data-eta]');
  const workingEta = await working.getAttribute("data-eta");
  if (workingEta === "not enough history" || workingEta === "—") {
    fail(`working card should show an ETA, got ${workingEta}`);
  }
  const workingTitle = await working.getAttribute("title");
  if (!workingTitle?.includes("samples") || !workingTitle.includes("Waiting-on-you time is excluded")) {
    fail(`ETA tooltip ${workingTitle}`);
  }
  const liveBoard = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/board`).then((response) =>
    response.json(),
  );
  for (const laneName of ["working", "review", "qa"]) {
    const lane = liveBoard.lanes.find((item) => item.lane === laneName);
    for (const card of lane?.cards ?? []) {
      const node = page.locator(`[data-lane="${laneName}"] [data-card-id="${card.id}"] [data-eta]`);
      const text = await node.getAttribute("data-eta");
      const title = await node.getAttribute("title");
      if (card.eta) {
        if (!text?.includes("p50") || !text?.includes("p80")) fail(`${card.id} eta text ${text}`);
        if (title !== `${card.eta.samples} samples. Waiting-on-you time is excluded.`) {
          fail(`${card.id} tooltip ${title}`);
        }
      } else if (text !== "not enough history" || !title?.includes("Waiting-on-you time is excluded")) {
        fail(`${card.id} should say not enough history (${text}, ${title})`);
      }
    }
  }

  const started = Date.now();
  const posted = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: `${JSON.stringify({
      id: "e-need-auth",
      seq: 80,
      ts_ms: now + 1,
      org_id: "amaris",
      project_id: "jarvis",
      card_id: "auth-fix",
      agent_id: "devon",
      kind: { type: "agent_needs_input", reason: "permission: deploy" },
    })}\n`,
  });
  if (!posted.ok) fail(`needs-input post failed: ${posted.status} ${await posted.text()}`);
  try {
    await page.waitForFunction(
      () => {
        const lane = document.querySelector('[data-lane="needs_you"]');
        const ids = [...(lane?.querySelectorAll("[data-card-id]") ?? [])].map((node) =>
          node.getAttribute("data-card-id"),
        );
        return ids[0] === "pty-pool" && ids[1] === "auth-fix";
      },
      null,
      { timeout: 1000 },
    );
  } catch (error) {
    const ids = await page.locator('[data-lane="needs_you"] [data-card-id]').evaluateAll((nodes) =>
      nodes.map((node) => node.getAttribute("data-card-id")),
    );
    const stream = await page.locator("[data-stream]").getAttribute("data-stream");
    const count = await page.locator("[data-stream]").getAttribute("data-stream-count");
    const viaPage = await page.evaluate(async () => {
      const response = await fetch(`/v1/projects/jarvis/board?t=${Date.now()}`, { cache: "no-store" });
      const body = await response.json();
      return body.lanes.find((lane) => lane.lane === "needs_you")?.cards.map((card) => card.id);
    });
    const live = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/board`).then((response) => response.json());
    const liveIds = live.lanes.find((lane) => lane.lane === "needs_you")?.cards.map((card) => card.id);
    fail(
      `Needs you did not update (${error instanceof Error ? error.message : error}); lane=${JSON.stringify(ids)} stream=${stream} count=${count} api=${JSON.stringify(liveIds)} viaPage=${JSON.stringify(viaPage)}\n${webLog}`,
    );
  }
  const elapsed = Date.now() - started;
  if (elapsed > 1000) fail(`Needs you update took ${elapsed} ms`);
  const moved = await page.locator('[data-lane="needs_you"] [data-card-id="auth-fix"] [data-last-message]').getAttribute(
    "data-last-message",
  );
  if (moved !== "permission: deploy") fail(`moved card last message ${moved}`);

  // fleet visibility: the strip names working, needs-you, and every agent on a card.
  const fleetWorking = await page.locator("[data-fleet-working]").getAttribute("data-fleet-working");
  const workingCount = await page.locator('[data-lane="working"] [data-card-id]').count();
  if (fleetWorking !== String(workingCount)) fail(`fleet working ${fleetWorking} vs lane ${workingCount}`);
  const fleetNeeds = await page.locator("[data-fleet-needs]").getAttribute("data-fleet-needs");
  const needsCount = await page.locator('[data-lane="needs_you"] [data-card-id]').count();
  if (fleetNeeds !== String(needsCount)) fail(`fleet needs-you ${fleetNeeds} vs lane ${needsCount}`);
  const roster = (await page.locator("[data-fleet-agents]").getAttribute("data-fleet-agents")) ?? "";
  const agentIds = await page.locator("[data-card-id] [data-agent]").evaluateAll((nodes) =>
    [...new Set(nodes.map((node) => node.getAttribute("data-agent")).filter((id) => id))],
  );
  for (const id of agentIds) {
    if (!roster.split(",").includes(id)) fail(`fleet roster missing ${id} (${roster})`);
  }
  if ((await page.locator('[data-lane="dropped"]').getAttribute("data-collapsed")) !== "yes") {
    fail("empty lanes should collapse so the live fleet stays in view");
  }
  if ((await page.locator('[data-lane="needs_you"]').getAttribute("data-collapsed")) !== "no") {
    fail("Needs you lane should stay expanded");
  }
  console.log("fleet visibility: strip shows working, needs-you, agents, and collapsed empty lanes");

  // card density: agent, family, and branch share one meta row.
  const meta = page.locator('[data-card-id="pty-pool"] [data-meta]');
  if ((await meta.count()) !== 1) fail("card should have one meta row");
  const metaText = (await meta.innerText()) ?? "";
  if (!metaText.includes("devon-2") || !metaText.includes("anthropic") || !metaText.includes("jarvis/x")) {
    fail(`meta row ${metaText}`);
  }
  const rows = await page.locator('[data-card-id="pty-pool"] p').count();
  if (rows > 3) fail(`card has ${rows} text rows`);
  console.log("card density: one meta row holds agent, family, and branch");

  // needs-you clarity: the request is the ask, and the lane names the longest wait.
  const ask = (await page.locator('[data-lane="needs_you"] [data-card-id="auth-fix"] [data-needs-request]').innerText()) ?? "";
  if (!ask.includes("permission: deploy") || !ask.toLowerCase().includes("waiting")) {
    fail(`needs-you ask ${ask}`);
  }
  const tone = await page.locator('[data-lane="needs_you"] [data-card-id="auth-fix"]').getAttribute("data-tone");
  if (tone !== "wait") fail(`needs-you tone ${tone}`);
  const wait = await page.locator('[data-lane="needs_you"] [data-card-id="pty-pool"] [data-wait]').getAttribute("data-wait");
  const longest = await page.locator('[data-lane="needs_you"] [data-longest-wait]').getAttribute("data-longest-wait");
  const fleetLongest = await page.locator("[data-fleet-longest]").getAttribute("data-fleet-longest");
  if (!wait || wait !== longest || wait !== fleetLongest) {
    fail(`longest wait card=${wait} lane=${longest} fleet=${fleetLongest}`);
  }
  const branded = await page.locator("body").innerText();
  const upstreamName = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];
  if (upstreamName.some((name) => branded.includes(name))) fail("upstream editor branding in the board");
  console.log("needs-you clarity: request, Waiting label, and longest wait match");

  // Export JSON downloads the board projection the daemon is already serving.
  const exportLink = page.locator("[data-export-board]");
  const exportHref = await exportLink.getAttribute("href");
  if (exportHref !== "/v1/projects/jarvis/board/export") fail(`export href ${exportHref}`);
  if ((await exportLink.innerText()) !== "Export JSON") fail("export control label");
  const probed = await page.evaluate(async () => {
    const response = await fetch("/v1/projects/jarvis/board/export", { cache: "no-store" });
    return {
      ok: response.ok,
      type: response.headers.get("content-type"),
      disposition: response.headers.get("content-disposition"),
      body: await response.text(),
    };
  });
  if (!probed.ok) fail("export request failed");
  if (probed.type !== "application/json") fail(`export content-type ${probed.type}`);
  if (probed.disposition !== 'attachment; filename="board-jarvis.json"') {
    fail(`export content-disposition ${probed.disposition}`);
  }
  const liveExport = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/board`).then((response) =>
    response.text(),
  );
  if (JSON.stringify(JSON.parse(probed.body)) !== JSON.stringify(JSON.parse(liveExport))) {
    fail("export body differs from GET /v1/projects/jarvis/board");
  }
  const parsedExport = JSON.parse(probed.body);
  if (!Array.isArray(parsedExport.lanes) || parsedExport.lanes.length !== 12) {
    fail(`export lanes ${parsedExport.lanes?.length}`);
  }
  const downloadPromise = page.waitForEvent("download");
  await exportLink.click();
  const download = await downloadPromise;
  if (download.suggestedFilename() !== "board-jarvis.json") {
    fail(`download filename ${download.suggestedFilename()}`);
  }
  const savedPath = await download.path();
  if (!savedPath) fail("download produced no file");
  const saved = readFileSync(savedPath, "utf8");
  if (JSON.stringify(JSON.parse(saved)) !== JSON.stringify(JSON.parse(probed.body))) {
    fail("downloaded file differs from the export response");
  }
  if ((await page.locator("[data-board]").count()) !== 1) fail("export left the board");
  console.log("export board: JSON download matches the board projection");

  await browser.close();
  console.log(`board lines match jarvisctl; Needs you updated in ${elapsed} ms`);
} finally {
  daemon.kill();
  web.kill();
}
