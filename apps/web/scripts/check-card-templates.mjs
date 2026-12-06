/**
 * US-026 acceptance. Each PASS line is a story criterion.
 * The factory write is MOCK: capture records idea_captured and does not write an RM ticket.
 */
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

if (!process.execArgv.includes("--experimental-strip-types")) {
  const again = spawnSync(
    process.execPath,
    ["--experimental-strip-types", ...process.argv.slice(1)],
    { stdio: "inherit" },
  );
  process.exit(again.status ?? 1);
}

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const CRITERIA = {
  list: "The picker lists the five card machines ROADMAP, EXECUTION, AUTOPILOT, SHIP, and PROPOSAL, and no other factory machine",
  lanes: "Each template shows the factory initial state from factory/machines.json and the board lane for that state",
  mock: "The picker is marked MOCK and says it does not write a factory ticket",
  capture:
    "Choosing a template and capturing an idea emits idea_captured in Ideas, shows the shape as MOCK, and does not move the card to the factory lane",
  reload: "After reload the MOCK shape is gone and the card remains in Ideas",
  unknown: "An unknown factory machine is not offered",
  branding: "scripts/check-no-t3-branding.sh passes",
};

const PICKER_LANES = {
  ROADMAP: "ideas",
  EXECUTION: "working",
  AUTOPILOT: "ready",
  SHIP: "ready_to_merge",
  PROPOSAL: "needs_you",
};

