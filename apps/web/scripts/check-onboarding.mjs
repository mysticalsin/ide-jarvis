import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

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
      if (response.ok) return response;
    } catch {
      // The server is still starting.
    }
    if (Date.now() - started > 180_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
}

function spawnGroup(command, args, options) {
  const child = spawn(command, args, {
    ...options,
    detached: true,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let log = "";
  child.stdout?.on("data", (chunk) => {
    log += chunk;
  });
  child.stderr?.on("data", (chunk) => {
    log += chunk;
  });
  return {
    child,
    log: () => log,
    stop() {
      if (!child.pid) return;
      try {
        process.kill(-child.pid, "SIGTERM");
      } catch {
        child.kill();
      }
    },
  };
}

function spawnVite(port, api) {
  return spawnGroup(
    "pnpm",
    ["exec", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
    { cwd: webRoot, env: { ...process.env, JARVIS_API: api } },
  );
}

const howTo = readFileSync(path.join(repoRoot, "HOW_TO_RUN.md"), "utf8");
const required = [
  "cargo run -p jarvisd -- --data-dir .jarvis-data",
  "pnpm --dir apps/web dev",
  "cargo run -p jarvisctl -- board examples/events.jsonl",
  "127.0.0.1:7341",
  "127.0.0.1:4173",
  "JARVIS_API",
  "examples/events.jsonl",
  "US-011",
  "US-014",
  "US-023",
  "stay open",
  "factory not connected",
  "daemon not reachable",
  "MOCK",
];
for (const snippet of required) {
  if (!howTo.includes(snippet)) fail(`HOW_TO_RUN missing ${snippet}`);
}
if (/VERDICT:\s*PASS/.test(howTo) || howTo.includes("passes: true")) {
  fail("HOW_TO_RUN records a pass");
}
pass("HOW_TO_RUN names the daemon, the web client, the replay, and the open stories");

const closed = await freePort();
const downPort = await freePort();
const down = spawnVite(downPort, `http://127.0.0.1:${closed}`);

const dataDir = mkdtempSync(path.join(tmpdir(), "jarvis-onboarding-"));
const daemonPort = await freePort();
const daemon = spawnGroup(
  "cargo",
  ["run", "-q", "-p", "jarvisd", "--", "--port", String(daemonPort), "--data-dir", dataDir],
  { cwd: repoRoot },
);

let up = null;

try {
  await waitForOk(`http://127.0.0.1:${downPort}/`);
  const browser = await chromium.launch();
  const downPage = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await downPage.goto(`http://127.0.0.1:${downPort}/`);
  await downPage.waitForSelector('[data-daemon="down"]');
  const downText = (await downPage.locator("[data-daemon]").innerText()).trim();
  if (downText !== "daemon not reachable") fail(`down probe text (${downText})`);
  if (await downPage.locator("[data-daemon-version]").getAttribute("data-daemon-version")) {
    fail("down probe invented a version");
  }
  pass("the start screen says daemon not reachable when the health probe fails");

  const commands = {
    daemon: "cargo run -p jarvisd -- --data-dir .jarvis-data",
    web: "pnpm --dir apps/web dev",
    replay: "cargo run -p jarvisctl -- board examples/events.jsonl",
  };
  for (const [name, command] of Object.entries(commands)) {
    const shown = (await downPage.locator(`[data-command="${name}"]`).innerText()).trim();
    if (shown !== command || !howTo.includes(command)) fail(`command ${name} (${shown})`);
  }
  pass("the start screen shows the same daemon, web, and replay commands as HOW_TO_RUN");

  const open = await downPage.locator("[data-open-stories]").getAttribute("data-open-stories");
  const openText = await downPage.locator("[data-open-stories]").innerText();
  if (open !== "US-011 US-014 US-023") fail(`open stories (${open})`);
  if (!openText.includes("stay open") || !openText.includes("424")) {
    fail(`open story copy (${openText})`);
  }
  pass("the start screen leaves US-011, US-014, and US-023 open");

  if ((await downPage.locator('a[href*="universe"]').count()) !== 0) {
    fail("start screen offers Universe while the flag is off");
  }
  const offUniverse = await downPage.locator('[data-surface="universe"]').innerText();
  if (!offUniverse.includes("MOCK")) fail(`universe off copy (${offUniverse})`);
  pass("Universe stays off and is labeled MOCK until the prep flag is on");

  await downPage.goto(`http://127.0.0.1:${downPort}/?universe=1`);
  await downPage.waitForSelector('[data-mock="MOCK"]');
  const mockHref = await downPage.locator('[data-surface="universe"]').getAttribute("href");
  const mockText = await downPage.locator('[data-surface="universe"]').innerText();
  if (mockHref !== "/universe?universe=1" || !mockText.includes("MOCK")) {
    fail(`universe prep link (${mockHref}, ${mockText})`);
  }
  pass("the prep link is labeled MOCK");

  await downPage.close();
  down.stop();
  const released = Date.now();
  for (;;) {
    const open = await new Promise((resolve) => {
      const socket = net.connect({ host: "127.0.0.1", port: downPort }, () => {
        socket.end();
        resolve(true);
      });
      socket.on("error", () => resolve(false));
    });
    if (!open) break;
    if (Date.now() - released > 10_000) fail(`vite on ${downPort} stayed up`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }

  const healthResponse = await waitForOk(`http://127.0.0.1:${daemonPort}/v1/health`);
  const health = await healthResponse.json();
  if (health.status !== "ok" || typeof health.version !== "string") {
    fail(`jarvisd health ${JSON.stringify(health)}\n${daemon.log()}`);
  }
  const upPort = await freePort();
  up = spawnVite(upPort, `http://127.0.0.1:${daemonPort}`);
  await waitForOk(`http://127.0.0.1:${upPort}/`);
  const upPage = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await upPage.goto(`http://127.0.0.1:${upPort}/`);
  await upPage.waitForSelector('[data-daemon="ok"]');
  const version = await upPage.locator("[data-daemon]").getAttribute("data-daemon-version");
  const upText = (await upPage.locator("[data-daemon]").innerText()).trim();
  if (version !== health.version || upText !== `Daemon ok · ${health.version}`) {
    fail(`ok probe (${upText}, version ${version}, health ${health.version})`);
  }
  pass("the start screen shows the live daemon version when the health probe succeeds");

  await browser.close();
} catch (error) {
  const message = error instanceof Error ? error.message : String(error);
  console.error(message);
  if (down.log()) console.error(down.log());
  if (up?.log()) console.error(up.log());
  if (daemon.log()) console.error(daemon.log());
  process.exitCode = 1;
} finally {
  down.stop();
  up?.stop();
  daemon.stop();
}

if (process.exitCode) process.exit(process.exitCode);
