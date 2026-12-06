import { spawn } from "node:child_process";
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

function same(left, right) {
  if (Object.is(left, right)) return true;
  if (typeof left !== "object" || typeof right !== "object" || left == null || right == null) return false;
  if (Array.isArray(left) || Array.isArray(right)) {
    if (!Array.isArray(left) || !Array.isArray(right) || left.length !== right.length) return false;
    return left.every((item, index) => same(item, right[index]));
  }
  const keys = new Set([...Object.keys(left), ...Object.keys(right)]);
  for (const key of keys) {
    if (!same(left[key], right[key])) return false;
  }
  return true;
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

function cardInLane(snapshot, laneName, cardId) {
  const lane = snapshot.lanes.find((item) => item.lane === laneName);
  return lane?.cards.some((card) => card.id === cardId) ?? false;
}

const events = readFileSync(eventsPath, "utf8");
const now = events
  .split("\n")
  .filter((line) => line.trim())
  .reduce((max, line) => Math.max(max, JSON.parse(line).ts_ms), 0);

await run("cargo", ["build", "-p", "jarvisd", "-p", "jarvisctl"]);
const cli = JSON.parse(
  (
    await run(path.join(repoRoot, "target/debug/jarvisctl"), [
      "board",
      eventsPath,
      "--snapshot",
      "--now",
      String(now),
      "--project",
      "jarvis",
    ])
  ).stdout,
);

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-snapshot-"));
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
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: events,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  const live = await fetch(
    `http://127.0.0.1:${apiPort}/v1/projects/jarvis/board/snapshot?now=${now}`,
  ).then((response) => response.json());
  if (!same(live, cli)) fail("daemon snapshot differs from jarvisctl --snapshot");
  if (live.schema !== "jarvis.board.snapshot/v1") fail(`schema ${live.schema}`);
  if (live.source !== "event-log") fail(`source ${live.source}`);
  if (live.label != null) fail("event-log snapshot must not carry a MOCK label");
  if (!cardInLane(live, "needs_you", "pty-pool")) fail("pty-pool is not in needs_you");
  if (live.rejected.length !== 1 || live.rejected[0].reason !== "SameFamilyReview") {
    fail(`rejected ${JSON.stringify(live.rejected)}`);
  }
  const branded = JSON.stringify(live);
  const banned = ["T3" + " Code", "t3" + "code"];
  if (banned.some((name) => branded.includes(name))) fail("upstream editor branding in the snapshot");

  await waitForOk(`http://127.0.0.1:${webPort}/board`);
  const browser = await chromium.launch();
  const page = await browser.newPage();

  await page.goto(`http://127.0.0.1:${webPort}/board?fixture=mock`);
  await page.waitForSelector("[data-board-fixture='MOCK']");
  const fixtureBanner = await page.locator("[data-banner='stub']").innerText();
  if (!fixtureBanner.includes("MOCK")) fail(`fixture banner ${fixtureBanner}`);
  const mockClick = page.waitForEvent("download");
  await page.locator("[data-export-snapshot='MOCK']").click();
  const mockDownload = await mockClick;
  if (mockDownload.suggestedFilename() !== "board-snapshot-MOCK.json") {
    fail(`mock filename ${mockDownload.suggestedFilename()}`);
  }
  const mockPath = await mockDownload.path();
  if (!mockPath) fail("mock download has no file");
  const mockBody = JSON.parse(readFileSync(mockPath, "utf8"));
  if (mockBody.label !== "MOCK" || mockBody.source !== "fixture") {
    fail(`mock snapshot ${JSON.stringify(mockBody).slice(0, 200)}`);
  }
  if (!mockBody.lanes.some((lane) => lane.cards.some((card) => String(card.title).includes("MOCK")))) {
    fail("mock snapshot card is not labelled MOCK");
  }

  await page.goto(
    `http://127.0.0.1:${webPort}/board?project=jarvis&now=${now}&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector("[data-export-snapshot='live']");
  const liveLabel = await page.locator("[data-export-snapshot='live']").innerText();
  if (liveLabel !== "Export snapshot") fail(`live button ${liveLabel}`);
  if (liveLabel.includes("MOCK")) fail("live export is labelled MOCK");
  const liveClick = page.waitForEvent("download");
  await page.locator("[data-export-snapshot='live']").click();
  const liveDownload = await liveClick;
  if (liveDownload.suggestedFilename() !== "board-snapshot.json") {
    fail(`live filename ${liveDownload.suggestedFilename()}`);
  }
  const livePath = await liveDownload.path();
  if (!livePath) fail("live download has no file");
  const saved = JSON.parse(readFileSync(livePath, "utf8"));
  if (!same(saved, live)) fail("downloaded snapshot differs from the daemon");
  if (saved.label != null || saved.source !== "event-log") fail("downloaded file is not an event-log snapshot");
  if (!cardInLane(saved, "needs_you", "pty-pool")) fail("download is missing pty-pool");

  await browser.close();
  console.log("board snapshot JSON matches jarvisctl, the daemon, and the live download; the fixture is labelled MOCK");
} catch (error) {
  fail(`${error instanceof Error ? error.stack : error}\n${webLog}`);
} finally {
  daemon.kill();
  web.kill();
}
