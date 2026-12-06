// Roster filters and sort. The roster is the board projection plus registered agents.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const eventsPath = path.join(repoRoot, "examples/events.jsonl");

const LANE_ORDER = [
  "needs_you",
  "working",
  "review",
  "qa",
  "ready_to_merge",
  "ready",
  "specced",
  "ideas",
  "merged",
  "shipped",
  "learned",
  "dropped",
  "idle",
];

function fail(message) {
  console.error(message);
  process.exit(1);
}

function pass(name) {
  console.log(`PASS ${name}`);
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
      // The server is still starting.
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function laneRank(lane) {
  const index = LANE_ORDER.indexOf(lane);
  return index === -1 ? LANE_ORDER.length : index;
}

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/board/rosterView.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`roster view checks exited ${unit.status}`);

await run("cargo", ["build", "-p", "jarvisd"]);
const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-roster-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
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
  const events = readFileSync(eventsPath, "utf8");
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: events,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/board`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${webPort}/board?project=jarvis`);
  await page.waitForSelector("[data-roster-controls]");
  await page.locator("[data-roster-controls]").evaluate((element) => {
    element.open = true;
  });
  await page.waitForFunction(() => {
    const controls = document.querySelector("[data-roster-controls]");
    const total = Number(controls?.getAttribute("data-roster-total") ?? "0");
    const registered = Number(document.querySelector("[data-agents]")?.getAttribute("data-agents") ?? "0");
    const listed = (document.querySelector("[data-fleet-agents]")?.getAttribute("data-fleet-agents") ?? "")
      .split(",")
      .filter(Boolean);
    return registered >= 1 && total >= registered && listed.length === total;
  });

  const bar = page.locator("[data-roster-controls]");
  const total = Number(await bar.getAttribute("data-roster-total"));
  const shown = Number(await bar.getAttribute("data-roster-shown"));
  const listed = ((await page.locator("[data-fleet-agents]").getAttribute("data-fleet-agents")) ?? "")
    .split(",")
    .filter(Boolean);
  const sorted = [...listed].sort((a, b) => a.localeCompare(b));
  if (shown !== total || listed.length !== total || listed.some((id, index) => id !== sorted[index])) {
    fail(`default roster ${listed.join(",")} shown=${shown} total=${total}`);
  }
  if ((await bar.getAttribute("data-roster-sort")) !== "name") fail("default sort is not name");
  const countText = (await page.locator("[data-roster-count]").innerText()).trim();
  if (countText !== `${shown} of ${total}`) fail(`roster count text ${countText}`);
  pass("the board roster lists every projected agent and sorts by name until a filter is set");

  const sample = await page.locator("[data-card-id]").evaluateAll((nodes) => {
    for (const node of nodes) {
      const agent = node.querySelector("[data-agent]")?.getAttribute("data-agent") ?? "";
      if (agent) return { id: node.getAttribute("data-card-id"), agent };
    }
    return null;
  });
  if (!sample?.id || !sample.agent) fail("sample card has no agent");
  const sampleAgent = sample.agent;
  const sampleId = sample.id;
  await page.locator("[data-roster-query-input]").fill(sampleAgent);
  await page.waitForFunction(
    (agent) => {
      const ids = (document.querySelector("[data-fleet-agents]")?.getAttribute("data-fleet-agents") ?? "")
        .split(",")
        .filter(Boolean);
      return ids.length > 0 && ids.every((id) => id.toLowerCase().includes(agent.toLowerCase()));
    },
    sampleAgent,
  );
  if ((await page.locator(`[data-card-id="${sampleId}"]`).count()) !== 1) fail("matching card was hidden");
  const visibleAgents = await page.locator("[data-card-id] [data-agent]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-agent")),
  );
  if (visibleAgents.some((id) => !id || !id.toLowerCase().includes(sampleAgent.toLowerCase()))) {
    fail(`a card outside the agent filter stayed visible: ${visibleAgents.join(",")}`);
  }
  pass("filtering the roster by agent hides other agents and their cards");

  await page.locator("[data-roster-query-input]").fill("");
  await page.waitForFunction(() => document.querySelector("[data-roster-controls]")?.getAttribute("data-roster-query") === "");
  const family = await page.locator("[data-fleet-agent]").first().getAttribute("data-fleet-family");
  if (!family) fail("roster row has no family");
  await page.locator("[data-roster-family-input]").selectOption(family);
  await page.waitForFunction(
    (expected) => {
      const nodes = [...document.querySelectorAll("[data-fleet-agent]")];
      return nodes.length > 0 && nodes.every((node) => node.getAttribute("data-fleet-family") === expected);
    },
    family,
  );
  const allowed = new Set(
    ((await page.locator("[data-fleet-agents]").getAttribute("data-fleet-agents")) ?? "").split(",").filter(Boolean),
  );
  const familyCardAgents = await page.locator("[data-card-id] [data-agent]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-agent")),
  );
  if (familyCardAgents.some((id) => !id || !allowed.has(id))) {
    fail(`model filter left a card whose agent is outside the roster: ${familyCardAgents.join(",")}`);
  }
  pass("filtering by model family keeps that family on the roster and the board");

  await page.locator("[data-roster-family-input]").selectOption("");
  await page.locator("[data-roster-sort-input]").selectOption("lane");
  await page.waitForFunction(() => document.querySelector("[data-roster-controls]")?.getAttribute("data-roster-sort") === "lane");
  const states = await page.locator("[data-fleet-agent]").evaluateAll((nodes) =>
    nodes.map((node) => ({
      id: node.getAttribute("data-fleet-agent") ?? "",
      lane: node.getAttribute("data-fleet-state") ?? "",
    })),
  );
  for (let index = 1; index < states.length; index += 1) {
    const prev = states[index - 1];
    const next = states[index];
    const delta = laneRank(prev.lane) - laneRank(next.lane);
    if (delta > 0 || (delta === 0 && prev.id.localeCompare(next.id) > 0)) {
      fail(`lane sort order ${states.map((row) => `${row.id}:${row.lane}`).join(" ")}`);
    }
  }
  pass("sorting the roster by lane reorders the projected agents");

  await page.locator("[data-roster-sort-input]").selectOption("name");
  await page.locator("[data-roster-query-input]").fill("zzzz-no-such-agent");
  await page.waitForFunction(() => {
    const controls = document.querySelector("[data-roster-controls]");
    const text = document.querySelector("[data-fleet-agents]")?.textContent ?? "";
    return controls?.getAttribute("data-roster-shown") === "0" && text.includes("No matching agents");
  });
  const emptyText = (await page.locator("[data-fleet-agents]").innerText()).trim();
  if (!emptyText.includes("No matching agents")) fail(`empty roster copy: ${emptyText}`);
  if ((await page.locator("[data-fleet-agent]").count()) !== 0) fail("empty filter still listed an agent");
  if ((await bar.getAttribute("data-roster-shown")) !== "0") fail("shown count was not zero");
  if ((await page.locator(`[data-card-id="${sampleId}"]`).count()) !== 0) fail("unmatched card stayed on the board");
  pass("a filter that matches nothing says No matching agents");

  const rosterText = await page.locator("[data-roster-controls]").innerText();
  if (rosterText.includes("MOCK")) fail("live roster projection was labeled MOCK");
  pass("the roster is a projection and does not label live agents as MOCK");

  const branded = await page.locator("body").innerText();
  const upstreamName = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];
  if (upstreamName.some((name) => branded.includes(name))) fail("upstream editor branding on the board");
  pass("the board shows no upstream editor branding");

  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
