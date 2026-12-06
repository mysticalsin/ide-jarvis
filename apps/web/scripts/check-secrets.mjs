// Acceptance: the workspace secrets page lists provider secret names, shows
// MOCK, and has no control that submits a credential. POST of a value is
// refused and the value is absent from the response, the page, and the data
// directory.
import { spawn } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, statSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const marker = ["fixture", "value", "not", "stored"].join("-");

function fail(message) {
  console.error(message);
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

function treeContains(dir, needle) {
  for (const name of readdirSync(dir)) {
    const child = path.join(dir, name);
    if (statSync(child).isDirectory()) {
      if (treeContains(child, needle)) return true;
    } else if (readFileSync(child).includes(Buffer.from(needle))) {
      return true;
    }
  }
  return false;
}

await run("cargo", ["build", "-p", "jarvisd"]);

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-secrets-"));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  { cwd: repoRoot, stdio: "ignore" },
);
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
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
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/workspace/secrets`), viteDied]);

  const catalogResponse = await fetch(`http://127.0.0.1:${apiPort}/v1/workspace/secrets`);
  if (!catalogResponse.ok) fail(`catalog status ${catalogResponse.status}`);
  const catalog = await catalogResponse.json();
  if (catalog.label !== "MOCK" || catalog.stores_values !== false || catalog.writes_git !== false) {
    fail("catalog policy flags");
  }
  if (JSON.stringify(catalog).includes(`"value"`)) fail("catalog JSON has a value field");
  pass("GET /v1/workspace/secrets returns names and the MOCK policy flags");

  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${webPort}/workspace/secrets`);
  await page.waitForSelector('[data-page="workspace-secrets"][data-status="ready"]');

  const mock = await page.locator("[data-mock]").innerText();
  const note = await page.locator("[data-note]").innerText();
  if (mock !== "MOCK" || !note.includes("MOCK")) fail(`MOCK label missing (${mock})`);
  if ((await page.locator("[data-note]").getAttribute("data-stores-values")) !== "false") {
    fail("page says it stores values");
  }
  if ((await page.locator("[data-note]").getAttribute("data-writes-git")) !== "false") {
    fail("page says it writes git");
  }
  if ((await page.locator("[data-note]").getAttribute("data-copies-environment")) !== "false") {
    fail("page says it copies the user environment");
  }
  if (!note.includes("Values stay outside the repo") || !note.includes("Git history stays free of secret values")) {
    fail(`note missing the storage policy (${note})`);
  }
  pass("the secrets page shows MOCK and keeps values outside the repo");

  const expected = [
    ["worktree", "worktree", "0"],
    ["container", "container", "2"],
    ["firecracker", "micro_vm", "0"],
    ["apple_vz", "apple_vz", "0"],
    ["ssh", "ssh", "1"],
    ["daytona", "plugin", "1"],
    ["e2b", "plugin", "1"],
  ];
  for (const [id, kind, count] of expected) {
    const row = page.locator(`[data-provider-id="${id}"]`);
    await row.waitFor();
    if ((await row.getAttribute("data-kind")) !== kind) fail(`${id} kind`);
    if ((await row.getAttribute("data-secret-count")) !== count) fail(`${id} secret count`);
    if ((await row.getAttribute("data-label")) !== "MOCK") fail(`${id} label`);
  }
  if ((await page.locator('[data-provider-id="worktree"]').getAttribute("data-default")) !== "true") {
    fail("worktree is not the default");
  }
  for (const name of ["MODEL_TOKEN", "REGISTRY_TOKEN"]) {
    const slot = page.locator(`[data-provider-id="container"] [data-secret-name="${name}"]`);
    if ((await slot.getAttribute("data-bound")) !== "false") fail(`${name} is bound`);
  }
  if ((await page.locator('[data-provider-id="ssh"] [data-secret-name="SSH_KEY"]').count()) !== 1) {
    fail("ssh slot missing");
  }
  pass("FR-7.1 providers and their secret names are on the page");

  if ((await page.locator("input, textarea").count()) !== 0) fail("a value field is on the page");
  const bind = page.locator('[data-action="bind"]');
  const bindCount = await bind.count();
  if (bindCount < 4) fail(`expected unbound slots to refuse a value (got ${bindCount})`);
  for (let index = 0; index < bindCount; index += 1) {
    if (await bind.nth(index).isEnabled()) fail("bind control accepts a value");
    const text = await bind.nth(index).innerText();
    if (!text.includes("MOCK") || !text.includes("value not accepted")) fail(`bind label (${text})`);
  }
  pass("the page has no credential field and the bind control is refused");

  const preview = page.locator('[data-section="injection-preview"]');
  if ((await preview.getAttribute("data-injected")) !== "MODEL_TOKEN") fail("injected names");
  if ((await preview.getAttribute("data-omitted")) !== "REGISTRY_TOKEN") fail("omitted names");
  if ((await preview.getAttribute("data-unavailable")) !== "MISSING_SLOT") fail("unavailable names");
  const injected = await page.locator("[data-injected-names]").innerText();
  const omitted = await page.locator("[data-omitted-names]").innerText();
  if (!injected.includes("MODEL_TOKEN") || injected.includes("REGISTRY_TOKEN")) {
    fail(`injected line (${injected})`);
  }
  if (!omitted.includes("REGISTRY_TOKEN")) fail(`omitted line (${omitted})`);
  pass("FR-7.5 preview injects only the manifest name");

  const posted = await fetch(`http://127.0.0.1:${apiPort}/v1/workspace/secrets`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name: "MODEL_TOKEN", value: marker }),
  });
  const postedBody = await posted.text();
  if (posted.status !== 400 || !postedBody.includes("secret_values_not_stored")) {
    fail(`POST status ${posted.status} body ${postedBody}`);
  }
  if (postedBody.includes(marker)) fail("POST response echoed the posted body");
  if (treeContains(dataDir, marker)) fail("data directory kept the posted body");
  const pageText = await page.locator("body").innerText();
  if (pageText.includes(marker)) fail("page showed the posted body");
  pass("POST a credential is rejected and the value is absent from storage and the page");

  await browser.close();
} catch (error) {
  daemon.kill();
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
daemon.kill();
web.kill();
