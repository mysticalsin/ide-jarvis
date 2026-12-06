import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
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

function ids(source) {
  return [...source.matchAll(/id: "([^"]+)",\s*\n\s*epic: "([^"]+)"/g)].map((match) => ({
    id: match[1],
    epic: match[2],
  }));
}

const rust = fs.readFileSync(path.join(repoRoot, "crates/jarvis-flags/src/lib.rs"), "utf8");
const ts = fs.readFileSync(path.join(webRoot, "src/stage2/flags.ts"), "utf8");
const rustIds = ids(rust);
const tsIds = ids(ts);
if (rustIds.length !== 10 || JSON.stringify(rustIds) !== JSON.stringify(tsIds)) {
  fail(`stage 2 catalog drifted\nrust ${JSON.stringify(rustIds)}\nts ${JSON.stringify(tsIds)}`);
}
pass("the web fixture lists the same Stage 2 modules as the Rust catalog");

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/stage2/acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`stage 2 flag acceptance checks exited ${unit.status}`);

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

const port = await freePort();
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort"], {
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
  if ((await page.locator('a[href*="stage2"]').count()) !== 0) {
    fail("home offers Stage 2 flags while the feature flag is off");
  }
  pass("home hides the stage 2 flags link while the page flag is off");

  await page.goto(`http://127.0.0.1:${port}/?stage2=1`);
  const href = await page.locator('a[href*="/stage2"]').getAttribute("href");
  if (href !== "/stage2?stage2=1") fail(`home link ${href}`);
  pass("home shows the stage 2 flags link when the query is 1");

  await page.goto(`http://127.0.0.1:${port}/stage2`);
  await page.waitForSelector("[data-stage2-flag='off']");
  const offTitle = await page.locator("h1").innerText();
  if (offTitle !== "Stage 2 feature flags are off") fail(`off title ${offTitle}`);
  pass("direct /stage2 without the flag says the flags are off");

  await page.goto(`http://127.0.0.1:${port}/stage2?stage2=1`);
  await page.waitForSelector("[data-stage2-flags='mock']");
  const banner = await page.locator("[data-banner='stub']").innerText();
  if (!banner.includes("MOCK") || !banner.includes("daemon not connected")) fail(`banner ${banner}`);
  const note = await page.locator("[data-note='stub']").innerText();
  if (note !== "This flag does not start the module.") fail(`note ${note}`);
  const rows = page.locator("[data-module]");
  if ((await rows.count()) !== 10) fail(`module count ${await rows.count()}`);
  for (const module of rustIds) {
    const row = page.locator(`[data-module="${module.id}"]`);
    if ((await row.getAttribute("data-epic")) !== module.epic) fail(`${module.id} epic`);
    if ((await row.getAttribute("data-enabled")) !== "false") fail(`${module.id} enabled`);
    if ((await row.getAttribute("data-stub")) !== "true") fail(`${module.id} stub`);
    const text = await row.innerText();
    if (!text.includes("MOCK") || !text.includes("off")) fail(`${module.id} text ${text}`);
    if (text.toLowerCase().includes("running")) fail(`${module.id} claims to be running`);
  }
  const visible = await page.locator(".home").innerText();
  if (forbidden.some((needle) => visible.includes(needle))) {
    fail("upstream editor branding rendered on the stage 2 flags page");
  }
  pass("the prep page labels every module MOCK and off, and says the flag does not start the module");
  pass("daemon not connected is shown as a MOCK fixture");

  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`http://127.0.0.1:${port}/stage2?stage2=1`);
  await page.waitForSelector("[data-stage2-flags='mock']");
  if ((await page.locator("[data-module]").count()) !== 10) fail("mobile module count");
  pass("the prep page lists the ten modules on a narrow viewport");

  await browser.close();
} catch (error) {
  console.error(webLog);
  throw error;
} finally {
  web.kill("SIGTERM");
}
