import { spawn, spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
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

const fixtureSrc = readFileSync(path.join(webRoot, "src/codegraph/fixture.ts"), "utf8");
const marker = "export const FIXTURE_JSONL = `";
const start = fixtureSrc.indexOf(marker);
const end = fixtureSrc.lastIndexOf("`;");
if (start < 0 || end < start) fail("fixture export is missing");
const fixtureJsonl = fixtureSrc.slice(start + marker.length, end).replace(/\\\\/g, "\\");
const replay = readFileSync(path.join(repoRoot, "crates/jarvis-codegraph/fixtures/replay.jsonl"), "utf8");
const conflict = JSON.parse(
  readFileSync(path.join(repoRoot, "crates/jarvis-codegraph/fixtures/conflict.json"), "utf8"),
);
if (!fixtureJsonl.startsWith(replay)) fail("fixture drifted from the overlap replay log");
const last = JSON.parse(fixtureJsonl.trim().split("\n").at(-1));
if (last.kind.label !== "MOCK" || last.kind.return_lane !== "working") fail("assigned conflict dropped its MOCK label");
if (last.kind.path !== conflict.path || last.kind.base !== conflict.base || last.kind.ours !== conflict.ours || last.kind.theirs !== conflict.theirs) {
  fail("assigned conflict drifted from conflict.json");
}
if (conflict.label !== "MOCK") fail("conflict.json is not labeled MOCK");

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/codegraph/acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`codegraph acceptance checks exited ${unit.status}`);

const port = await freePort();
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort", "--bypass-lock"], {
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

const forbidden = [
  ["T3", " Code"],
  ["T3", "'s"],
  ["t3", "co", "de"],
  ["T3", " logo"],
  ["T3", " name"],
  ["pingdotgg/", "t3", "co", "de"],
].map((parts) => parts.join(""));

