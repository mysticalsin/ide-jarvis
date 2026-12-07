/**
 * P0 "Effortless UX" end-to-end checks against a real jarvisd + vite:
 * - P0-1 GET /v1/onboarding/detect shape (real CLI/PATH, repo scan, Ollama probe, VM tiers),
 *   the non-blocking rail nudge, Skip persisting completion in the data dir, the
 *   palette "Open welcome" command and all four wizard steps.
 * - P0-2 rail "More" disclosure: collapsed by default, persisted, auto-expanded on its routes.
 * - P0-3 omnibar groups: Files, Symbols, Threads from daemon search, Routes from the rail.
 * - P0-5 Undo toast for LLM provider delete re-upserts the saved config.
 *
 * The local Ollama-protocol server below is a test fixture (it answers /api/tags only);
 * detection and the provider probe run their real code paths against it.
 */
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

function fail(message) {
  console.error(`FAIL: ${message}`);
  process.exit(1);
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

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // Starting up.
    }
    if (Date.now() - started > 25_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function git(cwd, args) {
  execFileSync("git", ["-C", cwd, ...args], { stdio: "pipe" });
}

function makeRepo(dir, files) {
  for (const [rel, content] of Object.entries(files)) {
    mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
    writeFileSync(path.join(dir, rel), content);
  }
  git(dir, ["init", "-b", "main"]);
  git(dir, ["config", "user.email", "e2e@jarvis.local"]);
  git(dir, ["config", "user.name", "Jarvis E2E"]);
  git(dir, ["add", "."]);
  git(dir, ["commit", "-m", "initial commit"]);
}

const tmpBase = mkdtempSync(path.join(os.tmpdir(), "jarvis-onboarding-e2e-"));
const dataDir = path.join(tmpBase, "data");
const ws = path.join(tmpBase, "ws");
mkdirSync(dataDir, { recursive: true });
mkdirSync(ws, { recursive: true });
makeRepo(path.join(ws, "alpha"), {
  "README.md": "# alpha\n",
  "src/greet.rs": "/// Says hello.\npub fn greet_user(name: &str) -> String {\n    format!(\"hello {name}\")\n}\n",
});
makeRepo(path.join(ws, "beta"), { "README.md": "# beta\n" });

execFileSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

// Local Ollama-protocol fixture: answers /api/tags like an Ollama daemon with one model.
const ollama = http.createServer((req, res) => {
  const url = req.url || "/";
  if (req.method === "GET" && url.startsWith("/api/tags")) {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ models: [{ name: "llama3.3:latest" }] }));
    return;
  }
  if (req.method === "GET" && url === "/") {
    res.writeHead(200, { "content-type": "text/plain" });
    res.end("Ollama is running");
    return;
  }
  res.writeHead(404, { "content-type": "application/json" });
  res.end(JSON.stringify({ error: "not found" }));
});
await new Promise((resolve) => ollama.listen(0, "127.0.0.1", resolve));
const ollamaAddr = `127.0.0.1:${ollama.address().port}`;

const daemonPort = await freePort();
const webPort = await freePort();
const daemonUrl = `http://127.0.0.1:${daemonPort}`;
const webUrl = `http://127.0.0.1:${webPort}`;

const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(daemonPort), "--data-dir", dataDir],
  {
    cwd: repoRoot,
    env: { ...process.env, JARVIS_WORKSPACE_ROOT: ws, JARVIS_OLLAMA_ADDR: ollamaAddr },
    stdio: ["ignore", "pipe", "pipe"],
  },
);

const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort", "--bypass-lock"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: daemonUrl }, stdio: ["ignore", "pipe", "pipe"] },
);

let browser;
const cleanup = () => {
  try {
    daemon.kill("SIGTERM");
  } catch {}
  try {
    web.kill("SIGTERM");
  } catch {}
  try {
    ollama.close();
  } catch {}
};
process.on("exit", cleanup);

async function getJson(url) {
  const response = await fetch(url, { cache: "no-store" });
  if (!response.ok) fail(`${url} -> ${response.status}: ${await response.text()}`);
  return response.json();
}

async function listProviders() {
  const body = await getJson(`${daemonUrl}/v1/llm/providers`);
  return Array.isArray(body.providers) ? body.providers : [];
}

const EXPLAIN_PROMPT =
  "Explain how this repository is structured: entry points, main modules, and how to run and test it.";

