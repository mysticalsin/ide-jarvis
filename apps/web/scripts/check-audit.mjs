import { execFileSync, spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const eventsPath = path.join(repoRoot, "examples/events.jsonl");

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
const data = mkdtempSync(path.join(os.tmpdir(), "jarvis-audit-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", data], {
  stdio: "ignore",
});
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);
try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: readFileSync(eventsPath),
  });
  if (!imported.ok) fail(`import ${imported.status} ${await imported.text()}`);
  await waitForOk("http://127.0.0.1:4173/");
  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(
    `http://127.0.0.1:4173/board?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector('[data-stream="open"]');
  await page.locator("[data-audit-toggle]").click();
  const sample = page.locator('[data-event-id="e90"]');
  await sample.waitFor();
  const reason = await sample.getAttribute("data-rejection");
  const card = await sample.locator("[data-card]").getAttribute("data-card");
  const kind = await sample.locator("[data-event-type]").getAttribute("data-event-type");
  const time = await sample.locator("[data-time]").getAttribute("data-time");
  if (reason !== "SameFamilyReview") fail(`sample reason ${reason}`);
  if (card !== "merge-q") fail(`sample card ${card}`);
  if (kind !== "review_verdict") fail(`sample type ${kind}`);
  if (time !== "61860000") fail(`sample time ${time}`);

  const started = Date.now();
  const posted = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body:
      JSON.stringify({
        id: "e-same-2",
        seq: 91,
        ts_ms: 63000000,
        org_id: "amaris",
        project_id: "jarvis",
        card_id: "merge-q",
        agent_id: "devon-3",
        kind: { type: "review_verdict", family: "anthropic", passed: false, head_sha: "b3" },
      }) + "\n",
  });
  if (!posted.ok) fail(`post ${posted.status} ${await posted.text()}`);
  await page.waitForSelector('[data-event-id="e-same-2"]', { timeout: 1000 });
  const elapsed = Date.now() - started;
  if (elapsed > 1000) fail(`audit update took ${elapsed} ms`);
  const fresh = await page.locator('[data-event-id="e-same-2"]').getAttribute("data-rejection");
  if (fresh !== "SameFamilyReview") fail(`new rejection ${fresh}`);
  await browser.close();
  console.log(`audit drawer shows SameFamilyReview; new rejection arrived in ${elapsed} ms`);
} finally {
  daemon.kill();
  web.kill();
}
