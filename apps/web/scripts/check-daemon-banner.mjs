/**
 * Daemon disconnect banner.
 *
 * Given the jarvisd event stream is open, the daemon-disconnect banner stays hidden.
 * Given the jarvisd websocket drops, the client shows an offline daemon-disconnect banner.
 * The offline banner offers a reconnect affordance.
 * Given jarvisd is still down, reconnect reports the attempt and returns to the offline banner.
 * Given jarvisd is listening again, reconnect opens the event stream and clears the offline banner.
 * The factory canvas shows the same banner and reconnect affordance when its websocket drops.
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const hidden =
  "Given the jarvisd event stream is open, the daemon-disconnect banner stays hidden";
const dropped =
  "Given the jarvisd websocket drops, the client shows an offline daemon-disconnect banner";
const affordance = "The offline banner offers a reconnect affordance";
const retryDown =
  "Given jarvisd is still down, reconnect reports the attempt and returns to the offline banner";
const retryUp =
  "Given jarvisd is listening again, reconnect opens the event stream and clears the offline banner";
const factory =
  "The factory canvas shows the same daemon-disconnect banner and reconnect affordance when its jarvisd websocket drops";
const brandBanner = "The offline banner does not carry upstream editor branding";
const brandGrep = "distributed surfaces pass the branding grep";

const upstream = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];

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

function spawnAndWait(command, args, options = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: repoRoot, stdio: "inherit", ...options });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${command} ${args.join(" ")} exited ${code}`));
    });
  });
}

function stopChild(child) {
  return new Promise((resolve) => {
    if (!child || child.exitCode != null) {
      resolve();
      return;
    }
    let settled = false;
    const done = () => {
      if (settled) return;
      settled = true;
      resolve();
    };
    child.once("exit", done);
    setTimeout(done, 3_000);
    try {
      child.kill("SIGTERM");
    } catch {
      done();
    }
    setTimeout(() => {
      try {
        if (child.exitCode == null) child.kill("SIGKILL");
      } catch {
        done();
      }
    }, 1_000);
  });
}

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // Still starting, or the port is down.
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
}

async function assertHidden(page) {
  await page.waitForSelector('[data-stream="open"]', { timeout: 15_000 });
  await page.waitForTimeout(400);
  if ((await page.locator("[data-daemon-banner]").count()) !== 0) {
    fail(`${hidden}: banner is visible while the stream is open`);
  }
  const stream = await page.locator("[data-stream]").getAttribute("data-stream");
  if (stream !== "open") fail(`${hidden}: stream is ${stream}`);
}

async function assertOffline(page) {
  await page.waitForSelector('[data-daemon-banner="offline"]', { timeout: 15_000 });
  const stream = await page.locator("[data-stream]").getAttribute("data-stream");
  if (stream !== "closed") fail(`${dropped}: stream is ${stream}`);
  const text = (await page.locator("[data-daemon-banner]").innerText()) ?? "";
  const lower = text.toLowerCase();
  if (!lower.includes("daemon disconnected") || !lower.includes("offline")) {
    fail(`${dropped}: banner text ${JSON.stringify(text)}`);
  }
  if (upstream.some((name) => text.includes(name))) fail(`${brandBanner}: ${text}`);
  return text;
}

async function assertAffordance(page) {
  const button = page.locator("[data-daemon-reconnect]");
  if ((await button.count()) !== 1) fail(`${affordance}: reconnect control missing`);
  if (await button.isDisabled()) fail(`${affordance}: reconnect control is disabled while offline`);
  const visible = ((await button.innerText()) ?? "").trim();
  const label = (await button.getAttribute("aria-label")) ?? "";
  if (visible !== "Reconnect" || !/reconnect/i.test(label)) {
    fail(`${affordance}: control reads ${JSON.stringify(visible)} / ${JSON.stringify(label)}`);
  }
}

async function assertRetryWhileDown(page) {
  await page.evaluate(() => {
    const seen = [];
    window.__daemonBannerTrace = seen;
    const snap = () => {
      const el = document.querySelector("[data-daemon-banner]");
      const button = document.querySelector("[data-daemon-reconnect]");
      seen.push({
        state: el ? el.getAttribute("data-daemon-banner") : null,
        text: el ? el.textContent : "",
        disabled: button instanceof HTMLButtonElement ? button.disabled : null,
      });
    };
    const obs = new MutationObserver(snap);
    obs.observe(document.body, {
      subtree: true,
      attributes: true,
      childList: true,
      characterData: true,
    });
  });
  await page.locator("[data-daemon-reconnect]").click();
  await page.waitForSelector('[data-daemon-banner="offline"][data-reconnect-failed="yes"]', {
    timeout: 10_000,
  });
  if (await page.locator("[data-daemon-reconnect]").isDisabled()) {
    fail(`${retryDown}: reconnect stayed disabled after the failed attempt`);
  }
  const text = (await page.locator("[data-daemon-banner]").innerText()) ?? "";
  if (!/daemon disconnected/i.test(text) || !/offline/i.test(text) || !/reconnect attempt failed/i.test(text)) {
    fail(`${retryDown}: ${text}`);
  }
  const trace = await page.evaluate(() => window.__daemonBannerTrace);
  const during = trace.find((row) => row.state === "reconnecting");
  if (!during) fail(`${retryDown}: reconnect did not enter the reconnecting state`);
  if (!/reconnecting to jarvisd/i.test(during.text ?? "")) fail(`${retryDown}: ${during.text}`);
  if (during.disabled !== true) fail(`${retryDown}: reconnect stayed enabled during the attempt`);
}

async function assertRetryWhileUp(page) {
  await page.locator("[data-daemon-reconnect]").click();
  await page.waitForSelector('[data-stream="open"]', { timeout: 15_000 });
  await page.waitForTimeout(300);
  if ((await page.locator("[data-daemon-banner]").count()) !== 0) {
    fail(`${retryUp}: banner remained after the stream opened`);
  }
}

execFileSync("bash", [path.join(repoRoot, "scripts/check-no-t3-branding.sh")], { stdio: "inherit" });
pass(brandGrep);

await spawnAndWait("cargo", ["build", "-p", "jarvisd"]);

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-daemon-banner-"));
const binary = path.join(repoRoot, "target/debug/jarvisd");
let daemon = null;

function startDaemon() {
  const child = spawn(binary, ["--port", String(apiPort), "--data-dir", dataDir], {
    cwd: repoRoot,
    stdio: "ignore",
  });
  daemon = child;
  return child;
}

async function ensureDaemon() {
  for (let attempt = 0; attempt < 20; attempt += 1) {
    const child = startDaemon();
    const started = Date.now();
    while (Date.now() - started < 8_000) {
      if (child.exitCode != null) break;
      try {
        const response = await fetch(`http://127.0.0.1:${apiPort}/v1/health`);
        if (response.ok) return;
      } catch {
        // Not listening yet.
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    await stopChild(child);
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
  fail("jarvisd did not stay listening on the event-stream port");
}

const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
  {
    cwd: webRoot,
    env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
    stdio: "ignore",
  },
);

const stream = encodeURIComponent(`ws://127.0.0.1:${apiPort}`);
let code = 0;
let browser = null;

try {
  await ensureDaemon();
  await waitForOk(`http://127.0.0.1:${webPort}/board`);

  browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const streamOf = (route) =>
    `http://127.0.0.1:${webPort}${route}?project=jarvis&stream=${stream}`;

  await page.goto(streamOf("/board"));
  await assertHidden(page);
  pass(hidden);

  await stopChild(daemon);
  daemon = null;
  const bannerText = await assertOffline(page);
  pass(dropped);
  await assertAffordance(page);
  pass(affordance);
  if (upstream.some((name) => bannerText.includes(name))) fail(brandBanner);
  pass(brandBanner);

  await assertRetryWhileDown(page);
  pass(retryDown);

  await ensureDaemon();
  await assertRetryWhileUp(page);
  pass(retryUp);

  await page.goto(streamOf("/factory"));
  await page.waitForSelector("[data-factory-canvas]");
  await assertHidden(page);
  await stopChild(daemon);
  daemon = null;
  await assertOffline(page);
  await assertAffordance(page);
  await ensureDaemon();
  await assertRetryWhileUp(page);
  pass(factory);

  await browser.close();
  browser = null;
} catch (error) {
  console.error(`FAIL: ${error instanceof Error ? error.message : error}`);
  code = 1;
} finally {
  if (browser) await browser.close().catch(() => {});
  await stopChild(daemon);
  await stopChild(web);
}
process.exit(code);