function fail(criterion, detail) {
  console.error(`FAIL: ${criterion}`);
  console.error(detail);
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
      // still starting
    }
    if (Date.now() - started > 20_000) fail(CRITERIA.capture, `timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 80));
  }
}

const { CARD_TEMPLATES, isCardTemplate } = await import(
  new URL("../src/board/templates.ts", import.meta.url).href
);

const machines = JSON.parse(
  execFileSync("python3", [
    "-c",
    "import json,sys; print(json.dumps(json.load(open(sys.argv[1]))))",
    path.join(repoRoot, "factory/machines.json"),
  ], { encoding: "utf8" }),
);

const offered = CARD_TEMPLATES.map((template) => template.machine);
const expected = ["ROADMAP", "EXECUTION", "AUTOPILOT", "SHIP", "PROPOSAL"];
if (offered.join(",") !== expected.join(",")) {
  fail(CRITERIA.list, `catalog machines ${offered.join(",")}`);
}
const machineNames = Object.keys(machines.machines);
for (const name of machineNames) {
  const offeredThis = offered.includes(name);
  const cardMachine = expected.includes(name);
  if (offeredThis !== cardMachine) {
    fail(CRITERIA.list, `${name} offered=${offeredThis} card machine=${cardMachine}`);
  }
}

for (const template of CARD_TEMPLATES) {
  const declared = machines.machines[template.machine]?.initial;
  if (declared !== template.initial) {
    fail(CRITERIA.lanes, `${template.machine} initial catalog=${template.initial} factory=${declared}`);
  }
  if (template.lane !== PICKER_LANES[template.machine]) {
    fail(CRITERIA.lanes, `${template.machine} lane ${template.lane}`);
  }
}

for (const name of machineNames) {
  if (expected.includes(name)) {
    if (!isCardTemplate(name)) fail(CRITERIA.unknown, `${name} should be a template`);
  } else if (isCardTemplate(name)) {
    fail(CRITERIA.unknown, `${name} is not a card template`);
  }
}
if (isCardTemplate("") || isCardTemplate("CONTEXT")) {
  fail(CRITERIA.unknown, "empty or CONTEXT was accepted");
}

execFileSync("bash", [path.join(repoRoot, "scripts/check-no-t3-branding.sh")], { stdio: "inherit" });
pass(CRITERIA.branding);

const built = spawnSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
if (built.status !== 0) fail(CRITERIA.capture, `cargo build exited ${built.status}`);

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-templates-"));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { stdio: "ignore" },
);
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
    stdio: "ignore",
  },
);

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk(`http://127.0.0.1:${webPort}/board`);
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const factoryHits = [];
  page.on("request", (request) => {
    if (request.url().includes("/v1/factory")) factoryHits.push(request.url());
  });
  await page.goto(`http://127.0.0.1:${webPort}/board?project=jarvis`);
  await page.locator("[data-open-templates]").click();
  await page.waitForSelector("[data-template-picker]");

  const mockText = await page.locator("[data-template-mock]").innerText();
  if (!mockText.includes("MOCK") || !mockText.toLowerCase().includes("does not write a factory ticket")) {
    fail(CRITERIA.mock, mockText);
  }
  pass(CRITERIA.mock);

  const domMachines = await page.locator("[data-template-machine]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-template-machine")),
  );
  if (domMachines.join(",") !== expected.join(",")) {
    fail(CRITERIA.list, `dom machines ${domMachines.join(",")}`);
  }
  pass(CRITERIA.list);
  for (const name of machineNames) {
    const count = await page.locator(`[data-template-machine="${name}"]`).count();
    if (expected.includes(name) && count !== 1) fail(CRITERIA.unknown, `${name} count ${count}`);
    if (!expected.includes(name) && count !== 0) fail(CRITERIA.unknown, `${name} was offered`);
  }
  pass(CRITERIA.unknown);

  for (const template of CARD_TEMPLATES) {
    const row = page.locator(`[data-template-machine="${template.machine}"]`);
    const initial = await row.locator("[data-template-initial]").getAttribute("data-template-initial");
    const lane = await row.locator("[data-template-lane]").getAttribute("data-template-lane");
    const laneLabel = await row.locator("[data-template-lane-label]").getAttribute("data-template-lane-label");
    if (initial !== template.initial || lane !== template.lane || laneLabel !== template.laneLabel) {
      fail(CRITERIA.lanes, `${template.machine} showed ${initial} ${lane} ${laneLabel}`);
    }
    const visible = await row.innerText();
    if (!visible.includes(template.initial) || !visible.includes(template.laneLabel)) {
      fail(CRITERIA.lanes, `${template.machine} text ${visible}`);
    }
  }
  pass(CRITERIA.lanes);

  await page.locator('[data-template-machine="SHIP"] input').check();
  const preview = await page.locator("[data-template-preview]").innerText();
  if (!preview.includes("merge") || !preview.includes("Ready to merge") || !preview.includes("lands in Ideas")) {
    fail(CRITERIA.capture, preview);
  }
  await page.locator("[data-idea-title]").fill("Ship the widget");
  await page.locator("[data-new-idea] button").click();
  await page.waitForSelector('[data-lane="ideas"] [data-card-id="ship-the-widget"]');
  const wrongLane = await page.locator('[data-lane="ready_to_merge"] [data-card-id="ship-the-widget"]').count();
  if (wrongLane !== 0) fail(CRITERIA.capture, "card left Ideas");
  const badge = await page.locator('[data-card-template="SHIP"]').innerText();
  if (!badge.includes("SHIP") || !badge.includes("MOCK")) fail(CRITERIA.capture, badge);
  if (factoryHits.length !== 0) fail(CRITERIA.capture, `factory write ${factoryHits.join(",")}`);

  const logged = execFileSync(
    "python3",
    [
      "-c",
      `import sqlite3
conn = sqlite3.connect(${JSON.stringify(path.join(dataDir, "events.sqlite"))})
rows = conn.execute("select kind from events where card_id = ?", ("ship-the-widget",)).fetchall()
print(",".join(row[0] for row in rows))
`,
    ],
    { encoding: "utf8" },
  ).trim();
  if (logged !== "idea_captured") fail(CRITERIA.capture, `event kinds ${logged}`);
  pass(CRITERIA.capture);

  await page.reload();
  await page.waitForSelector('[data-lane="ideas"] [data-card-id="ship-the-widget"]');
  if ((await page.locator("[data-card-template]").count()) !== 0) {
    fail(CRITERIA.reload, "MOCK shape survived reload");
  }
  if ((await page.locator('[data-lane="ideas"] [data-title="Ship the widget"]').count()) !== 1) {
    fail(CRITERIA.reload, "card missing after reload");
  }
  pass(CRITERIA.reload);
  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
