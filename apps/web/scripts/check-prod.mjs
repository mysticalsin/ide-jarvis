import { spawn, spawnSync } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const daemon = "http://127.0.0.1:7341";

function fail(message) {
  console.error(`FAIL ${message}`);
  process.exit(1);
}

function pass(criterion) {
  console.log(`PASS: ${criterion}`);
}

async function abort(route) {
  try {
    await route.abort();
  } catch (error) {
    if (!String(error).includes("already handled")) throw error;
  }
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

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/daemon.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail("jarvisd URL checks");
pass("jarvisd URL resolution order is query, desktop, VITE_JARVISD_URL, then same-origin");

const badBuild = spawnSync(process.execPath, ["scripts/build-prod.mjs"], {
  cwd: webRoot,
  env: { ...process.env, VITE_JARVISD_URL: "ftp://jarvisd.invalid" },
  encoding: "utf8",
});
if (badBuild.status === 0) fail("production build accepted a non-http jarvisd URL");
if (!String(badBuild.stderr).includes("http or https") && !String(badBuild.stdout).includes("http or https")) {
  fail(`production build rejection did not name the scheme\n${badBuild.stderr}\n${badBuild.stdout}`);
}
pass("production build rejects a jarvisd URL that is not http(s)");

const port = await freePort();
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(port), "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, VITE_JARVISD_URL: daemon },
  stdio: ["ignore", "pipe", "pipe"],
});
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

const origin = `http://127.0.0.1:${port}`;

