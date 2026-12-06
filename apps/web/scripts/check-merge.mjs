// US-020 browser check.
// Approve merge is shown only when CI is green.
// A local GitHub API covers squash success and a branch-protection rejection.
// Pull request 11 on mysticalsin/ide-jarvis is a real sandbox PR. The first run
// merges it from the board. Later runs confirm that merged sha.

import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const evidencePath = path.join(repoRoot, "docs/evidence/us-020/merge.json");
const REAL_PR = 11;
const PROTECT = 'Required status check "ci" is expected.';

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
      // still starting
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function githubToken() {
  // CI checks out with persist-credentials: false, so origin has no embedded
  // token. The web job passes GITHUB_TOKEN. A local origin URL still works.
  // JARVIS_GITHUB_TOKEN is the explicit override. With no token, the caller
  // checks the recorded merge evidence instead of failing here.
  const fromEnv = (process.env.JARVIS_GITHUB_TOKEN || process.env.GITHUB_TOKEN || process.env.GH_TOKEN || "").trim();
  if (fromEnv) return fromEnv;
  try {
    const remote = execFileSync("git", ["remote", "get-url", "origin"], { cwd: repoRoot, encoding: "utf8" }).trim();
    const match = remote.match(/x-access-token:([^@]+)@/);
    if (match) return match[1];
  } catch {
    // No origin remote. The live sandbox read is skipped below.
  }
  return "";
}

async function github(token, path, method = "GET", payload) {
  const response = await fetch(`https://api.github.com${path}`, {
    method,
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: "application/vnd.github+json",
      "User-Agent": "jarvis",
      "X-GitHub-Api-Version": "2022-11-28",
      "Content-Type": "application/json",
    },
    body: payload ? JSON.stringify(payload) : undefined,
  });
  const body = await response.json();
  if (!response.ok && response.status !== 200) {
    return { ok: false, status: response.status, body };
  }
  return { ok: true, status: response.status, body };
}

function eventLog(card, pr) {
  const kinds = [
    { type: "idea_captured", title: card },
    { type: "spec_approved", spec_ref: "openspec/changes/merge", size: "s" },
    { type: "task_ready" },
    { type: "agent_started", family: "anthropic", workspace: { kind: "worktree", path: "/tmp/merge" }, branch: "jarvis/merge" },
    { type: "agent_finished" },
    { type: "review_verdict", family: "open_ai", passed: true, head_sha: "head" },
    { type: "qa_result", passed: true, evidence: "qa" },
  ];
  if (pr) {
    kinds.push({ type: "pr_opened", number: pr.number, url: pr.url });
    kinds.push({ type: "ci_result", passed: true });
  }
  return `${kinds
    .map((kind, index) =>
      JSON.stringify({
        id: `${card}-${index + 1}`,
        seq: index + 1,
        ts_ms: index + 1,
        org_id: "amaris",
        project_id: "merge",
        card_id: card,
        kind,
      }),
    )
    .join("\n")}\n`;
}

function startGithub() {
  const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-us020-gh-"));
  const script = path.join(root, "github.py");
  writeFileSync(
    script,
    `import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
class H(BaseHTTPRequestHandler):
    def do_PUT(self):
        length = int(self.headers.get("Content-Length", "0"))
        self.rfile.read(length)
        if "/pulls/9/" in self.path:
            status, payload = 405, {"message": ${JSON.stringify(PROTECT)}}
        else:
            status, payload = 200, {"sha": "abc123def456", "merged": True, "message": "Pull Request successfully merged"}
        raw = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)
    def log_message(self, *args):
        pass
server = ThreadingHTTPServer(("127.0.0.1", 0), H)
print(server.server_address[1], flush=True)
server.serve_forever()
`,
  );
  const child = spawn("python3", [script], { stdio: ["ignore", "pipe", "inherit"] });
  return new Promise((resolve, reject) => {
    let buf = "";
    child.stdout.on("data", (chunk) => {
      buf += chunk;
      const line = buf.split("\n")[0];
      if (line.trim()) resolve({ child, port: Number(line.trim()) });
    });
    child.on("exit", (code) => reject(new Error(`github server exited ${code}`)));
  });
}

async function boardSession({ apiEnv, webPort, body }) {
  const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-us020-data-"));
  const apiPort = await freePort();
  const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
    cwd: repoRoot,
    env: { ...process.env, ...apiEnv },
    stdio: "ignore",
  });
  const web = spawn(
    "pnpm",
    ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort", "--bypass-lock"],
    { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
  );
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/merge/import`, { method: "POST", body });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  await waitForOk(`http://127.0.0.1:${webPort}/board`);
  return { daemon, web, apiPort };
}

