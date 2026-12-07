import { spawn } from "node:child_process";
import { readdirSync, readFileSync, statSync } from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const brand = new RegExp(
  [
    ["T3", " Code"].join(""),
    ["T3", "'s"].join(""),
    ["t3", "code"].join(""),
    ["T3", " logo"].join(""),
    ["T3", " name"].join(""),
    ["pingdotgg/", "t3", "code"].join(""),
  ].join("|"),
);

function fail(message) {
  console.error(message);
  process.exit(1);
}

function run(command, args, env = process.env) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: webRoot, env, stdio: "inherit" });
    child.on("error", reject);
    child.on("exit", (code) => resolve(code ?? 1));
  });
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
      // Preview is still starting.
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function walk(dir, visit) {
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) walk(full, visit);
    else visit(full);
  }
}

const raw = process.env.VITE_JARVISD_URL?.trim() ?? "";
if (raw) {
  let parsed;
  try {
    parsed = new URL(raw);
  } catch {
    fail(`VITE_JARVISD_URL is not an absolute URL: ${raw}`);
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    fail(`VITE_JARVISD_URL must be http or https: ${raw}`);
  }
  console.log(`production jarvisd URL: ${raw.replace(/\/$/, "")}`);
} else {
  console.log("production jarvisd URL: same-origin /v1 (VITE_JARVISD_URL unset)");
}

const branding = await run("bash", [path.join(repoRoot, "scripts/check-no-t3-branding.sh")]);
if (branding !== 0) fail("branding check failed");

const built = await run(process.execPath, ["./node_modules/vite/bin/vite.js", "build"]);
if (built !== 0) fail("vite build failed");

const dist = path.join(webRoot, "dist");
const indexPath = path.join(dist, "index.html");
let index = "";
try {
  index = readFileSync(indexPath, "utf8");
} catch {
  fail("dist/index.html is missing");
}
if (!index.includes('id="root"')) fail("dist/index.html is missing #root");

let bundle = index;
const maps = [];
walk(dist, (file) => {
  if (file.endsWith(".map")) maps.push(file);
  if (/\.(html|js|css|svg|json|txt)$/.test(file)) {
    const text = readFileSync(file, "utf8");
    if (brand.test(text)) fail(`upstream editor branding in ${path.relative(webRoot, file)}`);
    bundle += text;
  }
});
if (maps.length > 0) fail(`production build emitted source maps: ${maps.join(", ")}`);
for (const needle of ["data-error-boundary", "data-loading", "jarvisdSource", "MOCK"]) {
  if (!bundle.includes(needle)) fail(`production bundle is missing ${needle}`);
}

const port = await freePort();
const preview = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "preview", "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
  {
    cwd: webRoot,
    stdio: "ignore",
    env: { ...process.env, JARVIS_API: "http://127.0.0.1:9" },
  },
);

try {
  await waitForOk(`http://127.0.0.1:${port}/`);
  const { chromium } = await import("playwright");
  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${port}/?probe=error-boundary`);
  await page.waitForSelector("[data-error-boundary]");
  const message = await page.locator("[data-error-message]").innerText();
  if (message !== "probe: error boundary") fail(`production error boundary message: ${message}`);
  if ((await page.locator("[data-fleet-agent]").count()) !== 0) {
    fail("production error boundary rendered an agent");
  }

  await page.goto(`http://127.0.0.1:${port}/board?project=jarvis`);
  await page.waitForSelector("[data-board]");
  // Loading flashes, then a dead daemon becomes data-empty="board". Wait until
  // that flash is gone so the count is the settled board, not the first paint.
  await page.waitForFunction(() => {
    const loading = document.querySelector("[data-loading='board']");
    const failed = document.querySelector("[data-empty='board']");
    const banner = document.querySelector(".board-page .banner");
    const lanes = document.querySelector("[data-board-canvas] .lanes");
    return !loading && (failed || banner || lanes);
  });
  const failed = await page.locator("[data-empty='board']").count();
  const banner = await page.locator(".board-page .banner").count();
  const lanes = await page.locator("[data-board-canvas] .lanes").count();
  if (failed + banner + lanes === 0) fail("production board showed neither loading, an error, nor lanes");
  if (lanes === 0 && (await page.locator("[data-fleet-agent]").count()) !== 0) {
    fail("production board rendered agents without a projection");
  }
  await browser.close();
} finally {
  preview.kill();
}

console.log("production build ok");
