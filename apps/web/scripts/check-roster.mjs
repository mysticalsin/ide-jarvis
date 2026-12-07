// The roster page lists agents and sessions from GET /v1/roster.
// A daemon with no started card shows registered agents and no sessions, without MOCK.
// After a card start, the same page lists that live PTY session.
// ?fixture=mock shows sample rows and a visible MOCK label.
// When jarvisd does not answer, the page lists no agents.
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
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

function git(cwd, args) {
  execFileSync("git", args, { cwd, stdio: "pipe" });
}

function readyLog() {
  const events = [
    {
      id: "e1",
      seq: 1,
      ts_ms: 1,
      org_id: "amaris",
      project_id: "jarvis",
      card_id: "c-roster",
      kind: { type: "idea_captured", title: "Roster" },
    },
    {
      id: "e2",
      seq: 2,
      ts_ms: 2,
      org_id: "amaris",
      project_id: "jarvis",
      card_id: "c-roster",
      kind: {
        type: "spec_approved",
        spec_ref: "openspec/changes/roster",
        size: "s",
        touched_paths: [],
      },
    },
    {
      id: "e3",
      seq: 3,
      ts_ms: 3,
      org_id: "amaris",
      project_id: "jarvis",
      card_id: "c-roster",
      kind: { type: "task_ready" },
    },
  ];
  return events.map((event) => JSON.stringify(event)).join("\n");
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

execFileSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-roster-ui-"));
const repo = path.join(root, "repo");
const data = path.join(root, "data");
mkdirSync(repo);
git(repo, ["init", "-b", "main"]);
git(repo, ["config", "--local", "user.name", "Jarvis Test"]);
git(repo, ["config", "--local", "user.email", "jarvis-test@example.com"]);
git(repo, ["config", "--local", "commit.gpgsign", "false"]);
writeFileSync(path.join(repo, "README"), "base\n");
git(repo, ["add", "README"]);
git(repo, ["commit", "-m", "base"]);
const base = execFileSync("git", ["rev-parse", "HEAD"], { cwd: repo, encoding: "utf8" }).trim();

const claude = path.join(root, "claude");
writeFileSync(
  claude,
  `#!/usr/bin/env python3
import os, sys, time
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
parent = os.getppid()
while os.getppid() == parent:
    time.sleep(0.2)
`,
);
chmodSync(claude, 0o755);

const sidecar = path.join(root, "sidecar.py");
writeFileSync(
  sidecar,
  `#!/usr/bin/env python3
import json, os, sys, threading, time
from pathlib import Path
parent = os.getppid()

def watch():
    while os.getppid() == parent:
        time.sleep(0.2)
    os._exit(0)

threading.Thread(target=watch, daemon=True).start()
log = Path(os.environ["HOME"]) / "commands.jsonl"
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    with log.open("a") as handle:
        handle.write(line + "\\n")
    msg = json.loads(line)
    if msg.get("type") != "session.start":
        continue
    event = {
        "type": "session.started",
        "cardId": msg.get("cardId", ""),
        "orgId": msg.get("orgId", ""),
        "projectId": msg.get("projectId", ""),
        "agentId": msg.get("agentId", ""),
        "family": msg.get("family", "anthropic"),
        "branch": msg.get("branch", ""),
        "workspace": {"kind": "worktree", "path": msg.get("cwd", "")},
    }
    sys.stdout.write(json.dumps(event) + "\\n")
    sys.stdout.flush()
`,
);

const apiPort = await freePort();
const webPort = await freePort();
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", data],
  {
    cwd: repoRoot,
    env: {
      ...process.env,
      JARVIS_AGENTS: "claude-code,codex",
      JARVIS_CLAUDE_BIN: claude,
      JARVIS_T4_COMMAND: `python3 ${sidecar}`,
    },
    stdio: "ignore",
  },
);
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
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
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/roster`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${webPort}/roster`);
  await page.waitForSelector('[data-page="agent-roster"][data-status="ready"][data-source="live"]');

  const text = await page.locator("body").innerText();
  const banned = [
    ["T", "3 Code"],
    ["t", "3code"],
    ["T", "3's"],
    ["T", "3 logo"],
    ["T", "3 name"],
  ].map((parts) => parts.join(""));
  for (const needle of banned) {
    if (text.includes(needle)) fail(`upstream editor branding on the roster page: ${needle}`);
  }
  if (text.includes("MOCK")) fail("live roster showed MOCK");
  if ((await page.locator("[data-mock]").count()) !== 0) fail("live roster rendered a mock marker");
  pass("the live roster does not label jarvisd data as MOCK");

  const agents = page.locator('[data-section="agents"]');
  await agents.locator('[data-agent-id="claude-code"][data-family="anthropic"][data-active="false"]').waitFor();
  await agents.locator('[data-agent-id="codex"][data-family="open_ai"][data-active="false"]').waitFor();
  await page.locator("[data-empty-sessions]").waitFor();
  if ((await page.locator('[data-section="sessions"] [data-terminal-id]').count()) !== 0) {
    fail("empty daemon invented a session");
  }
  pass("the roster lists registered agents from jarvisd and no sessions when none are running");

  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: readyLog(),
  });
  if (!imported.ok) fail(`import failed ${imported.status} ${await imported.text()}`);
  const started = await fetch(`http://127.0.0.1:${apiPort}/v1/cards/c-roster/start`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      agent_id: "claude-code",
      project_id: "jarvis",
      org_id: "amaris",
      repo_id: "R",
      repo_path: repo,
      slug: "roster",
      base_commit: base,
    }),
  });
  const startedBody = await started.json();
  if (!started.ok) fail(`start failed ${started.status} ${JSON.stringify(startedBody)}`);
  const terminal = startedBody.terminal_id;
  if (!terminal) fail(`start did not return a terminal: ${JSON.stringify(startedBody)}`);

  await page.locator('[data-action="refresh"]').click();
  const session = page.locator(
    `[data-section="sessions"] [data-terminal-id="${terminal}"][data-agent-id="claude-code"][data-card-id="c-roster"][data-project-id="jarvis"][data-owner="agent"][data-running="true"]`,
  );
  await session.waitFor();
  await agents.locator('[data-agent-id="claude-code"][data-active="true"]').waitFor();
  await agents.locator('[data-agent-id="codex"][data-active="false"]').waitFor();
  const after = await page.locator("body").innerText();
  if (after.includes("MOCK") || (await page.locator("[data-mock]").count()) !== 0) {
    fail("a live session was labelled MOCK");
  }
  pass("the roster lists the live PTY session jarvisd started for the card");

  await page.goto(`http://127.0.0.1:${webPort}/roster?fixture=mock`);
  await page.waitForSelector('[data-page="agent-roster"][data-source="mock"][data-status="ready"]');
  const mock = await page.locator("[data-mock='yes']").innerText();
  if (!mock.includes("MOCK")) fail(`fixture did not show MOCK: ${mock}`);
  await page.locator('[data-section="agents"] [data-agent-id="mock-agent"]').waitFor();
  await page.locator('[data-section="sessions"] [data-terminal-id="mock-1"]').waitFor();
  pass("a faked roster is labelled MOCK");

  daemon.kill();
  await page.goto(`http://127.0.0.1:${webPort}/roster`);
  await page.waitForSelector('[data-page="agent-roster"][data-status="unavailable"]');
  if ((await page.locator("[data-agent-id]").count()) !== 0) fail("unavailable roster invented agents");
  if ((await page.locator("[data-terminal-id]").count()) !== 0) fail("unavailable roster invented sessions");
  const down = await page.locator("body").innerText();
  if (down.includes("MOCK")) fail("unavailable roster showed MOCK");
  if (!down.includes("Roster unavailable")) fail(`missing unavailable copy: ${down}`);
  pass("when jarvisd does not answer the roster lists no agents");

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
