import { spawn, spawnSync } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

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

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/studio/acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`studio acceptance checks exited ${unit.status}`);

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

const leaked = ["92%", "94%", "1.20", "12000", "40s", "50%", "+2"];

try {
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${port}/`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });

  await page.goto(`http://127.0.0.1:${port}/`);
  await page.locator('main a[href="/studio"]').click();
  await page.waitForSelector('[data-studio="live-metrics"]');
  if (page.url().endsWith("/studio") === false && !page.url().includes("/studio")) {
    fail(`studio url ${page.url()}`);
  }

  const banner = await page.locator('[data-banner="stub"]').innerText();
  if (!banner.includes("MOCK") || !banner.includes("not measured")) fail(`banner ${banner}`);
  const suppliedBanner = await page.locator('[data-banner="supplied"]').innerText();
  if (!suppliedBanner.includes("MOCK") || !suppliedBanner.includes("not shown")) {
    fail(`supplied banner ${suppliedBanner}`);
  }
  if ((await page.locator('[data-measured="false"]').count()) !== 1) fail("page claims a measurement");

  const parts = page.locator("[data-metric-part]");
  const partCount = await parts.count();
  if (partCount !== 40) fail(`metric cells ${partCount}`);
  for (let index = 0; index < partCount; index += 1) {
    const text = await parts.nth(index).innerText();
    if (!text.includes("MOCK")) fail(`unlabeled cell ${text}`);
    if (/\d/.test(text)) fail(`digit in cell ${text}`);
  }

  const ids = ["pass_rate", "cost", "tokens", "duration", "rollout_share"];
  for (const source of ["fixture", "supplied"]) {
    for (const id of ids) {
      const row = page.locator(`[data-live-metrics="${source}"] [data-live-metric="${id}"]`);
      if ((await row.count()) !== 1) fail(`missing ${source} ${id}`);
      if ((await row.getAttribute("data-label")) !== "MOCK") fail(`${source} ${id} label`);
    }
  }

  const lines = page.locator("[data-metric-line]");
  if ((await lines.count()) !== 5) fail("metric lines");
  for (let index = 0; index < 5; index += 1) {
    const text = await lines.nth(index).innerText();
    if (!text.startsWith("MOCK ") || /\d/.test(text)) fail(`line ${text}`);
  }

  const body = await page.locator("body").innerText();
  for (const token of leaked) {
    if (body.includes(token)) fail(`measured reading visible: ${token}`);
  }
  if (body.includes("%")) fail("a percent sign is on the studio screen");

  const rail = await page.locator("[data-rail]").boundingBox();
  const studio = await page.locator("[data-studio]").boundingBox();
  if (!rail || !studio) fail("missing studio shell");
  if (!(rail.x < studio.x)) fail("desktop rail is not left of the studio");

  await page.setViewportSize({ width: 390, height: 800 });
  const railNarrow = await page.locator("[data-rail]").boundingBox();
  const studioNarrow = await page.locator("[data-studio]").boundingBox();
  if (!railNarrow || !studioNarrow) fail("missing narrow studio shell");
  if (!(railNarrow.y < studioNarrow.y)) fail("narrow shell did not put the rail above the studio");
  const narrowText = await page.locator('[data-metric-part="current"]').first().innerText();
  if (narrowText !== "MOCK") fail(`narrow current cell ${narrowText}`);

  const html = await page.content();
  for (const phrase of forbidden) {
    if (html.includes(phrase)) fail(`upstream editor branding: ${phrase}`);
  }

  await browser.close();
  console.log("studio live metrics: MOCK on every comparison cell");
} catch (error) {
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exitCode = 1;
} finally {
  web.kill();
}
