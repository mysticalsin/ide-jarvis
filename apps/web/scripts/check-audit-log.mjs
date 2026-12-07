// Acceptance: the RBAC audit page lists audit_entries already stored by jarvisd.
// The seeded local org shows org_created. The page label is MOCK.
// A second read returns the same row. Another org is 404.
// Distributed surfaces pass the branding grep.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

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

execFileSync("bash", [path.join(repoRoot, "scripts/check-no-t3-branding.sh")], { stdio: "inherit" });
pass("distributed surfaces pass the branding grep");

await run("cargo", ["build", "-q", "-p", "jarvisd"]);
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));

const apiPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-audit-log-"));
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

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const firstResponse = await fetch(`http://127.0.0.1:${apiPort}/v1/enterprise/audit`);
  if (!firstResponse.ok) fail(`audit ${firstResponse.status} ${await firstResponse.text()}`);
  const first = await firstResponse.json();
  if (first.label !== "MOCK") fail(`label ${first.label}`);
  if (first.source !== "audit_entries") fail(`source ${first.source}`);
  if (first.coverage !== "stored_rows_only") fail(`coverage ${first.coverage}`);
  if (first.checks_applied !== false) fail("role checks were applied on the audit read");
  if (first.org_id !== "local") fail(`org ${first.org_id}`);
  if (!Array.isArray(first.entries) || first.entries.length !== 1) {
    fail(`entries ${JSON.stringify(first.entries)}`);
  }
  const row = first.entries[0];
  if (row.action !== "org_created" || row.actor_kind !== "system" || row.actor_id !== "migration") {
    fail(`seed row ${JSON.stringify(row)}`);
  }
  if (row.body !== '{"name":"Local"}') fail(`seed body ${row.body}`);
  pass("GET /v1/enterprise/audit lists the stored org_created row and labels the stub MOCK");

  const again = await fetch(`http://127.0.0.1:${apiPort}/v1/enterprise/audit?org_id=local`).then((response) =>
    response.json(),
  );
  if (JSON.stringify(again.entries) !== JSON.stringify(first.entries)) {
    fail(`second read changed entries ${JSON.stringify(again.entries)}`);
  }
  pass("a second audit read returns the same stored row");

  const missing = await fetch(`http://127.0.0.1:${apiPort}/v1/enterprise/audit?org_id=acme`);
  if (missing.status !== 404) fail(`other org status ${missing.status}`);
  const missingBody = await missing.json();
  if (missingBody.error !== "not_found") fail(`other org body ${JSON.stringify(missingBody)}`);
  pass("an org other than local is 404 while the enterprise flag is unset");

  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk("http://127.0.0.1:4173/audit"), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto("http://127.0.0.1:4173/audit");
  await page.waitForSelector('[data-page="rbac-audit"][data-status="ready"]');
  const label = await page.locator("[data-audit-label]").getAttribute("data-audit-label");
  const visible = (await page.locator("[data-mock-label]").innerText()).trim();
  if (label !== "MOCK" || visible !== "MOCK") fail(`screen label ${label} / ${visible}`);
  const note = await page.locator("[data-audit-note]").innerText();
  if (!note.includes("MOCK") || !note.includes("audit_entries already stored")) {
    fail(`note ${note}`);
  }
  const rows = page.locator("[data-audit-row]");
  if ((await rows.count()) !== 1) fail(`row count ${await rows.count()}`);
  const action = await rows.first().getAttribute("data-action");
  const actorKind = await rows.first().getAttribute("data-actor-kind");
  const actorId = await rows.first().getAttribute("data-actor-id");
  const body = (await page.locator("[data-audit-body]").innerText()).trim();
  if (action !== "org_created" || actorKind !== "system" || actorId !== "migration") {
    fail(`visible row ${action} ${actorKind} ${actorId}`);
  }
  if (body !== '{"name":"Local"}') fail(`visible body ${body}`);
  const actions = await page.locator("[data-action]").evaluateAll((nodes) =>
    nodes.map((node) => node.getAttribute("data-action")),
  );
  if (actions.some((name) => name !== "org_created")) fail(`invented actions ${actions.join(",")}`);
  pass("the audit page shows MOCK and the stored org_created row");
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
