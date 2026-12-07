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

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-inspector-"));
const repo = path.join(root, "repo");
const data = path.join(root, "data");
const claude = path.join(root, "claude");
writeFileSync(
  claude,
  `#!/usr/bin/env python3
import os, sys
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
os.write(1, b"ready\\n")
buf = b""
while True:
    chunk = os.read(0, 1024)
    if not chunk:
        break
    os.write(1, chunk)
    buf += chunk
    if b"write" in buf:
        open("agent-wrote.txt", "w").write("from the agent\\n")
        os.write(1, b"wrote\\n")
        buf = b""
`,
);
chmodSync(claude, 0o755);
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

await run("cargo", ["build", "-q", "-p", "jarvisd"], repoRoot);
try {
  execFileSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // free
}
await new Promise((resolve) => setTimeout(resolve, 200));
const apiPort = await freePort();
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", data], {
  env: { ...process.env, JARVIS_CLAUDE_BIN: claude },
  stdio: "ignore",
});
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "4173", "--strictPort", "--bypass-lock"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);
try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  const seed = [
    ev("p1", 1, "plain", { type: "idea_captured", title: "No workspace" }),
    ev("l1", 1, "live", { type: "idea_captured", title: "Live terminal" }),
    ev("l2", 2, "live", { type: "spec_approved", spec_ref: "openspec/changes/live", size: "s" }),
    ev("l3", 3, "live", { type: "task_ready" }),
  ];
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: seed.map((row) => JSON.stringify(row)).join("\n") + "\n",
  });
  if (!imported.ok) fail(await imported.text());
  const started = await fetch(`http://127.0.0.1:${apiPort}/v1/cards/live/start`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      agent_id: "claude-code",
      project_id: "jarvis",
      org_id: "amaris",
      repo_id: "R",
      repo_path: repo,
      slug: "live",
      base_commit: base,
    }),
  });
  if (started.status !== 201) fail(`start ${started.status} ${await started.text()}`);
  await waitForOk("http://127.0.0.1:4173/");
  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto(
    `http://127.0.0.1:4173/board?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.locator('[data-card-id="plain"]').click();
  await page.waitForSelector('[data-empty="terminal"]');
  await page.locator('[data-tab="diff"]').click();
  const empty = await page.locator('[data-empty="diff"]').textContent();
  if (empty !== "no workspace yet") fail(`diff empty state ${empty}`);
  await page.locator('[data-card-id="live"]').click();
  await page.locator('[data-tab="terminal"]').click();
  await page.waitForSelector(".xterm-helper-textarea");
  await page.locator(".xterm").click();
  await page.keyboard.type("hi");
  await page.waitForFunction(() => (document.querySelector(".xterm-rows")?.textContent ?? "").includes("hi"));
  await page.keyboard.type("write");
  await page.keyboard.press("Enter");
  await page.locator('[data-tab="diff"]').click();
  await page.waitForFunction(
    () => (document.querySelector("[data-diff]")?.textContent ?? "").includes("agent-wrote.txt"),
    null,
    { timeout: 5000 },
  );
  const diff = await page.locator("[data-diff]").textContent();
  if (!diff?.includes("from the agent")) fail(`diff ${diff}`);
  await page.locator('[data-tab="timeline"]').click();
  const timeline = await page.locator("[data-timeline]").textContent();
  if (!timeline?.includes("idea_captured")) fail(`timeline ${timeline}`);
  await browser.close();
  console.log("inspector echoes terminal input and shows the agent file in the diff");
} finally {
  daemon.kill();
  web.kill();
}
