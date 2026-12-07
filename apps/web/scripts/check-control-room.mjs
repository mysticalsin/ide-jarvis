import { execFileSync, spawn } from "node:child_process";
import { chmodSync, mkdtempSync, writeFileSync } from "node:fs";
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

function run(command, args, cwd) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd });
    let stderr = "";
    let stdout = "";
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.stdout?.on("data", (chunk) => {
      stdout += chunk;
    });
    child.on("close", (code) => {
      if (code === 0) resolve(stdout.trim());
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

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-control-room-"));
const repo = path.join(root, "repo");
const data = path.join(root, "data");
const echoBin = path.join(root, "echo-agent");
const waitBin = path.join(root, "wait-agent");
writeFileSync(
  echoBin,
  `#!/usr/bin/env python3
import os, sys
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
sys.stdout.write("SCROLLBACK-NEEDLE control-room\\n")
sys.stdout.write("ready\\n")
sys.stdout.flush()
while True:
    chunk = os.read(0, 1024)
    if not chunk:
        break
    os.write(1, chunk)
`,
);
writeFileSync(
  waitBin,
  `#!/usr/bin/env python3
import sys, time
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
sys.stdout.write("continue?\\n")
sys.stdout.flush()
time.sleep(60)
`,
);
chmodSync(echoBin, 0o755);
chmodSync(waitBin, 0o755);
await run("git", ["init", "-b", "main", repo], root);
await run("git", ["config", "user.email", "jarvis@example.com"], repo);
await run("git", ["config", "user.name", "Jarvis"], repo);
writeFileSync(path.join(repo, "README"), "base\n");
await run("git", ["add", "README"], repo);
await run("git", ["commit", "-m", "base"], repo);
const base = await run("git", ["rev-parse", "HEAD"], repo);

function ev(id, seq, card, kind) {
  return {
    id,
    seq,
    ts_ms: seq,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: card,
    kind,
  };
}

function ready(card, seq, title) {
  return [
    ev(`${card}-idea`, seq, card, { type: "idea_captured", title }),
    ev(`${card}-spec`, seq + 1, card, {
      type: "spec_approved",
      spec_ref: `openspec/changes/${card}`,
      size: "s",
    }),
    ev(`${card}-ready`, seq + 2, card, { type: "task_ready" }),
  ];
}

await run("cargo", ["build", "-q", "-p", "jarvisd"], repoRoot);
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // free
}
await new Promise((resolve) => setTimeout(resolve, 200));
const apiPort = await freePort();
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", data], {
  env: {
    ...process.env,
    JARVIS_CLAUDE_BIN: waitBin,
    JARVIS_CODEX_BIN: echoBin,
  },
  stdio: "ignore",
});
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);

