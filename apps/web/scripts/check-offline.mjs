import { execFileSync, spawn } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";
import {
  EVENT_STREAM_CLOSED,
  NO_BOARD_PROJECTION,
  OFFLINE_TITLE,
  LAST_BOARD_PROJECTION,
  initialLink,
  offlineBannerText,
  probeHealth,
  reduceLink,
} from "../src/link/daemonLink.ts";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const criteria = {
  health:
    "Given GET /v1/health fails, When the board loads, Then it shows an Offline mode banner with the failure reason",
  empty:
    "Given no board projection has loaded, When the daemon is offline, Then the page shows No board projection yet and renders no cards",
  cached:
    "Given the event stream closes after a board was shown, When the close is observed, Then the banner shows event stream closed and the last board stays labeled Last board projection",
  reconnect:
    "Given the daemon is offline, When Reconnect is clicked and GET /v1/health returns status ok, Then the banner clears and the event stream opens",
  inflight:
    "Given a reconnect probe is already in flight, When reconnect is requested again, Then the epoch does not change",
  noPost: "Reconnect does not post events",
  mobile: "The Offline mode banner and Reconnect control fit a 390px-wide viewport",
  surfaces: "Factory and Control Room show the Offline mode banner when GET /v1/health fails",
  mock: "The offline board does not render a MOCK stand-in",
};

