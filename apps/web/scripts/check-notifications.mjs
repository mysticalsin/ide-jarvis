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

function run(command, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: repoRoot });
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

const events = readFileSync(eventsPath, "utf8");
const eventCount = events.split("\n").filter((line) => line.trim()).length;
const sentence = "PTY pool needs you: devon-2 asks permission: run docker compose up.";

await run("cargo", ["build", "-p", "jarvisd"]);
const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-notifications-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});

const webPort = await freePort();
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
  if (!imported.ok) fail(`import ${imported.status} ${await imported.text()}`);

  const listed = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/notifications`);
  if (!listed.ok) fail(`list ${listed.status}`);
  const center = await listed.json();
  if (center.status !== "stub" || center.voice !== "off" || center.spoken !== false) {
    fail(`stub flags ${JSON.stringify(center)}`);
  }
  if (center.event_count !== eventCount) fail(`event_count ${center.event_count} expected ${eventCount}`);
  if (center.notifications.length !== 1) fail(`open count ${center.notifications.length}`);
  if (center.notifications[0].sentence !== sentence) fail(`sentence ${center.notifications[0].sentence}`);
  if (center.notifications[0].event_id !== "e84") fail(`event ${center.notifications[0].event_id}`);
  pass("Needs-you sentence names the card, the agent, and the question");
  pass("The center is a projection of the event log");

  await waitForOk(`http://127.0.0.1:${webPort}/notifications`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${webPort}/notifications?project=jarvis`);
  await page.waitForSelector('[data-status="stub"]');
  await page.waitForSelector("[data-sentence]");

  const banner = await page.locator('[data-banner="stub"]').innerText();
  if (!banner.includes("STUB") || !banner.includes("Voice is off") || !banner.includes("does not write the log")) {
    fail(`banner ${banner}`);
  }
  if ((await page.locator("[data-voice]").getAttribute("data-voice")) !== "off") fail("voice");
  if ((await page.locator("[data-spoken]").getAttribute("data-spoken")) !== "false") fail("spoken");
  const live = await page.locator("[data-live-list]").innerText();
  if (!live.includes(sentence)) fail(`live list ${live}`);
  if (live.includes("MOCK")) fail("live list is marked mock");
  pass("Stub banner says voice is off and dismiss does not write the log");

  const beforeCount = await page.locator("[data-event-count]").getAttribute("data-event-count");
  await page.locator('[data-dismiss="pty-pool:needs_you:e84"]').click();
  await page.waitForSelector('[data-dismiss-result="stub"]');
  const dismissText = await page.locator("[data-dismiss-result]").innerText();
  if (!dismissText.includes("does not write the event log")) fail(`dismiss ${dismissText}`);
  if (!(await page.locator("[data-sentence]").innerText()).includes(sentence)) fail("dismiss removed the item");
  const after = await (await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/notifications`)).json();
  if (String(after.event_count) !== beforeCount) fail(`event_count changed ${beforeCount} -> ${after.event_count}`);
  if (after.notifications[0].sentence !== sentence) fail("dismiss changed the projection");
  pass("Dismiss returns stub and the item stays");

  if ((await page.locator("[data-mock-list]").count()) !== 0) fail("MOCK preview is open by default");
  await page.locator("[data-mock-toggle]").click();
  await page.waitForSelector("[data-mock-list]");
  const mock = await page.locator("[data-mock-list]").innerText();
  if (!mock.includes("MOCK") || !mock.includes("not a live event")) fail(`mock ${mock}`);
  if (!mock.includes("MOCK PTY pool needs you: mock-devon asks permission: run docker compose up.")) {
    fail(`mock sentence ${mock}`);
  }
  const liveAfter = await page.locator("[data-live-list]").innerText();
  if (liveAfter.includes("MOCK")) fail("MOCK preview leaked into the live list");
  pass("MOCK preview is labeled MOCK and is separate from the live list");

  await page.goto(`http://127.0.0.1:${webPort}/notifications?project=empty-project`);
  await page.waitForSelector("[data-empty]");
  const emptyCount = await page.locator("[data-open-count]").getAttribute("data-open-count");
  if (emptyCount !== "0") fail(`empty project open count ${emptyCount}`);
  if ((await page.locator("[data-live-list] li").count()) !== 0) fail("empty project invented a notification");
  pass("An empty project shows no invented notifications");

  await page.goto(`http://127.0.0.1:${webPort}/`);
  const homeHref = await page.locator('a[href="/notifications"]').getAttribute("href");
  if (homeHref !== "/notifications") fail(`home link ${homeHref}`);
  await page.goto(`http://127.0.0.1:${webPort}/notifications?project=jarvis`);
  await page.waitForSelector("[data-notification-center]");
  const railHref = await page.locator('[data-rail] a[href*="/notifications"]').getAttribute("href");
  if (railHref !== "/notifications?project=jarvis") fail(`rail link ${railHref}`);
  const pageText = await page.locator("body").innerText();
  const forbidden = [
    ["T3", " Code"],
    ["T3", "'s"],
    ["t3", "co", "de"],
    ["T3", " logo"],
    ["T3", " name"],
    ["pingdotgg/", "t3", "co", "de"],
  ].map((parts) => parts.join(""));
  for (const name of forbidden) {
    if (pageText.includes(name)) fail(`branding ${name}`);
  }
  pass("The rail links to the center and the page has no upstream editor branding");

  await browser.close();
} catch (error) {
  daemon.kill();
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}

daemon.kill();
web.kill();
pass("notification center checks finished");