try {
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`${origin}/`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });

  await page.goto(`${origin}/`);
  const bakedSource = await page.locator("html").getAttribute("data-jarvisd-source");
  const bakedUrl = await page.locator("html").getAttribute("data-jarvisd");
  if (bakedSource !== "env" || bakedUrl !== daemon) {
    fail(`production client reads VITE_JARVISD_URL (source=${bakedSource} url=${bakedUrl})`);
  }
  pass("production client reads VITE_JARVISD_URL");

  await page.goto(`${origin}/?daemon=http://127.0.0.1:9999/`);
  const querySource = await page.locator("html").getAttribute("data-jarvisd-source");
  const queryUrl = await page.locator("html").getAttribute("data-jarvisd");
  if (querySource !== "query" || queryUrl !== "http://127.0.0.1:9999") {
    fail(`query daemon overrides the baked jarvisd URL (source=${querySource} url=${queryUrl})`);
  }
  pass("query daemon overrides the baked jarvisd URL");

  await page.goto(`${origin}/?probe=error-boundary`);
  await page.waitForSelector("[data-error-boundary]");
  const message = await page.locator("[data-error-message]").innerText();
  if (message !== "probe: error boundary") fail(`error boundary message: ${message}`);
  if ((await page.locator("[data-fleet-agent]").count()) !== 0) fail("error boundary rendered an agent");
  if ((await page.locator("[data-error-reload]").count()) !== 1) fail("error boundary has no reload");
  pass("error boundary shows the failure and no agents");

  await page.goto(`${origin}/codemirror?lines=20`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector("[data-loading='editor']");
  const editorLoading = await page.locator("[data-loading='editor']").first().innerText();
  if (!/Loading editor|Opening the file/.test(editorLoading)) {
    fail(`editor loading state: ${editorLoading}`);
  }
  if ((await page.locator("[data-fleet-agent]").count()) !== 0) fail("editor loading rendered an agent");
  pass("editor loading is labeled and shows no agents");

  await page.goto(`${origin}/universe?universe=1`);
  await page.waitForSelector("[data-banner]");
  const banner = await page.locator("[data-banner]").innerText();
  if (!banner.includes("MOCK")) fail(`universe prep banner: ${banner}`);
  if ((await page.locator("[data-fleet-agent]").count()) !== 0) fail("universe prep rendered a fleet agent");
  pass("universe prep is labeled MOCK");

  let releaseBoard;
  const boardGate = new Promise((resolve) => {
    releaseBoard = resolve;
  });
  const holdBoard = async (route) => {
    const url = route.request().url();
    if (url.includes("/agents")) {
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ agents: [{ id: "placeholder-agent", family: "other" }] }),
      });
      return;
    }
    if (url.includes("/board")) {
      await boardGate;
      await abort(route);
      return;
    }
    await abort(route);
  };
  await page.route("**/v1/**", holdBoard);
  try {
    await page.goto(`${origin}/board?project=jarvis`);
    await page.waitForSelector("[data-loading='board']");
    const text = await page.locator("body").innerText();
    if (text.includes("placeholder-agent")) fail("board loading rendered placeholder-agent");
    if ((await page.locator("[data-fleet-agent]").count()) !== 0) fail("board loading rendered a fleet agent");
    if ((await page.locator("[data-card-id]").count()) !== 0) fail("board loading rendered a card");
    const status = await page.locator("[data-factory-status]").innerText();
    if (status !== "Loading board…") fail(`board loading factory pill: ${status}`);
    pass("board loading shows no agents");
  } finally {
    releaseBoard();
    await page.unroute("**/v1/**", holdBoard);
  }

  let releaseFactory;
  const factoryGate = new Promise((resolve) => {
    releaseFactory = resolve;
  });
  const holdFactory = async (route) => {
    const url = route.request().url();
    if (url.includes("/factory")) {
      await factoryGate;
      await abort(route);
      return;
    }
    await abort(route);
  };
  await page.route("**/v1/**", holdFactory);
  try {
    await page.goto(`${origin}/factory?project=jarvis`);
    await page.waitForSelector("[data-loading='factory']");
    const factoryText = await page.locator(".factory-shell").innerText();
    if (factoryText.includes("Select a stage")) fail("factory loading asked to select a stage");
    if ((await page.locator("[data-card-id], .stage-card-agent, [data-stage]").count()) !== 0) {
      fail("factory loading rendered stages or agents");
    }
    pass("factory loading shows no stage cards");
  } finally {
    releaseFactory();
    await page.unroute("**/v1/**", holdFactory);
  }

  const card = {
    id: "plain",
    title: "Plain",
    lane: "ready",
    agent_id: null,
    branch: null,
    author_family: null,
    needs_input: null,
    blocked: null,
    ci_passed: null,
    pr: null,
    gate_failures: 0,
    history: [{ lane: "ready", entered_ms: 0, left_ms: null }],
    eta: null,
  };
  const board = {
    project_id: "jarvis",
    lanes: [{ lane: "ready", cards: [card] }],
    rejected: [],
    factory_status: "factory not connected",
  };
  let releaseInspector;
  const inspectorGate = new Promise((resolve) => {
    releaseInspector = resolve;
  });
  const holdInspector = async (route) => {
    const url = route.request().url();
    if (url.includes("/inspector")) {
      await inspectorGate;
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          card_id: "plain",
          terminal_id: null,
          workspace: null,
          events: [],
        }),
      });
      return;
    }
    if (url.includes("/board")) {
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify(board),
      });
      return;
    }
    if (url.includes("/agents")) {
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ agents: [] }),
      });
      return;
    }
    await abort(route);
  };
  await page.route("**/v1/**", holdInspector);
  try {
    await page.goto(`${origin}/board?project=jarvis`);
    await page.locator("[data-card-id='plain']").click();
    await page.waitForSelector("[data-loading='inspector']");
    if ((await page.locator(".xterm").count()) !== 0) fail("inspector loading rendered a terminal");
    if ((await page.locator("[data-empty='terminal']").count()) !== 0) {
      fail("inspector loading claimed there was no workspace");
    }
    pass("inspector loading shows no terminal");
    releaseInspector();
    await page.waitForSelector("[data-empty='terminal']");
    const empty = await page.locator("[data-empty='terminal']").innerText();
    if (empty !== "no workspace yet") fail(`inspector empty state: ${empty}`);
    pass("inspector empty state follows a finished load");
  } finally {
    releaseInspector();
    await page.unroute("**/v1/**", holdInspector);
  }

  await browser.close();
} catch (error) {
  console.error(webLog);
  throw error;
} finally {
  web.kill();
}