try {
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${port}/`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });

  await page.goto(`http://127.0.0.1:${port}/`);
  const homeLink = page.locator('.home-body a[href="/codegraph"]');
  const railLink = page.locator('.rail a[href="/codegraph"]');
  if ((await homeLink.count()) !== 1) fail("home omits conflict prediction");
  if ((await homeLink.innerText()) !== "Conflict prediction") fail("home link label");
  if ((await railLink.count()) !== 1) fail("rail omits conflict prediction");

  await page.goto(`http://127.0.0.1:${port}/codegraph`);
  await page.waitForSelector('[data-codegraph="conflict-prediction"]');
  await page.waitForSelector('[data-card-id="c-audit"]');

  const banner = await page.locator("[data-banner]").innerText();
  if (!banner.includes("MOCK") || !banner.includes("fixture") || !banner.includes("overlap log")) {
    fail(`banner ${banner}`);
  }
  if ((await page.locator("[data-source]").getAttribute("data-source")) !== "mock-fixture") {
    fail("source is not the fixture");
  }
  if ((await page.locator("[data-codegraph='conflict-prediction']").getAttribute("data-stub")) !== "MOCK") fail("stub label");
  if ((await page.locator("[data-animated]").getAttribute("data-animated")) !== "false") fail("view claims animation");
  if ((await page.locator("[data-event-count]").getAttribute("data-event-count")) !== "13") fail("event count");

  const session = page.locator('[data-card-id="c-session"]');
  if ((await session.getAttribute("data-card-overlap")) !== "warning") fail("session overlap");
  if ((await session.getAttribute("data-warned")) !== "yes") fail("session warned");
  if ((await session.locator("[data-peer='c-login']").getAttribute("data-shared")) !== "src/auth/login.rs") {
    fail("session shared path");
  }
  if ((await session.locator("[data-overlap='warning']").getAttribute("data-ratio")) !== "5000") fail("session ratio");

  const audit = page.locator('[data-card-id="c-audit"]');
  if ((await audit.getAttribute("data-card-overlap")) !== "warning") fail("audit overlap");
  if ((await audit.getAttribute("data-sequenced-after")) !== "c-login") fail("audit sequence");
  if ((await audit.getAttribute("data-hold")) !== "") fail("audit took the claimed path");
  if ((await audit.locator("[data-overlap='warning']").count()) !== 2) fail("audit warning count");

  const billing = page.locator('[data-card-id="c-billing"]');
  if ((await billing.getAttribute("data-card-overlap")) !== "clear") fail("billing overlap");
  if ((await billing.getAttribute("data-warned")) !== "no") fail("billing warned");
  if ((await billing.getAttribute("data-hold")) !== "src/billing/invoice.rs") fail("billing claim");

  const login = page.locator('[data-card-id="c-login"]');
  if ((await login.getAttribute("data-card-overlap")) !== "clear") fail("login overlap");
  if ((await login.getAttribute("data-graph-label")) !== "MOCK") fail("graph label");

  const assigned = page.locator("[data-assigned-conflict='c-login']");
  if ((await assigned.getAttribute("data-conflict-path")) !== "src/auth/login.rs") fail("conflict path");
  if ((await assigned.getAttribute("data-return-lane")) !== "working") fail("return lane");
  if ((await assigned.getAttribute("data-conflict-label")) !== "MOCK") fail("conflict label");
  const base = await assigned.locator("[data-base]").textContent();
  const ours = await assigned.locator("[data-ours]").textContent();
  const theirs = await assigned.locator("[data-theirs]").textContent();
  if (base !== "fn login() {}\n") fail(`base ${JSON.stringify(base)}`);
  if (ours !== "fn login() { audit(); }\n") fail(`ours ${JSON.stringify(ours)}`);
  if (theirs !== "fn login() { trace(); }\n") fail(`theirs ${JSON.stringify(theirs)}`);

  const body = await page.locator("body").innerText();
  if (/\bresolved\b/i.test(body)) fail("screen says the conflict was resolved");
  for (const name of forbidden) {
    if (body.includes(name)) fail(`upstream branding ${name}`);
  }
  const lines = await page.locator("[data-mock-line]").allInnerTexts();
  if (!lines.every((line) => line.startsWith("MOCK "))) fail("a fold line dropped MOCK");
  if (!lines.some((line) => line.startsWith("MOCK overlap warning: c-session"))) fail("session fold line");
  if (!lines.some((line) => line.startsWith("MOCK conflict assigned back to c-login"))) fail("assign fold line");

  const warningGlow = await session.locator("th").evaluate((el) => getComputedStyle(el).boxShadow);
  const clearGlow = await billing.locator("th").evaluate((el) => getComputedStyle(el).boxShadow);
  const warningBg = await session.locator("th").evaluate((el) => getComputedStyle(el).backgroundColor);
  const clearBg = await billing.locator("th").evaluate((el) => getComputedStyle(el).backgroundColor);
  if (warningGlow === "none") fail("warning overlap does not glow");
  if (clearGlow !== "none") fail(`clear card glows ${clearGlow}`);
  if (warningBg === clearBg) fail("warning and clear cards share a fill");
  const warningMotion = await session.locator("th").evaluate((el) => getComputedStyle(el).animationName);
  if (warningMotion !== "none") fail(`warning animates ${warningMotion}`);

  await audit.focus();
  await page.keyboard.press("Enter");
  await page.waitForSelector("[data-inspector-card='c-audit']");
  const sequence = await page.locator("[data-inspector-sequence]").innerText();
  if (!sequence.includes("c-login") || !sequence.includes("src/auth/login.rs")) fail(`inspector ${sequence}`);

  await page.locator("[data-path-search]").fill("invoice");
  await page.waitForSelector("[data-card-id='c-billing']");
  if ((await page.locator("[data-card-id]").count()) !== 1) fail("path search kept other cards");
  if ((await page.locator("[data-mock-line]").count()) < 4) fail("search rewrote the log fold");
  await page.locator("[data-path-search]").fill("");

  await page.setViewportSize({ width: 390, height: 800 });
  const bannerBox = await page.locator("[data-banner]").boundingBox();
  if (!bannerBox || bannerBox.width < 40) fail("banner is hidden on a narrow viewport");
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth + 1);
  if (overflow) fail("narrow viewport scrolls sideways");

  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.reload();
  await page.waitForSelector('[data-motion="reduce"]');
  if ((await page.locator("[data-animated]").getAttribute("data-animated")) !== "false") fail("reduced motion animates");
  const reducedGlow = await page.locator("[data-card-id='c-session'] th").evaluate((el) => getComputedStyle(el).boxShadow);
  if (reducedGlow === "none") fail("reduced motion drops the overlap glow");
  const reducedAnimation = await page
    .locator("[data-card-id='c-session'] th")
    .evaluate((el) => getComputedStyle(el).animationName);
  if (reducedAnimation !== "none") fail("reduced motion still animates");

  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
console.log("codegraph browser check finished");
