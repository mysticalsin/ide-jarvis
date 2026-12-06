// FR-18.3: the audit log page lists approval, merge, and deploy rows from the
// event log, shows the seeded enterprise audit row, and labels secret access
// and plugin install as MOCK gaps. A later import appears after Refresh.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const log = `{"id":"a-idea","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"idea_captured","title":"Audit card"}}
{"id":"a-spec","seq":2,"ts_ms":2,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"spec_approved","spec_ref":"openspec/changes/audit","size":"s"}}
{"id":"a-ready","seq":3,"ts_ms":3,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"task_ready"}}
{"id":"a-start","seq":4,"ts_ms":4,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"agent_started","family":"anthropic","workspace":{"kind":"worktree","path":"/tmp/audit"},"branch":"jarvis/audit-card"}}
{"id":"a-done","seq":5,"ts_ms":5,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"agent_finished"}}
{"id":"a-review","seq":6,"ts_ms":6,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"vera","kind":{"type":"review_verdict","family":"open_ai","passed":true,"head_sha":"abc"}}
{"id":"a-qa","seq":7,"ts_ms":7,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"qa","kind":{"type":"qa_result","passed":true,"evidence":"qa/audit"}}
{"id":"a-ci","seq":8,"ts_ms":8,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"ci_result","passed":true}}
{"id":"a-approve","seq":9,"ts_ms":9,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"tony","kind":{"type":"merge_approved","by":"tony"}}
{"id":"a-merge","seq":10,"ts_ms":10,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"merged","sha":"abc"}}
{"id":"a-deploy","seq":11,"ts_ms":11,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"deployed","env":"prod"}}
`;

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

await run("cargo", ["build", "-q", "-p", "jarvisd"]);
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // free
}
await new Promise((resolve) => setTimeout(resolve, 200));
const apiPort = await freePort();
const data = mkdtempSync(path.join(os.tmpdir(), "jarvis-audit-log-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", data], {
  stdio: "ignore",
});
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);
try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: log,
  });
  if (!imported.ok) fail(`import ${imported.status} ${await imported.text()}`);
  await waitForOk("http://127.0.0.1:4173/");
  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto("http://127.0.0.1:4173/audit?project=jarvis");
  await page.waitForSelector('[data-audit-status="ready"]');

  const spec = page.locator('[data-audit-row="a-spec"]');
  await spec.waitFor();
  if ((await spec.getAttribute("data-category")) !== "approval") fail("spec category");
  if ((await spec.getAttribute("data-action")) !== "spec_approved") fail("spec action");
  if ((await spec.getAttribute("data-source")) !== "event_log") fail("spec source");
  if ((await spec.getAttribute("data-card")) !== "audit-card") fail("spec card");

  const approved = page.locator('[data-audit-row="a-approve"]');
  if ((await approved.getAttribute("data-category")) !== "approval") fail("approve category");
  if ((await approved.getAttribute("data-action")) !== "merge_approved") fail("approve action");
  if ((await approved.getAttribute("data-actor")) !== "tony") fail("approve actor");

  const merged = page.locator('[data-audit-row="a-merge"]');
  if ((await merged.getAttribute("data-category")) !== "merge") fail("merge category");
  if ((await merged.getAttribute("data-action")) !== "merged") fail("merge action");

  const deployed = page.locator('[data-audit-row="a-deploy"]');
  if ((await deployed.getAttribute("data-category")) !== "deploy") fail("deploy category");
  if ((await deployed.getAttribute("data-action")) !== "deployed") fail("deploy action");
  if ((await deployed.getAttribute("data-time")) !== "11") fail("deploy time");

  if ((await page.locator('[data-audit-row="a-idea"]').count()) !== 0) fail("idea is on the audit log");
  if ((await page.locator('[data-audit-row="a-review"]').count()) !== 0) fail("review is on the audit log");

  const enterprise = page.locator('[data-action="org_created"]');
  await enterprise.waitFor();
  if ((await enterprise.getAttribute("data-source")) !== "enterprise") fail("enterprise source");
  if ((await enterprise.getAttribute("data-org")) !== "local") fail("enterprise org");
  if ((await enterprise.getAttribute("data-category")) !== "recorded") fail("enterprise category");

  const secret = page.locator('[data-audit-gap="secret_access"]');
  const plugin = page.locator('[data-audit-gap="plugin_install"]');
  if ((await secret.getAttribute("data-mock")) !== "MOCK") fail("secret gap mock");
  if ((await plugin.getAttribute("data-mock")) !== "MOCK") fail("plugin gap mock");
  const secretText = await secret.innerText();
  const pluginText = await plugin.innerText();
  if (!secretText.includes("MOCK")) fail(`secret gap text ${secretText}`);
  if (!pluginText.includes("MOCK")) fail(`plugin gap text ${pluginText}`);
  if ((await page.locator('[data-category="secret_access"]').count()) !== 0) fail("invented secret row");
  if ((await page.locator('[data-category="plugin_install"]').count()) !== 0) fail("invented plugin row");

  await page.locator('[data-audit-filter="deploy"]').click();
  await page.waitForSelector('[data-audit-filter="deploy"][aria-pressed="true"]');
  if ((await page.locator('[data-audit-row="a-deploy"]').count()) !== 1) fail("deploy filter hid the deploy");
  if ((await page.locator('[data-audit-row="a-spec"]').count()) !== 0) fail("deploy filter kept the spec");
  if ((await page.locator('[data-action="org_created"]').count()) !== 0) fail("deploy filter kept enterprise");

  await page.locator('[data-audit-filter="all"]').click();
  await page.waitForSelector('[data-audit-row="a-spec"]');

  const late = `${JSON.stringify({
    id: "a-late",
    seq: 1,
    ts_ms: 99,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: "audit-late",
    agent_id: "devon",
    kind: { type: "deployed", env: "stage" },
  })}\n`;
  const posted = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: late,
  });
  if (!posted.ok) fail(`late import ${posted.status} ${await posted.text()}`);
  await page.locator("[data-audit-refresh]").click();
  await page.waitForSelector('[data-audit-row="a-late"]');
  if ((await page.locator('[data-audit-row="a-late"]').getAttribute("data-category")) !== "deploy") {
    fail("late deploy category");
  }

  await browser.close();
  console.log("audit log shows approval, merge, deploy, enterprise org_created, and MOCK gaps");
} finally {
  daemon.kill();
  web.kill();
}