function fail(message) {
  throw new Error(message);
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
      // The server is still starting.
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const branding = path.join(repoRoot, "scripts/check-no-t3-branding.sh");
execFileSync("bash", [branding], { stdio: "inherit" });

let healthCalls = 0;
const down = await probeHealth(async (input) => {
  healthCalls += 1;
  if (input !== "/v1/health") fail(`probeHealth requested ${input}`);
  return new Response("no", { status: 503 });
});
if (down.ok || down.reason !== "health 503") fail(`health failure probe: ${JSON.stringify(down)}`);

const bare = await probeHealth(async () => new Response(JSON.stringify({ status: "ok" }), { status: 200 }));
if (bare.ok) fail("health without a version was treated as online");

const up = await probeHealth(
  async () => new Response(JSON.stringify({ status: "ok", version: "offline-check" }), { status: 200 }),
);
if (!up.ok) fail("health ok with a version was rejected");
if (healthCalls !== 1) fail(`probeHealth call count ${healthCalls}`);

let state = initialLink();
state = reduceLink(state, { type: "probe_started" });
state = reduceLink(state, { type: "health_failed", reason: "health 503" });
const banner = offlineBannerText(state);
if (state.phase !== "offline" || !banner || banner.title !== OFFLINE_TITLE || banner.detail !== "health 503") {
  fail(`offline banner text ${JSON.stringify(banner)} phase ${state.phase}`);
}
if ("events" in state) fail("link state invented an event");

const started = reduceLink(state, { type: "reconnect" });
if (!started.probing || started.epoch !== state.epoch + 1) fail("reconnect did not start one probe");
const second = reduceLink(started, { type: "reconnect" });
if (second !== started || second.epoch !== started.epoch) fail("a second reconnect changed the epoch");
pass(criteria.inflight);

const online = reduceLink(started, { type: "health_ok" });
if (online.phase !== "online" || online.reason !== "") fail(`health ok left phase ${online.phase}`);
const opened = reduceLink(online, { type: "stream_open" });
const dropped = reduceLink(opened, { type: "stream_closed" });
const droppedText = offlineBannerText(dropped);
if (dropped.phase !== "offline" || !droppedText || droppedText.detail !== EVENT_STREAM_CLOSED) {
  fail(`stream close banner ${JSON.stringify(droppedText)}`);
}

const sampleBoard = {
  project_id: "jarvis",
  lanes: [
    {
      lane: "working",
      cards: [
        {
          id: "c-offline",
          title: "Cached card",
          lane: "working",
          agent_id: "codex",
          branch: "jarvis/c-offline",
          author_family: "open_ai",
          needs_input: null,
          blocked: null,
          ci_passed: null,
          pr: null,
          gate_failures: 0,
          history: [{ lane: "working", entered_ms: 1, left_ms: null }],
          eta: null,
        },
      ],
    },
  ],
  rejected: [],
  factory_status: "factory not connected",
  factory_tickets: [],
};

const daemon = { health: "down" };
const posts = [];
const port = await freePort();
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(port), "--strictPort"], {
  cwd: webRoot,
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
  await waitForOk(`http://127.0.0.1:${port}/board`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const pageErrors = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));
  page.on("request", (request) => {
    if (request.method() === "POST") posts.push(request.url());
  });
  await page.route("**/v1/health", (route) => {
    if (daemon.health === "ok") {
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ status: "ok", version: "offline-check" }),
      });
    }
    return route.fulfill({
      status: 503,
      contentType: "application/json",
      body: JSON.stringify({ status: "down" }),
    });
  });
  await page.route("**/v1/projects/**/board**", (route) => {
    if (daemon.health !== "ok") return route.fulfill({ status: 503, contentType: "text/plain", body: "down" });
    return route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify(sampleBoard),
    });
  });
  await page.route("**/v1/agents**", (route) =>
    route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ agents: [] }) }),
  );
  await page.route("**/v1/projects/**/factory**", (route) =>
    route.fulfill({ status: 503, contentType: "text/plain", body: "down" }),
  );
  await page.route("**/v1/terminals**", (route) =>
    route.fulfill({ status: 503, contentType: "text/plain", body: "down" }),
  );

  await page.goto(`http://127.0.0.1:${port}/board?project=jarvis`);
  await page.waitForSelector("[data-offline-banner]", { timeout: 10_000 });
  const title = await page.locator("[data-offline-banner] strong").innerText();
  const detail = await page.locator("[data-offline-detail]").innerText();
  if (title !== OFFLINE_TITLE || !detail.includes("health 503")) {
    fail(`${criteria.health} (title=${title}, detail=${detail})`);
  }
  pass(criteria.health);

  await page.waitForSelector("[data-offline-empty]");
  const empty = await page.locator("[data-offline-empty]").innerText();
  const cards = await page.locator("[data-card-id]").count();
  if (empty !== NO_BOARD_PROJECTION || cards !== 0) {
    fail(`${criteria.empty} (empty=${empty}, cards=${cards})`);
  }
  pass(criteria.empty);

  const standIn = await page.evaluate(() => {
    const board = document.querySelector("[data-board]");
    if (!(board instanceof HTMLElement)) return "";
    const copy = board.cloneNode(true);
    if (!(copy instanceof HTMLElement)) return "";
    copy.querySelectorAll("[data-sticky-mock], [data-presence]").forEach((node) => node.remove());
    return copy.textContent ?? "";
  });
  if (
    standIn === "" ||
    standIn.includes("MOCK") ||
    (await page.locator("[data-board] [data-mock]").count()) !== 0
  ) {
    fail(criteria.mock);
  }
  pass(criteria.mock);

  const desktop = await page.locator("[data-reconnect]").boundingBox();
  if (!desktop || desktop.x < 0 || desktop.x + desktop.width > 1280) {
    fail(`Reconnect control is outside the 1280px viewport (${JSON.stringify(desktop)})`);
  }
  await page.setViewportSize({ width: 390, height: 800 });
  const mobile = await page.locator("[data-reconnect]").boundingBox();
  if (!mobile || mobile.x < 0 || mobile.y < 0 || mobile.x + mobile.width > 390 || mobile.y + mobile.height > 800) {
    fail(`${criteria.mobile} (${JSON.stringify(mobile)})`);
  }
  const mobileBanner = await page.locator("[data-offline-banner]").boundingBox();
  if (!mobileBanner || mobileBanner.width > 390) fail(`${criteria.mobile} banner width ${mobileBanner?.width}`);
  pass(criteria.mobile);
  await page.setViewportSize({ width: 1280, height: 800 });

  const sockets = [];
  await page.routeWebSocket(/\/v1\/events\/stream$/, (socket) => {
    sockets.push(socket);
  });
  daemon.health = "ok";
  await page.locator("[data-reconnect]").click();
  await page.waitForSelector("[data-offline-banner]", { state: "detached", timeout: 10_000 });
  await page.waitForSelector('[data-stream="open"]', { timeout: 10_000 });
  await page.waitForSelector('[data-card-id="c-offline"]', { timeout: 10_000 });
  if ((await page.locator("[data-link-phase='online']").count()) < 1) fail("link phase did not return online");
  pass(criteria.reconnect);

  const live = sockets.at(-1);
  if (!live) fail("event stream socket was not opened");
  live.close();
  await page.waitForSelector("[data-offline-banner]", { timeout: 10_000 });
  const closedDetail = await page.locator("[data-offline-detail]").innerText();
  const projection = await page.locator('[data-projection="cached"]').innerText();
  const stillThere = await page.locator('[data-card-id="c-offline"]').count();
  if (closedDetail !== EVENT_STREAM_CLOSED || projection !== LAST_BOARD_PROJECTION || stillThere !== 1) {
    fail(`${criteria.cached} (detail=${closedDetail}, projection=${projection}, cards=${stillThere})`);
  }
  pass(criteria.cached);

  if (posts.some((url) => url.includes("/v1/events"))) fail(`${criteria.noPost}: ${posts.join(", ")}`);
  pass(criteria.noPost);

  daemon.health = "down";
  await page.goto(`http://127.0.0.1:${port}/factory?project=jarvis`);
  await page.waitForSelector("[data-offline-banner]", { timeout: 10_000 });
  const factoryTitle = await page.locator("[data-offline-banner] strong").innerText();
  await page.goto(`http://127.0.0.1:${port}/control-room`);
  await page.waitForSelector("[data-offline-banner]", { timeout: 10_000 });
  const controlTitle = await page.locator("[data-offline-banner] strong").innerText();
  if (factoryTitle !== OFFLINE_TITLE || controlTitle !== OFFLINE_TITLE) {
    fail(`${criteria.surfaces} (factory=${factoryTitle}, control=${controlTitle})`);
  }
  pass(criteria.surfaces);

  if (pageErrors.length > 0) fail(`page error: ${pageErrors.join("\n")}`);
  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
