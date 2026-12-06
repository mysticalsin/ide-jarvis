// Acceptance: the settings page lists the Stage 2 sections, labels mock
// controls MOCK, reads enterprise mode from the daemon, reads the universe
// prep flag in the browser, and previews a voice pipeline without saving it.
import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const SECTIONS = [
  "voice",
  "autonomy",
  "gateway",
  "memory",
  "harness",
  "workspaces",
  "plugins",
  "enterprise",
  "mobile",
  "universe",
];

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

await run("cargo", ["build", "-p", "jarvisd"]);

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-settings-"));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { cwd: repoRoot, stdio: "ignore" },
);
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort", "--bypass-lock"],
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
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/settings`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${webPort}/`);
  await page.locator('[data-rail] a[href="/settings"]').click();
  await page.waitForSelector('[data-page="settings"][data-status="ready"]');
  pass("the rail opens the settings page");

  if ((await page.locator("[data-page='settings']").getAttribute("data-persisted")) !== "false") {
    fail("settings document claims it was persisted");
  }
  if ((await page.locator("[data-page='settings']").getAttribute("data-writes-events")) !== "false") {
    fail("settings document claims it writes events");
  }
  pass("the settings document is not persisted and does not write events");

  for (const id of SECTIONS) {
    await page.locator(`[data-section="${id}"]`).waitFor();
  }
  pass("stage 2 sections are on the settings page");

  const mockCount = await page.locator('[data-source="mock"]').count();
  if (mockCount < 1) fail("no mock controls");
  for (let index = 0; index < mockCount; index += 1) {
    const text = await page.locator('[data-source="mock"]').nth(index).innerText();
    if (!text.includes("MOCK")) fail(`mock control ${index} is missing the MOCK label`);
  }
  pass("mock controls show MOCK");

  const mode = page.locator('[data-section="enterprise"] [data-control="mode"]');
  if ((await mode.getAttribute("data-source")) !== "daemon") fail("enterprise mode is not from the daemon");
  if ((await mode.getAttribute("data-value")) !== "single-org") fail("enterprise mode is not single-org");
  if ((await mode.innerText()).includes("MOCK")) fail("enterprise mode is labeled MOCK");
  pass("enterprise mode is read from the daemon");

  const prep = page.locator('[data-section="universe"] [data-control="prep"]');
  if ((await prep.getAttribute("data-source")) !== "client") fail("universe prep is not the client flag");
  if ((await prep.getAttribute("data-value")) !== "off") fail("universe prep default is not off");
  if ((await prep.innerText()).includes("MOCK")) fail("universe prep is labeled MOCK");
  pass("universe prep is read from the client flag");

  const rollout = await page.locator('[data-section="harness"] [data-control="gray_rollout"]').innerText();
  if (!rollout.includes("Not a live rollout") || !rollout.includes("not a measured rate")) {
    fail("gray rollout is presented as a measured rate");
  }
  pass("gray rollout stays the documented default");

  const registry = await page.locator('[data-section="plugins"] a').getAttribute("href");
  if (registry !== "/registry") fail("plugins section does not open the runtime registry");
  pass("plugins stay separate and link to the runtime registry");

  const pipeline = page.locator('[data-section="voice"] [data-control="pipeline"] select');
  const pipelineValues = await pipeline.locator("option").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("value")),
  );
  if (pipelineValues.join(",") !== "local,cascade,speech_to_speech") {
    fail(`voice pipelines were ${pipelineValues.join(",")}`);
  }
  const retired = ["gemini-live-", "2.5-flash-native-audio"].join("");
  const model = page.locator('[data-section="voice"] [data-control="speech_to_speech_model"] select');
  const modelValues = await model.locator("option").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("value")),
  );
  if (modelValues.join(",") !== "gpt-realtime-2,gemini-3.8-live,elevenagents") {
    fail(`speech models were ${modelValues.join(",")}`);
  }
  if (pipelineValues.includes(retired) || modelValues.includes(retired)) {
    fail("the retired native-audio model is offered");
  }
  pass("voice options are the three pipelines and the three speech-to-speech models");

  await pipeline.selectOption("cascade");
  await page.waitForSelector("[data-voice-preview]");
  const preview = page.locator("[data-voice-preview]");
  await page.waitForFunction(
    () => document.querySelector("[data-voice-preview]")?.textContent?.includes("gpt-realtime-whisper+elevenlabs"),
  );
  const cascadeText = await preview.innerText();
  if (!cascadeText.includes("Not saved")) fail("cascade preview looked saved");
  if ((await preview.getAttribute("data-persisted")) !== "false") fail("cascade preview was persisted");
  if ((await preview.getAttribute("data-writes-events")) !== "false") fail("cascade preview writes events");
  if ((await preview.getAttribute("data-audio-leaves")) !== "true") fail("cascade audio stayed on the machine");
  const pipelineRow = await page.locator('[data-section="voice"] [data-control="pipeline"]').innerText();
  if (!pipelineRow.includes("MOCK") || !pipelineRow.includes("Not saved")) {
    fail("voice pipeline lost its mock label");
  }
  pass("a cascade preview is not saved");

  await pipeline.selectOption("speech_to_speech");
  await page.waitForFunction(() =>
    document.querySelector("[data-voice-preview]")?.textContent?.includes("gpt-realtime-2"),
  );
  if (await model.isDisabled()) fail("speech model stayed disabled");
  await model.selectOption("gemini-3.8-live");
  await page.waitForFunction(() =>
    document.querySelector("[data-voice-preview]")?.textContent?.includes("gemini-3.8-live"),
  );
  if (!(await preview.innerText()).includes("Not saved")) fail("speech preview looked saved");
  pass("speech-to-speech preview uses the selected model and is not saved");

  await pipeline.selectOption("local");
  await page.waitForFunction(() =>
    document.querySelector("[data-voice-preview]")?.textContent?.includes("whisperkit+kokoro"),
  );
  if ((await preview.getAttribute("data-audio-leaves")) !== "false") {
    fail("local preview let audio leave the machine");
  }
  pass("local preview keeps audio on the machine");

  const text = await page.locator("body").innerText();
  const banned = [
    ["T", "3 Code"],
    ["t", "3code"],
    ["T", "3's"],
    ["T", "3 logo"],
  ].map((parts) => parts.join(""));
  if (banned.some((needle) => text.includes(needle))) fail("upstream editor branding on the settings page");
  pass("the settings page has no upstream editor branding");

  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
