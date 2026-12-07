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
pass("distributed surfaces pass the branding grep");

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
  await waitForOk(`http://127.0.0.1:${port}/board`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${port}/board?project=jarvis`);
  await page.waitForSelector("[data-app-shell]");
  await page.waitForSelector("[data-board-canvas]");

  const chrome = await page.evaluate(() => {
    const rail = document.querySelector("[data-rail]");
    const topbar = document.querySelector("[data-topbar]");
    const root = getComputedStyle(document.documentElement);
    const bodyFont = getComputedStyle(document.body).fontFamily;
    const meta = document.createElement("p");
    meta.className = "meta";
    document.body.appendChild(meta);
    const metaSize = getComputedStyle(meta).fontSize;
    meta.remove();
    const panel = document.createElement("aside");
    panel.className = "inspector";
    document.body.appendChild(panel);
    const panelBg = getComputedStyle(panel).backgroundColor;
    panel.remove();
    return {
      rail: rail ? Math.round(rail.getBoundingClientRect().width) : 0,
      topbar: topbar ? Math.round(topbar.getBoundingClientRect().height) : 0,
      railVar: root.getPropertyValue("--rail-width").trim(),
      topbarVar: root.getPropertyValue("--topbar-height").trim(),
      text2xs: root.getPropertyValue("--text-2xs").trim(),
      pane: root.getPropertyValue("--pane-radius").trim(),
      bodyFont,
      metaSize,
      panelBg,
      project: document.querySelector("[data-project]")?.getAttribute("data-project"),
      h1: document.querySelector("h1")?.textContent ?? "",
    };
  });

  if (chrome.railVar !== "16rem" || chrome.rail !== 256) {
    fail(`board chrome: left rail is 16rem (got ${chrome.railVar}, ${chrome.rail}px)`);
  }
  pass("board chrome: left rail is 16rem");
  if (chrome.topbarVar !== "40px" || chrome.topbar !== 40) {
    fail(`board chrome: workspace bar is 40px (got ${chrome.topbarVar}, ${chrome.topbar}px)`);
  }
  pass("board chrome: workspace bar is 40px");
  if (chrome.h1 !== "Board" || chrome.project !== "jarvis") {
    fail(`board chrome: title and project (h1=${chrome.h1}, project=${chrome.project})`);
  }
  pass("board chrome: lane canvas shows the board title and project");

  if (chrome.text2xs !== "0.6875rem" || chrome.metaSize !== "11px") {
    fail(`typography: metadata is 11px (token ${chrome.text2xs}, computed ${chrome.metaSize})`);
  }
  if (!chrome.bodyFont.includes("system-ui") || !chrome.bodyFont.includes("Segoe UI")) {
    fail(`typography: system sans stack (${chrome.bodyFont})`);
  }
  pass("typography: metadata is 11px on the system sans stack");

  if (chrome.pane !== "2px") fail(`panels: pane radius is 2px (got ${chrome.pane})`);
  if (chrome.panelBg !== "rgb(17, 20, 27)") {
    fail(`panels: inspector uses the raised panel surface (got ${chrome.panelBg})`);
  }
  pass("panels: inspector uses the raised panel surface");

  await page.locator("h1").click();
  await page.keyboard.press("n");
  await page.waitForSelector("[data-new-idea]");
  await page.locator("[data-idea-title]").fill("Chrome check");
  const idea = await page.locator("[data-idea-title]").inputValue();
  if (idea !== "Chrome check") fail(`board chrome: new idea field (got ${idea})`);
  pass("board chrome: the idea field opens from the keyboard");

  // P0-2: Benchmark lives under the rail's "More" disclosure (collapsed on the board).
  const more = page.locator("[data-rail] [data-rail-more]");
  if ((await more.getAttribute("aria-expanded")) !== "false") {
    fail("board chrome: the rail's More disclosure starts collapsed on the board");
  }
  await more.click();
  if ((await more.getAttribute("aria-expanded")) !== "true") {
    fail("board chrome: clicking More expands the secondary rail items");
  }
  pass("board chrome: secondary rail items sit under a More disclosure");
  await page.locator('[data-rail] a[href="/benchmark"]').click();
  await page.waitForSelector("text=Jarvis editor benchmark");
  const home = await page.locator("h1").innerText();
  if (home !== "Jarvis editor benchmark") fail(`board chrome: benchmark title (${home})`);
  pass("board chrome: the rail opens the benchmark hub");

  await page.goto(`http://127.0.0.1:${port}/`);
  await page.waitForSelector("[data-board-canvas]");
  const rootTitle = await page.locator("h1").innerText();
  if (rootTitle !== "Board") fail(`board chrome: root / should open Board (got ${rootTitle})`);
  pass("board chrome: root / opens the live Board command center");

  await page.goto(`http://127.0.0.1:${port}/codemirror?lines=20`);
  await page.waitForSelector('[data-editor="codemirror"] .editor-host');
  await page.waitForFunction(
    () => {
      const status = document.querySelector(".status")?.textContent ?? "";
      return status !== "" && status !== "Opening the file…";
    },
    null,
    { timeout: 20_000 },
  );
  const host = await page.locator(".editor-host").evaluate((node) => node.clientHeight);
  const status = await page.locator(".status").innerText();
  if (host < 100 || status.includes("editor host height")) {
    fail(`panels: editor host still fills the workspace (height ${host}, status ${status})`);
  }
  pass("panels: editor host still fills the workspace");

  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
