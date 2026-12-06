import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64",
);

function fail(message) {
  console.error(message);
  process.exit(1);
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

function run(command, args, cwd) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd });
    let stderr = "";
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${command} exited ${code}\n${stderr}`));
    });
  });
}

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // starting
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const data = mkdtempSync(path.join(os.tmpdir(), "jarvis-shot-ui-"));

function ev(id, seq, card, kind) {
  return {
    id,
    seq,
    ts_ms: seq,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: card,
    kind,
  };
}

await run("cargo", ["build", "-q", "-p", "jarvisd"], repoRoot);
try {
  const { execFileSync } = await import("node:child_process");
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // free
}
await new Promise((resolve) => setTimeout(resolve, 200));
const apiPort = await freePort();
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", data], {
  stdio: "ignore",
});
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: "ignore",
});

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const seed = [
    ev("l1", 1, "local", { type: "idea_captured", title: "Local file" }),
    ev("m1", 1, "standin", { type: "idea_captured", title: "Stand-in" }),
  ];
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: seed.map((row) => JSON.stringify(row)).join("\n") + "\n",
  });
  if (!imported.ok) fail(await imported.text());
  await waitForOk("http://127.0.0.1:4173/");
  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(
    `http://127.0.0.1:4173/board?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.locator('[data-card-id="local"]').click();
  await page.locator('[data-tab="screenshots"]').click();
  const empty = await page.locator('[data-empty="screenshots"]').textContent();
  if (empty !== "no screenshots yet") fail(`empty state ${empty}`);
  await page.locator("[data-screenshot-file]").setInputFiles({
    name: "dot.png",
    mimeType: "image/png",
    buffer: PNG,
  });
  await page.locator("[data-screenshot-attach]").click();
  await page.waitForFunction(() => {
    const img = document.querySelector("[data-screenshot-source='local'] img");
    return img instanceof HTMLImageElement && img.naturalWidth >= 1;
  });
  const localText = await page.locator('[data-screenshot-source="local"]').innerText();
  if (localText.includes("MOCK")) fail(`local attachment labeled MOCK: ${localText}`);
  await page.waitForSelector('[data-card-id="local"] [data-screenshots="1"]');
  const localMock = await page.locator('[data-card-id="local"] [data-screenshot-mock="card"]').count();
  if (localMock !== 0) fail("local card shows a MOCK chip");
  const stillIdeas = await page.locator('[data-lane="ideas"] [data-card-id="local"]').count();
  if (stillIdeas !== 1) fail("local card left Ideas");

  const mocked = await page.evaluate(async (bytes) => {
    const body = new Uint8Array(bytes);
    const response = await fetch("/v1/cards/standin/screenshots?project_id=jarvis&org_id=amaris", {
      method: "POST",
      headers: {
        "content-type": "image/png",
        "x-jarvis-filename": "stand.png",
        "x-jarvis-source": "mock",
      },
      body,
    });
    return response.status;
  }, [...PNG]);
  if (mocked !== 201) fail(`mock attach status ${mocked}`);
  await page.locator('[data-card-id="standin"]').click();
  await page.locator('[data-tab="screenshots"]').click();
  await page.waitForSelector('[data-screenshot-mock]');
  const mockText = await page.locator("[data-mock='screenshot']").innerText();
  if (!mockText.includes("MOCK")) fail(`mock label missing: ${mockText}`);
  await page.waitForSelector('[data-card-id="standin"] [data-screenshot-mock="card"]');
  const standinLane = await page.locator('[data-lane="ideas"] [data-card-id="standin"]').count();
  if (standinLane !== 1) fail("mock card left Ideas");
  await browser.close();
  console.log("local screenshot attaches to the card; MOCK is only on the stand-in");
} finally {
  daemon.kill();
  web.kill();
}
