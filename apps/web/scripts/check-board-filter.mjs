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

function sameIds(left, right) {
  if (left.length !== right.length) return false;
  return left.every((id, index) => id === right[index]);
}

const events = readFileSync(eventsPath, "utf8");
const now = events
  .split("\n")
  .filter((line) => line.trim())
  .reduce((max, line) => Math.max(max, JSON.parse(line).ts_ms), 0);

await run("cargo", ["build", "-p", "jarvisd", "-p", "jarvisctl"]);
const expected = (await run(path.join(repoRoot, "target/debug/jarvisctl"), ["board", eventsPath])).stdout;

try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));
const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-board-filter-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: ["ignore", "pipe", "pipe"],
});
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
  const posts = [];
  page.on("request", (request) => {
    if (request.method() === "POST") posts.push(request.url());
  });

  const boardUrl = `http://127.0.0.1:4173/board?project=jarvis&now=${now}&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`;
  await page.goto(boardUrl);
  await page.waitForSelector("[data-board-lines]", { state: "attached" });
  await page.waitForSelector('[data-stream="open"]');
  await page.waitForSelector("[data-board-filter]");
  await page.waitForFunction(
    () => document.querySelectorAll("[data-filter-agent] option").length >= 3 &&
      document.querySelectorAll("[data-filter-model] option").length >= 3,
  );

  const readCards = () =>
    page.locator("[data-lane] [data-card-id]").evaluateAll((nodes) =>
      nodes.map((node) => ({
        id: node.getAttribute("data-card-id") ?? "",
        agent: node.querySelector("[data-agent]")?.getAttribute("data-agent") ?? "",
        model: node.querySelector("[data-family]")?.getAttribute("data-family") ?? "",
        lane: node.closest("[data-lane]")?.getAttribute("data-lane") ?? "",
      })),
    );

  const allCards = await readCards();
  if (allCards.length < 2) fail(`expected more than one card, saw ${allCards.length}`);
  const projection = await page.locator("[data-board-lines]").evaluate((node) => node.textContent ?? "");
  if (projection !== expected) fail("unfiltered event projection differs from jarvisctl");
  const apiBefore = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/board`).then((response) =>
    response.json(),
  );
  const apiIds = apiBefore.lanes.flatMap((lane) => lane.cards.map((card) => card.id));
  if (apiIds.length !== allCards.length) fail(`lane cards ${allCards.length} vs api ${apiIds.length}`);
  if ((await page.locator("[data-lane]").count()) !== 12) fail("board should keep twelve lanes");
  if ((await page.locator("[data-board-filter]").getAttribute("data-filter-active")) !== "no") {
    fail("filter should start clear");
  }
  const summary = (await page.locator("[data-filter-summary]").innerText()) ?? "";
  if (summary !== `${allCards.length} cards`) fail(`idle summary ${summary}`);

  const agents = [...new Set(allCards.map((card) => card.agent).filter((id) => id))];
  const models = [...new Set(allCards.map((card) => card.model).filter((model) => model && model !== "—"))];
  if (agents.length < 2) fail(`need two agents, saw ${agents.join(",")}`);
  if (models.length < 2) fail(`need two models, saw ${models.join(",")}`);

  const agent = agents.find((id) => allCards.some((card) => card.agent === id)) ?? agents[0];
  const otherAgent = agents.find((id) => id !== agent);
  await page.selectOption("[data-filter-agent]", agent);
  await page.waitForFunction(
    (value) => document.querySelector("[data-board-filter]")?.getAttribute("data-filter-agent-value") === value,
    agent,
  );
  const byAgent = await readCards();
  const expectedAgent = allCards.filter((card) => card.agent === agent).map((card) => card.id);
  if (!sameIds(byAgent.map((card) => card.id), expectedAgent)) {
    fail(`agent filter ${agent}: saw ${byAgent.map((card) => card.id).join(",")} expected ${expectedAgent.join(",")}`);
  }
  if (byAgent.some((card) => card.agent !== agent)) fail(`agent filter leaked ${agent}`);
  if (byAgent.some((card) => card.agent === otherAgent)) fail(`agent filter still shows ${otherAgent}`);
  const prefix = agents.find((id) => agents.some((other) => other !== id && other.startsWith(id)));
  if (prefix) {
    await page.selectOption("[data-filter-agent]", prefix);
    await page.waitForFunction(
      (value) => document.querySelector("[data-board-filter]")?.getAttribute("data-filter-agent-value") === value,
      prefix,
    );
    const prefixed = await readCards();
    if (prefixed.some((card) => card.agent !== prefix)) {
      fail(`exact agent filter ${prefix} matched ${prefixed.map((card) => card.agent).join(",")}`);
    }
    await page.selectOption("[data-filter-agent]", agent);
    await page.waitForFunction(
      (value) => document.querySelector("[data-board-filter]")?.getAttribute("data-filter-agent-value") === value,
      agent,
    );
  }
  const agentUrl = new URL(page.url());
  if (agentUrl.searchParams.get("agent") !== agent) fail(`url agent ${agentUrl.searchParams.get("agent")}`);
  if ((await page.locator("[data-stream]").getAttribute("data-stream")) !== "open") {
    fail("filtering the board closed the event stream");
  }
  console.log("AC board filter by agent: selecting one agent hides every other agent's cards");

  const model = models[0];
  const otherModel = models.find((item) => item !== model);
  await page.selectOption("[data-filter-agent]", "");
  await page.selectOption("[data-filter-model]", model);
  await page.waitForFunction(
    (value) => document.querySelector("[data-board-filter]")?.getAttribute("data-filter-model-value") === value &&
      document.querySelector("[data-board-filter]")?.getAttribute("data-filter-agent-value") === "",
    model,
  );
  const byModel = await readCards();
  const expectedModel = allCards.filter((card) => card.model === model).map((card) => card.id);
  if (!sameIds(byModel.map((card) => card.id), expectedModel)) {
    fail(`model filter ${model}: saw ${byModel.map((card) => card.id).join(",")}`);
  }
  if (byModel.some((card) => card.model !== model)) fail(`model filter leaked ${otherModel}`);
  console.log("AC board filter by model: selecting one model family hides every other family's cards");

  const pair = allCards.find((card) => card.agent && card.model && card.model !== "—");
  if (!pair) fail("no card has both an agent and a model");
  const mismatch = models.find((item) => item !== pair.model) ?? "";
  await page.selectOption("[data-filter-agent]", pair.agent);
  await page.selectOption("[data-filter-model]", pair.model);
  await page.waitForFunction(
    ([agentValue, modelValue]) => {
      const bar = document.querySelector("[data-board-filter]");
      return bar?.getAttribute("data-filter-agent-value") === agentValue &&
        bar?.getAttribute("data-filter-model-value") === modelValue;
    },
    [pair.agent, pair.model],
  );
  const both = await readCards();
  const expectedBoth = allCards
    .filter((card) => card.agent === pair.agent && card.model === pair.model)
    .map((card) => card.id);
  if (!sameIds(both.map((card) => card.id), expectedBoth)) {
    fail(`combined filter saw ${both.map((card) => card.id).join(",")}`);
  }
  if (both.length === 0) fail("combined filter hid a card that matches both");
  await page.selectOption("[data-filter-model]", mismatch);
  await page.waitForFunction(
    (value) => document.querySelector("[data-board-filter]")?.getAttribute("data-filter-model-value") === value,
    mismatch,
  );
  const none = await readCards();
  const expectedNone = allCards.filter((card) => card.agent === pair.agent && card.model === mismatch);
  if (none.length !== expectedNone.length) fail(`mismatched pair still shows ${none.map((card) => card.id).join(",")}`);
  if ((await page.locator("[data-board-filter]").getAttribute("data-filter-visible")) !== String(none.length)) {
    fail("visible count does not match the lanes");
  }
  if ((await page.locator("[data-lane]").count()) !== 12) fail("combined filter dropped a lane");
  for (const lane of ["needs_you", "working", "review", "ready_to_merge"]) {
    const count = await page.locator(`[data-lane="${lane}"] [data-card-id]`).count();
    const fleet = await page.locator(`[data-fleet-lane="${lane}"]`).getAttribute("data-fleet-count");
    if (fleet !== String(count)) fail(`fleet ${lane} ${fleet} vs lane ${count}`);
    const collapsed = await page.locator(`[data-lane="${lane}"]`).getAttribute("data-collapsed");
    if (collapsed !== (count === 0 ? "yes" : "no")) fail(`lane ${lane} collapsed=${collapsed} count=${count}`);
  }
  const visibleNeeds = await page.locator('[data-lane="needs_you"] [data-wait]').evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-wait") ?? ""),
  );
  const fleetLongest = (await page.locator("[data-fleet-longest]").getAttribute("data-fleet-longest")) ?? "";
  if (visibleNeeds.length === 0) {
    if (fleetLongest !== "") fail(`empty Needs you still shows longest ${fleetLongest}`);
  } else if (!visibleNeeds.includes(fleetLongest)) {
    fail(`longest wait ${fleetLongest} is not one of ${visibleNeeds.join(",")}`);
  }
  const filteredSummary = (await page.locator("[data-filter-summary]").innerText()) ?? "";
  if (!filteredSummary.includes("lanes only")) fail(`filtered summary ${filteredSummary}`);
  console.log("AC board filter combines agent and model: a card must match both, and lane counts follow the view");

  const filteredProjection = await page.locator("[data-board-lines]").evaluate((node) => node.textContent ?? "");
  if (filteredProjection !== expected) fail("event projection changed while the lanes were filtered");
  const apiAfter = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/board`).then((response) =>
    response.json(),
  );
  const apiAfterIds = apiAfter.lanes.flatMap((lane) => lane.cards.map((card) => card.id));
  if (!sameIds(apiIds, apiAfterIds)) fail("board API changed while the filter was used");
  if (posts.length !== 0) fail(`filter wrote events: ${posts.join(",")}`);
  console.log("AC board filter is a projection: lanes change, the event log and jarvisctl lines stay complete");

  await page.click("[data-filter-clear]");
  await page.waitForSelector('[data-filter-active="no"]');
  const restored = await readCards();
  if (!sameIds(restored.map((card) => card.id), allCards.map((card) => card.id))) {
    fail(`clear restored ${restored.map((card) => card.id).join(",")}`);
  }
  const clearedUrl = new URL(page.url());
  if (clearedUrl.searchParams.has("agent") || clearedUrl.searchParams.has("model")) {
    fail(`clear left ${clearedUrl.search}`);
  }
  console.log("AC board filter clear restores every card");

  const deepAgent = pair.agent;
  const deepModel = pair.model;
  const deep = new URL(boardUrl);
  deep.searchParams.set("agent", deepAgent);
  deep.searchParams.set("model", deepModel);
  await page.goto(deep.toString());
  await page.waitForSelector("[data-board-lines]");
  await page.waitForFunction(
    ([agentValue, modelValue]) => {
      const bar = document.querySelector("[data-board-filter]");
      return bar?.getAttribute("data-filter-agent-value") === agentValue &&
        bar?.getAttribute("data-filter-model-value") === modelValue;
    },
    [deepAgent, deepModel],
  );
  const linked = await readCards();
  if (!sameIds(linked.map((card) => card.id), expectedBoth)) {
    fail(`deep link saw ${linked.map((card) => card.id).join(",")}`);
  }
  const linkedProjection = await page.locator("[data-board-lines]").evaluate((node) => node.textContent ?? "");
  if (linkedProjection !== expected) fail("deep link rewrote the event projection");
  const unknown = new URL(boardUrl);
  unknown.searchParams.set("agent", "nobody");
  await page.goto(unknown.toString());
  await page.waitForFunction(
    () => document.querySelector("[data-board-filter]")?.getAttribute("data-filter-agent-value") === "nobody",
  );
  if ((await readCards()).length !== 0) fail("unknown agent still shows cards");
  if ((await page.locator("[data-filter-agent]").inputValue()) !== "nobody") fail("unknown agent is not selected");
  if ((await page.locator("[data-lane]").count()) !== 12) fail("unknown agent dropped a lane");
  console.log("AC board filter deep link: ?agent= and ?model= open the same lane view");

  const branded = await page.locator("body").innerText();
  const upstreamName = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];
  if (upstreamName.some((name) => branded.includes(name))) fail("upstream editor branding in the board filter");

  await browser.close();
  console.log("board filter by agent and model matches the live projection");
} finally {
  daemon.kill();
  web.kill();
}