try {
  await waitForOk(`${daemonUrl}/v1/health`);
  await waitForOk(`${webUrl}/board?project=jarvis`);

  // ---------------------------------------------------------------- P0-1 API
  const detect = await getJson(`${daemonUrl}/v1/onboarding/detect`);
  if (detect.completed !== false) fail(`fresh data dir must report completed=false: ${JSON.stringify(detect)}`);
  if (detect.providers_configured !== 0) fail(`expected 0 providers, got ${detect.providers_configured}`);
  const ollamaRow = (detect.llms || []).find((item) => item.kind === "ollama");
  if (!ollamaRow || ollamaRow.available !== true || ollamaRow.address !== ollamaAddr) {
    fail(`ollama probe did not report the reachable fixture: ${JSON.stringify(ollamaRow)}`);
  }
  if (!Array.isArray(ollamaRow.models) || !ollamaRow.models.includes("llama3.3:latest")) {
    fail(`ollama probe did not read /api/tags models: ${JSON.stringify(ollamaRow)}`);
  }
  const cliNames = (detect.clis || []).map((cli) => cli.name).sort();
  const expectedClis = ["bwrap", "claude", "codex", "docker", "gemini", "gh", "git", "ollama", "podman", "rg"];
  if (JSON.stringify(cliNames) !== JSON.stringify(expectedClis)) {
    fail(`clis must list ${expectedClis.join(",")}; got ${cliNames.join(",")}`);
  }
  const gitCli = detect.clis.find((cli) => cli.name === "git");
  if (!gitCli.found || typeof gitCli.path !== "string" || !gitCli.path) {
    fail(`git must be found on PATH with its path: ${JSON.stringify(gitCli)}`);
  }
  const repoNames = (detect.repos || []).map((repo) => repo.name).sort();
  if (JSON.stringify(repoNames) !== JSON.stringify(["alpha", "beta"])) {
    fail(`repo scan under JARVIS_WORKSPACE_ROOT must find alpha,beta; got ${repoNames.join(",")}`);
  }
  if (detect.repos.some((repo) => repo.branch !== "main")) fail(`repo branch not read: ${JSON.stringify(detect.repos)}`);
  if (!Array.isArray(detect.vm_tiers) || detect.vm_tiers.length === 0) {
    fail(`vm_tiers must reuse project VM tier detection: ${JSON.stringify(detect.vm_tiers)}`);
  }
  if (JSON.stringify(detect).includes("sk-")) fail("detect must never echo secret values");
  pass("P0-1 GET /v1/onboarding/detect returns real LLM, CLI, repo and VM-tier detection");

  browser = await chromium.launch();
  const pageErrors = [];
  const newPage = async () => {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();
    page.on("pageerror", (err) => pageErrors.push(err.message));
    return page;
  };

  // ------------------------------------------------- P0-1 nudge + skip persists
  const page = await newPage();
  await page.goto(`${webUrl}/board?project=jarvis&nowelcome=1`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector("[data-rail]");
  await page.waitForTimeout(1500);
  if (await page.locator("[data-welcome-nudge]").count()) fail("?nowelcome=1 must suppress the welcome nudge");
  if (await page.locator("[data-welcome]").count()) fail("the welcome dialog must never auto-open");

  await page.goto(`${webUrl}/board?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector("[data-welcome-nudge]");
  if (await page.locator("[data-welcome]").count()) fail("the nudge must not block: no dialog until the user asks");
  await page.locator('[data-rail] a[href^="/code"]').first().click();
  await page.waitForURL(/\/code/);
  await page.goBack();
  await page.waitForURL(/\/board/);
  pass("P0-1 fresh setup shows a non-blocking 'Set up Jarvis' nudge; ?nowelcome=1 suppresses it");

  await page.locator("[data-welcome-nudge-start]").click();
  await page.waitForSelector('[data-welcome] [data-welcome-step="1"]');
  await page.locator("[data-welcome-skip]").click();
  await page.locator("[data-welcome]").waitFor({ state: "detached" });
  const afterSkip = await getJson(`${daemonUrl}/v1/onboarding/status`);
  if (afterSkip.completed !== true || afterSkip.skipped !== true) {
    fail(`Skip must persist completion: ${JSON.stringify(afterSkip)}`);
  }
  const marker = path.join(dataDir, "onboarding.json");
  if (!existsSync(marker)) fail("Skip must write onboarding.json in the data dir");
  if (!JSON.parse(readFileSync(marker, "utf8")).skipped) fail("marker must record skipped=true");
  if (await page.locator("[data-welcome-nudge]").count()) fail("nudge must disappear after Skip");

  const page2 = await newPage();
  await page2.goto(`${webUrl}/board?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page2.waitForSelector("[data-rail]");
  await page2.waitForTimeout(1500);
  if (await page2.locator("[data-welcome-nudge]").count()) {
    fail("after Skip the daemon marker must hide the nudge even with fresh localStorage");
  }
  pass("P0-1 Skip persists completion in the data dir (onboarding.json) across browsers");

  // ------------------------------------------- P0-1 reopen from palette, 4 steps
  await page2.keyboard.press("Control+k");
  await page2.locator("[data-palette-query]").fill("open welcome");
  await page2.keyboard.press("Enter");
  await page2.waitForSelector('[data-welcome] [data-welcome-step="1"]');
  pass("P0-1 'Open welcome' palette command reopens the setup dialog");

  await page2.waitForSelector('[data-welcome-ollama="available"]');
  await page2.locator('[data-welcome-cli="git"][data-found="yes"]').waitFor();
  await page2.locator("[data-welcome-use-ollama]").click();
  await page2.waitForSelector("[data-welcome-test]");
  const testTone = await page2.locator("[data-welcome-test]").getAttribute("data-welcome-test");
  if (testTone !== "ok") fail(`Ollama connect test failed: ${await page2.locator("[data-welcome-test]").innerText()}`);
  const savedOllama = (await listProviders()).find((item) => item.id === "ollama");
  if (!savedOllama || savedOllama.base_url !== `http://${ollamaAddr}` || savedOllama.default_model !== "llama3.3:latest") {
    fail(`wizard must save the detected Ollama provider: ${JSON.stringify(savedOllama)}`);
  }
  pass("P0-1 step 1 connects the detected local Ollama and runs the real provider test");

  await page2.locator("[data-welcome-next]").click();
  await page2.waitForSelector('[data-welcome] [data-welcome-step="2"]');
  if (!(await page2.locator('[data-welcome-repo="alpha"]').isChecked())) fail("first detected repo must be preselected");
  await page2.locator('[data-welcome-repo="beta"]').check();
  if ((await page2.locator("[data-welcome-project]").inputValue()) !== "jarvis") fail("project select must default to the active project");
  pass("P0-1 step 2 lists detected repos and the project");

  await page2.locator("[data-welcome-next]").click();
  await page2.waitForSelector('[data-welcome] [data-welcome-step="3"]');
  await page2.waitForSelector("[data-welcome-vm-tiers] [data-welcome-vm-tier]");
  await page2.locator("[data-welcome-boot-vm]").click();
  await page2.waitForSelector("[data-welcome-vm-result]", { timeout: 60_000 });
  const vmTone = await page2.locator("[data-welcome-vm-result]").getAttribute("data-welcome-vm-result");
  if (vmTone !== "ok") fail(`VM boot failed: ${await page2.locator("[data-welcome-vm-result]").innerText()}`);
  const vm = await getJson(`${daemonUrl}/v1/projects/jarvis/vm`);
  const vmState = JSON.stringify(vm);
  if (!vmState.includes("running")) fail(`daemon must report the VM running: ${vmState}`);
  if (!vmState.includes(path.join(ws, "beta"))) fail(`VM root must be the picked repo: ${vmState}`);
  pass("P0-1 step 3 boots the Project VM rooted at the picked repo");

  await page2.locator("[data-welcome-next]").click();
  await page2.waitForSelector('[data-welcome] [data-welcome-step="4"]');
  await page2.locator('[data-welcome-template="explain-repo"]').click();
  await page2.waitForURL(/\/threads/);
  await page2.waitForSelector("[data-threads-prompt]");
  await page2.waitForFunction(
    (expected) => document.querySelector("[data-threads-prompt]")?.value === expected,
    EXPLAIN_PROMPT,
  );
  if (page2.url().includes("prompt=")) fail(`?prompt= must be consumed from the URL: ${page2.url()}`);
  const done = await getJson(`${daemonUrl}/v1/onboarding/status`);
  if (done.completed !== true || done.skipped !== false) fail(`finishing must mark completed: ${JSON.stringify(done)}`);
  const doneMarker = JSON.parse(readFileSync(marker, "utf8"));
  if (doneMarker.repo !== path.join(ws, "beta")) fail(`marker must record the picked repo: ${JSON.stringify(doneMarker)}`);
  pass("P0-1 step 4 opens /threads with the starter prompt prefilled and marks setup complete");
  await fetch(`${daemonUrl}/v1/projects/jarvis/vm/stop`, { method: "POST" });

  // ------------------------------------------------------------- P0-2 rail
  const page3 = await newPage();
  await page3.goto(`${webUrl}/board?project=jarvis`, { waitUntil: "domcontentloaded" });
  const more = page3.locator("[data-rail-more]");
  await more.waitFor();
  const settingsLink = page3.locator('[data-rail-more-list] a[href^="/settings"]');
  if ((await more.getAttribute("aria-expanded")) !== "false") fail("More must start collapsed");
  if (await settingsLink.isVisible()) fail("secondary links must be hidden while More is collapsed");
  for (const id of ["threads", "code", "board", "factory", "control-room", "models"]) {
    const href = id === "control-room" ? "/control-room" : `/${id}`;
    const link = page3.locator(`[data-rail] .rail-nav a[href^="${href}"]`).first();
    if (!(await link.isVisible())) fail(`primary rail item ${id} must stay visible`);
  }
  await more.click();
  if ((await more.getAttribute("aria-expanded")) !== "true") fail("More must expand on click");
  await settingsLink.waitFor({ state: "visible" });
  await page3.reload({ waitUntil: "domcontentloaded" });
  await page3.locator("[data-rail-more]").waitFor();
  if ((await page3.locator("[data-rail-more]").getAttribute("aria-expanded")) !== "true") {
    fail("More open state must persist across reload");
  }
  await page3.locator("[data-rail-more]").click();
  if ((await page3.locator("[data-rail-more]").getAttribute("aria-expanded")) !== "false") fail("More must collapse");
  await page3.goto(`${webUrl}/settings?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page3.locator("[data-rail-more]").waitFor();
  if ((await page3.locator("[data-rail-more]").getAttribute("aria-expanded")) !== "true") {
    fail("More must auto-expand when the active route lives inside it");
  }
  const current = page3.locator('[data-rail] a[aria-current="page"]');
  if (!(await current.first().isVisible())) fail("aria-current rail link must be visible on a More route");
  pass("P0-2 rail shows six primary items; More disclosure persists and auto-expands on its routes");

  // ---------------------------------------------------------- P0-3 omnibar
  const threadResponse = await fetch(`${daemonUrl}/v1/code/threads`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ project: "jarvis", title: "Greet refactor" }),
  });
  if (!threadResponse.ok) fail(`could not create thread fixture: ${await threadResponse.text()}`);

  const page4 = await newPage();
  await page4.goto(`${webUrl}/board?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page4.waitForSelector("[data-rail]");
  await page4.keyboard.press("Control+k");
  await page4.locator("[data-palette-query]").fill("greet");
  await page4.waitForSelector('[data-omni-kind="file"][data-omni-id="alpha/src/greet.rs"]');
  await page4.waitForSelector('[data-omni-kind="symbol"][data-omni-id*="greet_user"]');
  await page4.waitForSelector('[data-omni-kind="thread"]');
  for (const group of ["file", "symbol", "thread"]) {
    if (!(await page4.locator(`[data-omni-group="${group}"]`).count())) fail(`omnibar group header ${group} missing`);
  }
  pass("P0-3 omnibar shows Files, Symbols and Threads groups from daemon search");

  await page4.locator("[data-palette-query]").fill("settings");
  await page4.waitForSelector('[data-omni-kind="route"][data-omni-id="settings"]');
  await page4.keyboard.press("Enter");
  await page4.waitForURL(/\/settings/);
  pass("P0-3 omnibar Routes group navigates by keyboard");

  // -------------------------------------------------------- P0-5 undo toast
  const page5 = await newPage();
  await page5.goto(`${webUrl}/models?project=jarvis`, { waitUntil: "domcontentloaded" });
  await page5.locator('[data-llm-provider="ollama"] [data-llm-delete]').click();
  await page5.waitForSelector('[data-toast="llm-provider-delete"][data-toast-state="open"]');
  if ((await listProviders()).some((item) => item.id === "ollama")) fail("delete must remove the provider in the daemon");
  await page5.locator('[data-toast="llm-provider-delete"] [data-toast-undo]').click();
  await page5.waitForSelector('[data-toast="llm-provider-delete"][data-toast-state="undone"]');
  const outcome = await page5.locator('[data-toast="llm-provider-delete"] [data-toast-outcome]').innerText();
  if (!outcome.includes("Restored")) fail(`undo outcome must say Restored: ${outcome}`);
  const restored = (await listProviders()).find((item) => item.id === "ollama");
  if (!restored || restored.base_url !== savedOllama.base_url || restored.default_model !== savedOllama.default_model) {
    fail(`undo must re-upsert the saved provider config: ${JSON.stringify(restored)}`);
  }
  await page5.locator('[data-llm-provider="ollama"]').waitFor();
  pass("P0-5 provider delete shows an Undo toast that re-upserts the saved config");

  if (pageErrors.length > 0) fail(`uncaught page errors: ${pageErrors.join("; ")}`);
  console.log("\nALL P0 ONBOARDING / RAIL / OMNIBAR / TOAST CHECKS PASSED");
} finally {
  try {
    await fetch(`${daemonUrl}/v1/projects/jarvis/vm/stop`, { method: "POST" });
  } catch {}
  if (browser) await browser.close();
  cleanup();
}
