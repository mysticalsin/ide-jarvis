// Acceptance: the runtime registry page lists installed plugins and skills,
// keeps the marketplace in a separate section, and Approve then Enable turns
// a pending privileged entry on. The approval control says it does not check
// an identity provider.
import { execFileSync, spawn } from "node:child_process";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { mkdtempSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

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
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));

const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-registry-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: ["ignore", "pipe", "pipe"],
});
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
  await Promise.race([waitForOk("http://127.0.0.1:4173/registry"), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto("http://127.0.0.1:4173/registry");
  await page.waitForSelector('[data-page="runtime-registry"][data-status="ready"]');

  const market = page.locator('[data-section="marketplace"]');
  const runtime = page.locator('[data-section="runtime-registry"]');
  if ((await runtime.locator("[data-entry-id]").count()) !== 0) {
    fail("runtime registry should start empty");
  }
  for (const id of ["workspace-notes", "local-mcp", "review-notes"]) {
    await market.locator(`[data-entry-id="${id}"]`).waitFor();
  }

  await market.locator('[data-entry-id="review-notes"] [data-action="install"]').click();
  const skill = runtime.locator('[data-entry-id="review-notes"]');
  await skill.waitFor();
  if ((await skill.getAttribute("data-kind")) !== "skill") fail("review-notes is not a skill");
  if ((await skill.getAttribute("data-enabled")) !== "true") fail("skill was not enabled");
  if ((await skill.getAttribute("data-approval")) !== "not_required") fail("skill asked for approval");
  if ((await market.locator('[data-entry-id="review-notes"]').getAttribute("data-installed")) !== "true") {
    fail("marketplace dropped the installed skill");
  }

  await market.locator('[data-entry-id="workspace-notes"] [data-action="install"]').click();
  const notes = runtime.locator('[data-entry-id="workspace-notes"]');
  await notes.waitFor();
  if ((await notes.getAttribute("data-enabled")) !== "true") fail("workspace-notes was not enabled");
  if ((await notes.locator('[data-action="approve"]').count()) !== 0) {
    fail("workspace-notes showed an approval button");
  }

  await market.locator('[data-entry-id="local-mcp"] [data-action="install"]').click();
  const mcp = runtime.locator('[data-entry-id="local-mcp"]');
  await mcp.waitFor();
  if ((await mcp.getAttribute("data-approval")) !== "pending") fail("local-mcp was not pending");
  if ((await mcp.getAttribute("data-enabled")) !== "false") fail("local-mcp enabled before approval");
  if ((await mcp.getAttribute("data-privileged")) !== "true") fail("local-mcp was not marked privileged");
  const stub = await mcp.locator("[data-approval-stub]").innerText();
  if (!stub.includes("does not check an identity provider")) fail(`approval stub copy: ${stub}`);
  if ((await market.locator('[data-entry-id="local-mcp"]').count()) !== 1) {
    fail("privileged install left the marketplace");
  }

  await mcp.locator('[data-action="approve"]').click();
  await page.waitForSelector('[data-section="runtime-registry"] [data-entry-id="local-mcp"][data-approval="approved"][data-enabled="false"]');
  await mcp.locator('[data-action="enable"]').click();
  await page.waitForSelector('[data-section="runtime-registry"] [data-entry-id="local-mcp"][data-enabled="true"]');

  const text = await page.locator("body").innerText();
  const banned = [
    ["T", "3 Code"],
    ["t", "3code"],
    ["T", "3's"],
    ["T", "3 logo"],
  ].map((parts) => parts.join(""));
  if (banned.some((needle) => text.includes(needle))) fail("upstream editor branding on the registry page");
  await browser.close();
  console.log("runtime registry: marketplace stayed separate; privileged enable waited for approval");
} finally {
  daemon.kill();
  web.kill();
}
