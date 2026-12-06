/**
 * Production polish for loading, empty, and error states.
 * Each PASS line is one criterion. These checks do not mark a Stage 1 story passed.
 *
 * - Board loading state is a finished status, not a blank canvas
 * - Board error state names the failure and offers retry
 * - An empty board says there are no cards
 * - Factory loading state is a finished status inside the canvas
 * - Factory shell uses the board rail and inspector widths
 * - Factory error state names the failure and offers retry
 * - Factory shell stacks to one column on a narrow viewport
 * - Registry loading does not claim the catalog is empty
 * - Registry unavailable state names the failure
 * - Registry empty install list says Nothing installed once the registry is ready
 * - Control Room loading state shows before the inspector responds
 * - Control Room empty state still says no workspace yet
 * - Skip link becomes visible on focus
 * - Board controls hover with the theme mix, not a hard-coded panel color
 * - Surface title contrast stays at least 4.5:1
 * - Home keeps the Universe prep marked MOCK
 * - Universe prep banner still says MOCK, STUB, and Stage 2 prep
 */
import { spawn } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function fail(criterion, detail) {
  console.error(`FAIL: ${criterion}`);
  if (detail) console.error(detail);
  web.kill();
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

function defer() {
  let resolve;
  const promise = new Promise((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function luminance(color) {
  const parts = color.match(/\d+/g);
  if (!parts || parts.length < 3) return null;
  const channels = parts.slice(0, 3).map((part) => {
    const value = Number(part) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
}

function contrast(foreground, background) {
  const fg = luminance(foreground);
  const bg = luminance(background);
  if (fg == null || bg == null) return 0;
  const [hi, lo] = fg > bg ? [fg, bg] : [bg, fg];
  return (hi + 0.05) / (lo + 0.05);
}

function waitForServer(url) {
  const started = Date.now();
  return (async () => {
    for (;;) {
      try {
        if ((await fetch(url)).ok) return;
      } catch {
        // Vite is still starting.
      }
      if (Date.now() - started > 20_000) fail("Vite did not start", webLog);
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  })();
}

const emptyBoard = {
  project_id: "jarvis",
  lanes: [],
  rejected: [],
  factory_status: "factory not connected",
  factory_tickets: [],
};

const plainCard = {
  id: "plain",
  title: "No workspace",
  lane: "ideas",
  agent_id: null,
  branch: null,
  author_family: null,
  needs_input: null,
  blocked: null,
  ci_passed: null,
  pr: null,
  gate_failures: 0,
  history: [{ lane: "ideas", entered_ms: 1, left_ms: null }],
  eta: null,
};

const cardBoard = {
  ...emptyBoard,
  lanes: [{ lane: "ideas", cards: [plainCard] }],
};

const inspectorBody = {
  card_id: "plain",
  terminal_id: null,
  workspace: null,
  events: [],
};

const port = await freePort();
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
  { cwd: webRoot, stdio: ["ignore", "pipe", "pipe"] },
);
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

const boardHold = defer();
const factoryHold = defer();
const registryHold = defer();
const inspectorHold = defer();
let boardMode = "hold";
let factoryMode = "hold";
let registryMode = "hold";
let inspectorMode = "hold";

try {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.route("**/v1/agents**", (route) =>
    route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ agents: [] }),
    }),
  );
  await page.route("**/v1/projects/**/board**", async (route) => {
    if (boardMode === "hold") await boardHold.promise;
    if (boardMode === "fail" || boardMode === "hold") {
      await route.fulfill({ status: 503, contentType: "text/plain", body: "unavailable" });
      return;
    }
    const body = boardMode === "card" ? cardBoard : emptyBoard;
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify(body),
    });
  });
  await page.route("**/v1/projects/**/factory**", async (route) => {
    if (factoryMode === "hold") await factoryHold.promise;
    if (factoryMode === "fail" || factoryMode === "hold") {
      await route.fulfill({ status: 503, contentType: "text/plain", body: "unavailable" });
      return;
    }
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        project_id: "jarvis",
        template: "Software factory 12-stage",
        source: "event_log",
        stages: [],
        edges: [],
      }),
    });
  });
  await page.route("**/v1/marketplace**", async (route) => {
    if (registryMode === "hold") await registryHold.promise;
    const status = registryMode === "ok" ? 200 : 503;
    await route.fulfill({
      status,
      contentType: "application/json",
      body: JSON.stringify({ entries: [] }),
    });
  });
  await page.route("**/v1/registry**", async (route) => {
    if (registryMode === "hold") await registryHold.promise;
    const status = registryMode === "ok" ? 200 : 503;
    await route.fulfill({
      status,
      contentType: "application/json",
      body: JSON.stringify({ entries: [] }),
    });
  });
  await page.route("**/v1/skills**", async (route) => {
    if (registryMode === "hold") await registryHold.promise;
    const status = registryMode === "ok" ? 200 : 503;
    await route.fulfill({
      status,
      contentType: "application/json",
      body: JSON.stringify({ entries: [] }),
    });
  });
  await page.route("**/v1/cards/**/inspector**", async (route) => {
    if (inspectorMode === "hold") await inspectorHold.promise;
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify(inspectorBody),
    });
  });

  const origin = `http://127.0.0.1:${port}`;
  await waitForServer(`${origin}/board`);
  await page.goto(`${origin}/board?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('[data-surface-state="loading"]');
  const loadingText = await page.locator('[data-surface-state="loading"]').innerText();
  if (!loadingText.includes("Loading board…")) {
    fail("Board loading state is a finished status, not a blank canvas", loadingText);
  }
  const loadingRole = await page.locator('[data-surface-state="loading"]').getAttribute("role");
  if (loadingRole !== "status") {
    fail("Board loading state is a finished status, not a blank canvas", `role=${loadingRole}`);
  }
  pass("Board loading state is a finished status, not a blank canvas");

  const skip = page.locator(".skip-link");
  await skip.focus();
  const skipBox = await skip.boundingBox();
  if (!skipBox || skipBox.y < 0 || skipBox.height < 24) {
    fail("Skip link becomes visible on focus", JSON.stringify(skipBox));
  }
  pass("Skip link becomes visible on focus");

  const idea = page.getByRole("button", { name: "New idea" });
  const resting = await idea.evaluate((node) => getComputedStyle(node).backgroundColor);
  await idea.hover();
  const hovered = await idea.evaluate((node) => getComputedStyle(node).backgroundColor);
  if (hovered === "rgb(22, 27, 36)" || hovered === resting) {
    fail("Board controls hover with the theme mix, not a hard-coded panel color", `${resting} -> ${hovered}`);
  }
  pass("Board controls hover with the theme mix, not a hard-coded panel color");

  boardMode = "fail";
  boardHold.resolve();
  await page.waitForSelector('[data-surface-state="error"]');
  const errorText = await page.locator('[data-surface-state="error"]').innerText();
  if (!errorText.includes("board request failed: 503") || !errorText.includes("Retry")) {
    fail("Board error state names the failure and offers retry", errorText);
  }
  const errorRole = await page.locator('[data-surface-state="error"]').getAttribute("role");
  if (errorRole !== "alert") {
    fail("Board error state names the failure and offers retry", `role=${errorRole}`);
  }
  const titleContrast = await page.locator(".surface-error .surface-title").evaluate((node) => {
    const title = getComputedStyle(node).color;
    let current = node.parentElement;
    let background = "rgba(0, 0, 0, 0)";
    while (current) {
      const color = getComputedStyle(current).backgroundColor;
      if (color && color !== "rgba(0, 0, 0, 0)" && color !== "transparent") {
        background = color;
        break;
      }
      current = current.parentElement;
    }
    return { title, background };
  });
  pass("Board error state names the failure and offers retry");

  boardMode = "ok";
  await page.getByRole("button", { name: "Retry" }).click();
  await page.waitForSelector("[data-merge-empty]");
  const emptyCards = (await page.locator("[data-merge-empty]").innerText()).trim();
  if (emptyCards !== "No cards") {
    fail("An empty board says there are no cards", emptyCards);
  }
  pass("An empty board says there are no cards");

  const ratio = contrast(titleContrast.title, titleContrast.background);
  if (ratio < 4.5) {
    fail(
      "Surface title contrast stays at least 4.5:1",
      `${titleContrast.title} on ${titleContrast.background} = ${ratio.toFixed(2)}`,
    );
  }
  pass("Surface title contrast stays at least 4.5:1");

  factoryMode = "hold";
  await page.goto(`${origin}/factory?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('[data-factory-canvas] [data-surface-state="loading"]');
  const factoryLoading = await page.locator('[data-factory-canvas] [data-surface-state="loading"]').innerText();
  if (!factoryLoading.includes("Loading projection…")) {
    fail("Factory loading state is a finished status inside the canvas", factoryLoading);
  }
  pass("Factory loading state is a finished status inside the canvas");

  const columns = await page.locator(".factory-shell").evaluate((node) => getComputedStyle(node).gridTemplateColumns);
  const tracks = columns.split(" ").filter(Boolean);
  if (tracks.length !== 3 || !tracks[0].startsWith("256") || !tracks[2].startsWith("352")) {
    fail("Factory shell uses the board rail and inspector widths", columns);
  }
  pass("Factory shell uses the board rail and inspector widths");

  await page.setViewportSize({ width: 800, height: 700 });
  const stacked = await page.locator(".factory-shell").evaluate((node) => getComputedStyle(node).gridTemplateColumns);
  if (stacked.split(" ").filter(Boolean).length !== 1) {
    fail("Factory shell stacks to one column on a narrow viewport", stacked);
  }
  pass("Factory shell stacks to one column on a narrow viewport");
  await page.setViewportSize({ width: 1280, height: 800 });

  factoryMode = "fail";
  factoryHold.resolve();
  await page.waitForSelector('[data-factory-canvas] [data-surface-state="error"]');
  const factoryError = await page.locator('[data-factory-canvas] [data-surface-state="error"]').innerText();
  if (!factoryError.includes("factory request failed: 503") || !factoryError.includes("Retry")) {
    fail("Factory error state names the failure and offers retry", factoryError);
  }
  if (/\btokens\b/i.test(factoryError) || /\bcost\b/i.test(factoryError)) {
    fail("Factory error state names the failure and offers retry", factoryError);
  }
  pass("Factory error state names the failure and offers retry");

  await page.goto(`${origin}/registry`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('[data-page="runtime-registry"][data-status="loading"]');
  const registryLoading = await page.locator('[data-page="runtime-registry"]').innerText();
  if (registryLoading.includes("Nothing installed")) {
    fail("Registry loading does not claim the catalog is empty", registryLoading);
  }
  if (!registryLoading.includes("Loading registry…")) {
    fail("Registry loading does not claim the catalog is empty", registryLoading);
  }
  pass("Registry loading does not claim the catalog is empty");

  registryMode = "fail";
  registryHold.resolve();
  await page.waitForSelector('[data-page="runtime-registry"][data-status="unavailable"]');
  const unavailable = await page.locator("[data-error]").innerText();
  if (unavailable !== "Registry unavailable") {
    fail("Registry unavailable state names the failure", unavailable);
  }
  const unavailablePage = await page.locator('[data-page="runtime-registry"]').innerText();
  if (unavailablePage.includes("Nothing installed")) {
    fail("Registry unavailable state names the failure", unavailablePage);
  }
  pass("Registry unavailable state names the failure");

  registryMode = "ok";
  await page.getByRole("button", { name: "Retry" }).click();
  await page.waitForSelector('[data-page="runtime-registry"][data-status="ready"]');
  const installed = await page.locator('[data-section="runtime-registry"]').innerText();
  if (!installed.includes("Nothing installed.")) {
    fail("Registry empty install list says Nothing installed once the registry is ready", installed);
  }
  pass("Registry empty install list says Nothing installed once the registry is ready");

  boardMode = "card";
  inspectorMode = "hold";
  await page.goto(`${origin}/board?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('[data-card-id="plain"]');
  await page.locator('[data-card-id="plain"]').click();
  await page.waitForSelector('[data-control-room] [data-surface-state="loading"]');
  const roomLoading = await page.locator("[data-control-room]").textContent();
  if (!roomLoading?.includes("Control Room") || !roomLoading.includes("Loading workspace…")) {
    fail("Control Room loading state shows before the inspector responds", roomLoading);
  }
  pass("Control Room loading state shows before the inspector responds");

  inspectorHold.resolve();
  await page.waitForSelector('[data-empty="terminal"]');
  const terminalEmpty = await page.locator('[data-empty="terminal"]').textContent();
  if (terminalEmpty !== "no workspace yet") {
    fail("Control Room empty state still says no workspace yet", terminalEmpty);
  }
  await page.locator('[data-tab="diff"]').click();
  const diffEmpty = await page.locator('[data-empty="diff"]').textContent();
  if (diffEmpty !== "no workspace yet") {
    fail("Control Room empty state still says no workspace yet", diffEmpty);
  }
  const roomEmpty = await page.locator("[data-control-room]").textContent();
  if (!roomEmpty?.includes("Diff") || !roomEmpty.includes("no workspace yet")) {
    fail("Control Room empty state still says no workspace yet", roomEmpty);
  }
  pass("Control Room empty state still says no workspace yet");

  await page.goto(`${origin}/`, { waitUntil: "domcontentloaded" });
  const home = await page.locator(".home").innerText();
  if (!home.includes("MOCK fixture") || home.includes("Universe prep")) {
    fail("Home keeps the Universe prep marked MOCK", home);
  }
  pass("Home keeps the Universe prep marked MOCK");

  await page.goto(`${origin}/universe?universe=1`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector('[data-banner="stub"]');
  const banner = await page.locator('[data-banner="stub"]').innerText();
  if (!banner.includes("MOCK") || !banner.includes("STUB") || !banner.includes("Stage 2 prep")) {
    fail("Universe prep banner still says MOCK, STUB, and Stage 2 prep", banner);
  }
  const stub = await page.locator("[data-stub]").getAttribute("data-stub");
  if (stub !== "MOCK") {
    fail("Universe prep banner still says MOCK, STUB, and Stage 2 prep", `data-stub=${stub}`);
  }
  pass("Universe prep banner still says MOCK, STUB, and Stage 2 prep");

  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
