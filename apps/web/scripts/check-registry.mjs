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
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"], {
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

  const banner = await page.locator("[data-runtime-banner]").innerText();
  if (!banner.includes("MOCK")) fail(`runtime banner: ${banner}`);
  if (!banner.toLowerCase().includes("no process is started")) fail(`runtime banner: ${banner}`);

  await mcp.locator('[data-action="health"]').click();
  await page.waitForSelector(
    '[data-section="runtime-registry"] [data-entry-id="local-mcp"][data-health="mock"][data-process-started="false"]',
  );
  const health = await mcp.locator("[data-runtime-stub]").innerText();
  if (!health.includes("MOCK")) fail(`health stub: ${health}`);
  if (!health.toLowerCase().includes("did not start a process")) fail(`health stub: ${health}`);
  const log = await mcp.locator("[data-mcp-log]").first().innerText();
  if (!log.startsWith("MOCK ")) fail(`mcp log: ${log}`);

  await mcp.locator('[data-action="call-tool"]').click();
  await page.waitForSelector('[data-entry-id="local-mcp"] [data-tool-result]');
  const tool = await mcp.locator("[data-tool-result]").innerText();
  if (!tool.includes("MOCK")) fail(`tool stub: ${tool}`);
  if (!tool.toLowerCase().includes("did not dispatch")) fail(`tool stub: ${tool}`);

  const library = page.locator('[data-section="skills-library"]');
  await skill.locator('[data-action="add-to-library"]').click();
  const bound = library.locator('[data-skill-id="review-notes"]');
  await bound.waitFor();
  if ((await bound.getAttribute("data-label")) !== "MOCK") fail("skill binding was not labeled MOCK");
  if ((await bound.getAttribute("data-executed")) !== "false") fail("skill binding claims it executed");
  const skillText = await bound.innerText();
  if (!skillText.includes("MOCK")) fail(`skill note: ${skillText}`);
  if (!skillText.toLowerCase().includes("did not execute")) fail(`skill note: ${skillText}`);

  await bound.locator('[data-action="invoke-skill"]').click();
  await page.waitForSelector('[data-skill-id="review-notes"] [data-invoke-result]');
  const invoked = await bound.locator("[data-invoke-result]").innerText();
  if (!invoked.includes("MOCK") || !invoked.toLowerCase().includes("did not execute")) {
    fail(`invoke stub: ${invoked}`);
  }

  await page.locator('[data-field="skill-user"]').fill("other");
  await page.locator('[data-action="show-library"]').click();
  await page.waitForSelector('[data-section="skills-library"][data-scope="other/jarvis"][data-library="ready"]');
  if ((await library.locator('[data-skill-id="review-notes"]').count()) !== 0) {
    fail("other user's library showed owner skills");
  }
  await page.locator('[data-field="skill-user"]').fill("owner");
  await page.locator('[data-action="show-library"]').click();
  await page.waitForSelector(
    '[data-section="skills-library"][data-scope="owner/jarvis"][data-library="ready"] [data-skill-id="review-notes"]',
  );

  await page.locator('[data-field="git-url"]').fill("https://example.com/skills.git");
  await page.locator('[data-action="import-git"]').click();
  await page.waitForSelector("[data-error]");
  const gitErr = await page.locator("[data-error]").innerText();
  if (!gitErr.includes("MOCK") || !gitErr.toLowerCase().includes("does not fetch")) {
    fail(`git import: ${gitErr}`);
  }
  if ((await library.locator("[data-skill-id]").count()) !== 1) fail("git import added a skill");

  await page.locator('[data-field="zip-name"]').fill("pack.zip");
  await page.locator('[data-action="import-zip"]').click();
  await page.waitForFunction(
    () => document.querySelector("[data-error]")?.textContent?.toLowerCase().includes("does not unpack") ?? false,
  );
  const zipErr = await page.locator("[data-error]").innerText();
  if (!zipErr.includes("MOCK")) fail(`zip import: ${zipErr}`);
  if ((await library.locator("[data-skill-id]").count()) !== 1) fail("zip import added a skill");

  await page.locator('[data-field="skill-md"]').fill(
    "---\nname: folder-skill\ndescription: Supplied by the caller.\n---\nDo not walk.\n",
  );
  await page.locator('[data-field="folder-locator"]').fill("skills/folder-skill");
  await page.locator('[data-action="import-folder"]').click();
  const folder = library.locator('[data-skill-id="folder-skill"]');
  await folder.waitFor();
  const folderText = await folder.innerText();
  if (!folderText.includes("MOCK") || !folderText.toLowerCase().includes("did not walk")) {
    fail(`folder import: ${folderText}`);
  }
  if ((await folder.getAttribute("data-executed")) !== "false") fail("folder skill claims it executed");
  await folder.locator('[data-action="remove-skill"]').click();
  await page.waitForSelector('[data-skill-id="folder-skill"]', { state: "detached" });
  if ((await runtime.locator('[data-entry-id="folder-skill"]').count()) !== 0) {
    fail("library-owned skill stayed in the registry");
  }

  await bound.locator('[data-action="remove-skill"]').click();
  await page.waitForSelector('[data-section="skills-library"] [data-skill-id="review-notes"]', {
    state: "detached",
  });
  if ((await runtime.locator('[data-entry-id="review-notes"]').count()) !== 1) {
    fail("catalog skill left the registry when the library binding was removed");
  }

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