async function start(card, agent, slug) {
  const response = await fetch(`http://127.0.0.1:${apiPort}/v1/cards/${card}/start`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      agent_id: agent,
      project_id: "jarvis",
      org_id: "amaris",
      repo_id: "R",
      repo_path: repo,
      slug,
      base_commit: base,
    }),
  });
  const text = await response.text();
  if (response.status !== 201) fail(`start ${card} ${response.status} ${text}`);
  return JSON.parse(text);
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const seed = [...ready("echo-card", 1, "Echo"), ...ready("wait-card", 10, "Wait")];
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: seed.map((row) => JSON.stringify(row)).join("\n") + "\n",
  });
  if (!imported.ok) fail(await imported.text());
  const echo = await start("echo-card", "codex", "echo");
  const waiting = await start("wait-card", "claude-code", "wait");
  await waitForOk("http://127.0.0.1:4173/");
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  await page.goto(
    `http://127.0.0.1:4173/control-room?stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForFunction(() => document.querySelectorAll("[data-tile]").length === 2);

  const echoTile = page.locator('[data-label-agent="codex"]');
  const waitTile = page.locator('[data-label-agent="claude-code"]');
  if ((await echoTile.getAttribute("data-label-project")) !== "jarvis") fail("echo project");
  if ((await echoTile.getAttribute("data-label-card")) !== "echo-card") fail("echo card");
  if ((await echoTile.getAttribute("data-label-owner")) !== "agent") fail("echo owner");
  if ((await waitTile.getAttribute("data-label-project")) !== "jarvis") fail("wait project");
  if ((await waitTile.getAttribute("data-label-card")) !== "wait-card") fail("wait card");
  if ((await waitTile.getAttribute("data-label-owner")) !== "agent") fail("wait owner");
  const wallText = await page.locator("[data-terminal-wall]").innerText();
  if (wallText.includes("MOCK")) fail("wall is marked mock");
  console.log("the terminal wall lists every PTY labelled with project, card, agent, and owner");

  await page.waitForSelector('[data-label-agent="claude-code"][data-waiting="true"]', { timeout: 5000 });
  const waitingLabel = await page.locator('[data-label-agent="claude-code"] [data-waiting-label]').textContent();
  if (waitingLabel !== "waiting for input") fail(`waiting label ${waitingLabel}`);
  console.log("a terminal waiting for input is flagged on the wall");

  await echoTile.locator("[data-inspect]").click();
  await page.waitForFunction(() => {
    const pid = document.querySelector("[data-process-pid]")?.getAttribute("data-process-pid") ?? "";
    return Number(pid) > 0;
  });
  const pid = await page.locator("[data-process-pid]").getAttribute("data-process-pid");
  const cwd = await page.locator("[data-process-cwd]").getAttribute("data-process-cwd");
  const program = await page.locator("[data-process-program]").getAttribute("data-process-program");
  const running = await page.locator("[data-process-running]").getAttribute("data-process-running");
  const owner = await page.locator("[data-process-owner]").getAttribute("data-process-owner");
  if (cwd !== echo.workspace) fail(`cwd ${cwd} != ${echo.workspace}`);
  if (program !== echoBin) fail(`program ${program}`);
  if (running !== "yes") fail(`running ${running}`);
  if (owner !== "agent") fail(`owner ${owner}`);
  if (!pid) fail("missing pid");
  console.log("the process inspector reads pid, cwd, program, and running state from the PTY session");

  await page.locator("[data-scrollback-query]").fill("scrollback-needle");
  await page.waitForFunction(
    () => (document.querySelector("[data-scrollback-hits]")?.textContent ?? "").toLowerCase().includes("scrollback-needle"),
  );
  const hits = await page.locator("[data-scrollback-hits]").textContent();
  if (!hits?.includes("SCROLLBACK-NEEDLE")) fail(`hits ${hits}`);
  console.log("searchable scrollback returns matching lines from the daemon buffer");

  await page.locator("[data-archive-query]").fill("scrollback-needle");
  await page.waitForFunction(
    () => (document.querySelector("[data-archive-hits]")?.textContent ?? "").includes("SCROLLBACK-NEEDLE"),
  );
  const archive = await page.locator("[data-archive-hits]").textContent();
  if (!archive?.includes("SCROLLBACK-NEEDLE")) fail(`archive ${archive}`);
  const archiveLabel = await page.locator(".scrollback-search").nth(1).textContent();
  if (!archiveLabel?.includes("7-day archive")) fail(`archive label ${archiveLabel}`);
  console.log("FR-6.6 persisted scrollback is searchable beyond the live buffer");

  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await page.waitForFunction(() => document.querySelectorAll("[data-tile]").length === 2);
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  if (overflow > 1) fail(`mobile overflow ${overflow}`);
  await page.locator('[data-label-agent="codex"] [data-inspect]').click();
  await page.locator("[data-scrollback-query]").fill("ready");
  await page.waitForFunction(
    () => (document.querySelector("[data-scrollback-hits]")?.textContent ?? "").includes("ready"),
  );
  if ((await page.locator("[data-terminal-rail]").count()) !== 1) fail("missing terminal rail");
  console.log("control room keeps the wall, inspector, and scrollback search on a narrow viewport");

  await browser.close();
  if (!waiting.terminal_id) fail("wait card has no terminal");
} finally {
  daemon.kill();
  web.kill();
}
