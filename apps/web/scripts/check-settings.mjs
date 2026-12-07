// Project settings: name, remotes, and the default model gateway.
// A missing jarvisd config file is labelled MOCK. Saving writes the file.
// Reloading reads that file back. A stopped daemon is MOCK again.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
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

const branding = path.join(repoRoot, "scripts/check-no-t3-branding.sh");
execFileSync("bash", [branding], { stdio: "inherit" });
pass("distributed surfaces pass the branding grep");

await run("cargo", ["build", "-p", "jarvisd"]);
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));

const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-settings-web-"));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { cwd: repoRoot, stdio: "ignore" },
);
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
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

const name = "IDE Jarvis";
const remoteUrl = "git@github.com:example/ide-jarvis.git";
const gateway = "https://gateway.example/v1";

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk("http://127.0.0.1:4173/settings?project=jarvis"), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto("http://127.0.0.1:4173/settings?project=jarvis");
  await page.waitForSelector('[data-page="project-settings"][data-config-source="missing"]');
  const mock = await page.locator("[data-mock]").innerText();
  if (mock !== "MOCK") fail(`missing config was not labelled MOCK (got ${mock})`);
  if ((await page.locator('[data-field="name"]').inputValue()) !== "") {
    fail("missing config invented a project name");
  }
  if ((await page.locator('[data-field="default-model-gateway"]').inputValue()) !== "") {
    fail("missing config invented a model gateway");
  }
  if ((await page.locator("[data-remote-row]").count()) !== 0) {
    fail("missing config invented a remote");
  }
  pass("missing jarvisd config is MOCK and does not invent name, remotes, or a gateway");

  await page.locator('[data-field="name"]').fill(name);
  await page.locator('[data-action="add-remote"]').click();
  await page.locator('[data-action="add-remote"]').click();
  await page.locator('[data-remote-row="0"] [data-field="remote-name"]').fill("origin");
  await page.locator('[data-remote-row="0"] [data-field="remote-url"]').fill(remoteUrl);
  await page.locator('[data-remote-row="1"] [data-field="remote-name"]').fill("drop-me");
  await page.locator('[data-remote-row="1"] [data-field="remote-url"]').fill("git@example.com:drop.git");
  await page.locator('[data-remote-row="1"] [data-action="remove-remote"]').click();
  await page.locator('[data-field="default-model-gateway"]').fill(gateway);
  await page.locator('[data-action="save"]').click();
  await page.waitForSelector('[data-page="project-settings"][data-config-source="file"]');
  if ((await page.locator("[data-mock]").count()) !== 0) fail("saved config was still labelled MOCK");
  if ((await page.locator('[data-field="name"]').inputValue()) !== name) fail("saved name did not round-trip");
  if ((await page.locator("[data-remote-row]").count()) !== 1) fail("remove remote did not stick");
  if ((await page.locator('[data-field="remote-url"]').inputValue()) !== remoteUrl) {
    fail("saved remote url did not round-trip");
  }
  if ((await page.locator('[data-field="default-model-gateway"]').inputValue()) !== gateway) {
    fail("saved gateway did not round-trip");
  }
  const banner = await page.locator(".settings-banner").innerText();
  if (!banner.includes("projects/jarvis/config.json")) fail(`banner did not name the config file: ${banner}`);
  pass("saving writes name, remotes, and the default model gateway and drops the MOCK label");

  const onDisk = JSON.parse(readFileSync(path.join(dataDir, "projects", "jarvis", "config.json"), "utf8"));
  if (onDisk.name !== name || onDisk.default_model_gateway !== gateway) {
    fail(`config file does not match the form: ${JSON.stringify(onDisk)}`);
  }
  if (onDisk.remotes?.length !== 1 || onDisk.remotes[0].name !== "origin" || onDisk.remotes[0].url !== remoteUrl) {
    fail(`config file remotes: ${JSON.stringify(onDisk.remotes)}`);
  }
  const api = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/settings`);
  const apiBody = await api.json();
  if (apiBody.source !== "file" || apiBody.name !== name || apiBody.default_model_gateway !== gateway) {
    fail(`jarvisd GET did not return the saved config: ${JSON.stringify(apiBody)}`);
  }
  pass("the settings page reads and writes the jarvisd config file");

  await page.reload();
  await page.waitForSelector('[data-page="project-settings"][data-config-source="file"]');
  if ((await page.locator('[data-field="name"]').inputValue()) !== name) fail("reload did not read the config name");
  if ((await page.locator('[data-field="default-model-gateway"]').inputValue()) !== gateway) {
    fail("reload did not read the config gateway");
  }
  if ((await page.locator("[data-mock]").count()) !== 0) fail("reloaded file config was labelled MOCK");
  pass("reloading the settings page reads the same jarvisd config file");

  await page.setViewportSize({ width: 390, height: 844 });
  await page.waitForSelector('[data-field="name"]');
  const nameBox = await page.locator('[data-field="name"]').boundingBox();
  const saveBox = await page.locator('[data-action="save"]').boundingBox();
  if (!nameBox || nameBox.width < 40 || !saveBox) fail("settings form does not fit a narrow viewport");
  pass("the settings form is usable at a narrow viewport");

  daemon.kill();
  await page.reload();
  await page.waitForSelector('[data-page="project-settings"][data-config-source="unavailable"]', {
    timeout: 10_000,
  });
  if ((await page.locator("[data-mock]").innerText()) !== "MOCK") {
    fail("unreachable jarvisd was not labelled MOCK");
  }
  if ((await page.locator('[data-field="name"]').inputValue()) !== "") {
    fail("unreachable jarvisd still showed the saved name as current config");
  }
  pass("unreachable jarvisd is MOCK and does not present the last config as current");

  const text = await page.locator("body").innerText();
  const banned = [["T", "3 Code"], ["t", "3code"], ["T", "3's"], ["T", "3 logo"]].map((parts) => parts.join(""));
  if (banned.some((needle) => text.includes(needle))) fail("upstream editor branding on the settings page");
  pass("the settings page has no upstream editor branding");

  await browser.close();
} catch (error) {
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exitCode = 1;
} finally {
  daemon.kill();
  web.kill();
}

if (process.exitCode) process.exit(process.exitCode);
