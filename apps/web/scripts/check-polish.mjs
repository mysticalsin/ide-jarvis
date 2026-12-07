import { execFileSync, spawn } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

function fail(message) {
  throw new Error(message);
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
console.log("checked: distributed surfaces pass the branding grep");

const port = await freePort();
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
  { cwd: webRoot, stdio: ["ignore", "pipe", "pipe"] },
);
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

try {
  await waitForOk(`http://127.0.0.1:${port}/board?project=jarvis`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${port}/board?project=jarvis`);
  await page.waitForSelector("[data-app-shell]");
  await page.waitForSelector('[data-empty="inspector"]');

  const entry = page.locator("[data-rail] [data-control-room-entry]");
  if ((await entry.count()) !== 1) fail("control room entry missing from the rail");
  const entryText = (await entry.innerText()) ?? "";
  const entryHref = (await entry.getAttribute("href")) ?? "";
  if (!entryText.includes("Control Room") || !entryHref.startsWith("/control-room")) {
    fail(`rail entry should open real Control Room (${entryText}, ${entryHref})`);
  }
  console.log("checked: rail Control Room entry links to real /control-room");

  const resting = (await page.locator('[data-empty="inspector"]').innerText()) ?? "";
  if (resting !== "Select a card") fail(`inspector empty state (${resting})`);
  const restBox = await page.locator('[data-empty="inspector"]').boundingBox();
  if (!restBox || restBox.width < 4 || restBox.height < 4) {
    fail(`inspector empty state is not visible (${JSON.stringify(restBox)})`);
  }
  console.log("checked: card inspector rests on Select a card");

  await entry.click();
  await page.waitForSelector(".control-room");
  const liveHeading = (await page.locator("h1").innerText()) ?? "";
  if (liveHeading !== "Control Room") fail(`real control room heading (${liveHeading})`);
  console.log("checked: rail opens real Control Room inside unified AppShell");

  await page.goto(`http://127.0.0.1:${port}/control?project=jarvis`);
  await page.waitForSelector("[data-control-room]");
  const heading = (await page.locator("h1").innerText()) ?? "";
  if (heading !== "Control Room") fail(`control room stub heading (${heading})`);
  if ((await page.locator("[data-wall]").getAttribute("data-wall")) !== "disconnected") {
    fail("control room stub claims a connected wall");
  }
  const wall = (await page.locator('[data-empty="wall"]').innerText()) ?? "";
  if (!wall.includes("No live sessions")) fail(`wall empty state (${wall})`);
  if ((await page.locator(".xterm").count()) !== 0) fail("control room stub drew a terminal");
  if ((await page.locator("[data-terminal]").count()) !== 0) fail("control room stub attached a session");

  const badges = page.locator("[data-control-room] [data-stub='MOCK']");
  const badgeCount = await badges.count();
  if (badgeCount < 1) fail(`expected stub page MOCK badge, saw ${badgeCount}`);
  for (let index = 0; index < badgeCount; index += 1) {
    const badge = badges.nth(index);
    const text = (await badge.innerText()) ?? "";
    const box = await badge.boundingBox();
    const shown = await badge.evaluate((node) => {
      const style = getComputedStyle(node);
      return style.display !== "none" && style.visibility !== "hidden" && Number(style.opacity) > 0;
    });
    if (text !== "MOCK" || !shown || !box || box.width < 8 || box.height < 8) {
      fail(`MOCK badge ${index} is not visible (${text}, ${JSON.stringify(box)}, shown=${shown})`);
    }
  }
  console.log("checked: control room stub keeps MOCK badges visible and draws no terminal");

  const visible = (await page.locator("body").innerText()) ?? "";
  const upstream = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];
  if (upstream.some((name) => visible.includes(name))) fail("upstream editor branding in the polished UI");
  console.log("checked: polished board and control room show no upstream editor name");

  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
