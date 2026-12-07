import { spawn, spawnSync } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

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

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/lessons/acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`lesson acceptance checks exited ${unit.status}`);

const port = await freePort();
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(port), "--strictPort"], {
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
  await Promise.race([waitForOk(`http://127.0.0.1:${port}/lessons?fixture=mock`), viteDied]);

  const browser = await chromium.launch();
  const desktop = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await desktop.goto(`http://127.0.0.1:${port}/lessons?fixture=mock&project=jarvis`);
  await desktop.waitForSelector('[data-fixture="MOCK"]');
  await desktop.waitForSelector('[data-effect-stub="MOCK"]');
  const fixtureText = await desktop.locator("body").innerText();
  if (!fixtureText.includes("MOCK")) fail("studio fixture does not show MOCK");
  if (!fixtureText.includes("not a stored lesson")) fail("studio fixture is not labeled as a fixture");
  if ((await desktop.locator('[data-lesson-id="import-gap"]').count()) !== 1) {
    fail("studio fixture is missing the lesson record");
  }
  const cause = await desktop.locator("[data-root-cause]").innerText();
  if (cause !== "missing import") fail(`root cause was ${cause}`);
  if ((await desktop.locator("[data-before-failure]").innerText()) !== "800") fail("before rate was not 800");
  if ((await desktop.locator("[data-after-failure]").innerText()) !== "200") fail("after rate was not 200");
  if ((await desktop.locator("[data-effect-delta]").innerText()) !== "600") fail("effect delta was not 600");
  const note = await desktop.locator("[data-effect-note]").innerText();
  if (!note.toLowerCase().includes("stub")) fail("effect note does not say stub");
  const first = await desktop.locator('[data-log-seq="1"]').innerText();
  const second = await desktop.locator('[data-log-seq="2"]').innerText();
  if (!first.includes("recorded import-gap missing import")) fail(`first log line was ${first}`);
  if (!second.startsWith("2 baseline")) fail(`second log line was ${second}`);
  if (first.includes("baseline") || first.includes("in prompt")) fail("recorded log line was rewritten");
  for (const word of forbidden) {
    if (fixtureText.includes(word)) fail(`studio shows forbidden branding: ${word}`);
  }
  console.log("PASS lesson studio shows the record, the log, and a MOCK effect stub");

  const phone = await browser.newPage({ viewport: { width: 390, height: 800 } });
  await phone.goto(`http://127.0.0.1:${port}/lessons?fixture=mock&project=jarvis`);
  await phone.waitForSelector('[data-lesson-id="import-gap"]');
  const phoneBox = await phone.locator('[data-lesson-id="import-gap"]').boundingBox();
  if (!phoneBox || phoneBox.width < 40) fail("lesson record is not visible on a narrow viewport");
  console.log("PASS lesson studio stays readable on a narrow viewport");

  await desktop.goto(`http://127.0.0.1:${port}/lessons?project=lesson-effects-empty`);
  await desktop.waitForSelector('[data-effect-stub="MOCK"]');
  if ((await desktop.locator('[data-fixture="MOCK"]').count()) !== 0) {
    fail("live studio route rendered the fixture");
  }
  const liveStub = await desktop.locator("[data-effect-stub]").innerText();
  if (!liveStub.includes("MOCK")) fail("live studio effect is missing MOCK");
  console.log("PASS live studio route does not invent a fixture lesson");

  await desktop.goto(`http://127.0.0.1:${port}/board?project=jarvis`);
  await desktop.waitForSelector("[data-lesson-hook]");
  const href = await desktop.locator("[data-lesson-hook]").first().getAttribute("href");
  if (!href || !href.includes("/lessons?project=jarvis")) fail(`lesson hook href was ${href}`);
  console.log("PASS board exposes a lesson hook");

  await browser.close();
} catch (error) {
  console.error(webLog);
  fail(error instanceof Error ? error.message : String(error));
} finally {
  web.kill("SIGTERM");
}