await new Promise((resolve, reject) => {
  const child = spawn("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
  child.on("exit", (code) => (code === 0 ? resolve() : reject(new Error(`cargo build exited ${code}`))));
});

const githubServer = await startGithub();
const local = await boardSession({
  apiEnv: {
    JARVIS_GITHUB_TOKEN: "test-token",
    JARVIS_GITHUB_API: `http://127.0.0.1:${githubServer.port}`,
  },
  webPort: 4176,
  body:
    eventLog("local-wait") +
    eventLog("local-green", { number: 7, url: "https://github.com/acme/sandbox/pull/7" }) +
    eventLog("local-block", { number: 9, url: "https://github.com/acme/sandbox/pull/9" }),
});
const browser = await chromium.launch();
try {
  // Default 1280×720 puts lane actions under the lane and the projection panel on this host.
  const page = await browser.newPage({ viewport: { width: 1440, height: 1200 } });
  await page.goto(`http://127.0.0.1:4176/board?project=merge&stream=${encodeURIComponent(`ws://127.0.0.1:${local.apiPort}`)}`);
  await page.waitForSelector('[data-lane="ready_to_merge"] [data-card-id="local-green"]');
  if ((await page.locator('[data-approve-merge="local-wait"]').count()) !== 0) {
    fail("Approve merge is visible without green CI");
  }
  const button = page.locator('[data-approve-merge="local-green"]');
  if ((await button.count()) !== 1) fail("Approve merge is missing on a green card");
  await button.click();
  await page.waitForSelector('[data-lane="merged"] [data-card-id="local-green"]', { timeout: 10000 });
  await page.locator('[data-approve-merge="local-block"]').click();
  await page.waitForFunction(
    (message) => document.querySelector('[data-card-id="local-block"] [data-blocked]')?.getAttribute("data-blocked") === message,
    PROTECT,
    { timeout: 10000 },
  );
  const lane = await page.locator('[data-card-id="local-block"]').evaluate((node) => node.closest("[data-lane]")?.getAttribute("data-lane"));
  if (lane !== "ready_to_merge") fail(`protected card moved to ${lane}`);
  console.log("Approve merge is CI-gated; protection error stays in Ready to merge");
  await page.close();
} finally {
  local.daemon.kill();
  local.web.kill();
  githubServer.child.kill();
}

const token = githubToken();
if (!token) {
  if (!existsSync(evidencePath)) {
    fail(`no GitHub token for sandbox PR ${REAL_PR}, and ${evidencePath} is missing`);
  }
  const evidence = JSON.parse(readFileSync(evidencePath, "utf8"));
  if (evidence.number !== REAL_PR) fail(`evidence number ${evidence.number} != ${REAL_PR}`);
  if (evidence.base !== "jarvis/sandbox-us020-base") fail(`evidence base ${evidence.base}`);
  if (!evidence.sha) fail(`evidence sha is missing in ${evidencePath}`);
  console.log(
    `live sandbox PR ${REAL_PR} was not re-read: no token in JARVIS_GITHUB_TOKEN, GITHUB_TOKEN, or the origin URL`,
  );
  console.log(`recorded merge evidence is ${evidence.sha} in ${evidencePath}`);
  await browser.close();
  process.exit(0);
}
const current = await github(token, `/repos/mysticalsin/ide-jarvis/pulls/${REAL_PR}`);
if (!current.ok) fail(`cannot read sandbox PR ${REAL_PR}: ${current.status} ${JSON.stringify(current.body).slice(0, 200)}`);
const pr = current.body;
if (pr.base?.ref !== "jarvis/sandbox-us020-base") fail(`sandbox PR base is ${pr.base?.ref}`);
if (!pr.merged) {
  const real = await boardSession({
    apiEnv: { JARVIS_GITHUB_TOKEN: token },
    webPort: 4177,
    body: eventLog("sandbox", { number: REAL_PR, url: pr.html_url }),
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1440, height: 1200 } });
    await page.goto(`http://127.0.0.1:4177/board?project=merge&stream=${encodeURIComponent(`ws://127.0.0.1:${real.apiPort}`)}`);
    await page.waitForSelector('[data-approve-merge="sandbox"]');
    await page.locator('[data-approve-merge="sandbox"]').click();
    await page.waitForSelector('[data-lane="merged"] [data-card-id="sandbox"]', { timeout: 20000 });
    await page.close();
  } finally {
    real.daemon.kill();
    real.web.kill();
  }
  const after = await github(token, `/repos/mysticalsin/ide-jarvis/pulls/${REAL_PR}`);
  if (!after.body.merged) fail(`sandbox PR ${REAL_PR} did not merge`);
  mkdirSync(path.dirname(evidencePath), { recursive: true });
  writeFileSync(
    evidencePath,
    `${JSON.stringify({ number: REAL_PR, sha: after.body.merge_commit_sha, url: after.body.html_url, base: after.body.base.ref }, null, 2)}\n`,
  );
  console.log(`merged real sandbox PR ${after.body.html_url} at ${after.body.merge_commit_sha}`);
} else {
  if (!existsSync(evidencePath)) fail(`PR ${REAL_PR} is merged but ${evidencePath} is missing`);
  const evidence = JSON.parse(readFileSync(evidencePath, "utf8"));
  if (evidence.sha !== pr.merge_commit_sha) fail(`evidence sha ${evidence.sha} != ${pr.merge_commit_sha}`);
  if (evidence.base !== "jarvis/sandbox-us020-base") fail(`evidence base ${evidence.base}`);
  console.log(`confirmed real sandbox merge ${pr.html_url} at ${pr.merge_commit_sha}`);
}
await browser.close();
