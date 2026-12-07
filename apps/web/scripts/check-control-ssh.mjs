/**
 * E7 SSH, process, port, and scrollback panels on the Control Room page.
 * The terminal wall stays. SSH attach is MOCK. Process RSS is a live /proc measurement.
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, mkdirSync, realpathSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const webPort = 4176;

const criteria = {
  ssh: "FR-6.5 SSH hosts and workspace VMs are registered together and live attach is MOCK",
  process: "FR-6.4 process inspector shows measured command, RSS, and cwd for a process inside the workspace",
  ports: "FR-6.7 two sessions on the same port conflict on both and suggest the next free port",
  scroll: "FR-6.6 searchable scrollback is retained and the page shows the 7 day default",
  shell: "FR-6.8 an agent shell outside the card workspace is refused and an inside placement is not spawned",
  wall: "The terminal wall stays on the Control Room page while SSH attach is MOCK",
};

function fail(criterion, detail) {
  console.error(`FAIL: ${criterion}`);
  console.error(detail);
  process.exitCode = 1;
  throw new Error(criterion);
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

function run(command, args, cwd) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd });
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
    if (Date.now() - started > 20_000) fail(criteria.wall, `timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-control-room-"));
const data = path.join(root, "data");
const workspace = realpathSync(root);
const inside = path.join(workspace, "sub");
mkdirSync(inside);

await run("cargo", ["build", "-q", "-p", "jarvisd"], repoRoot);
try {
  execFileSync("fuser", ["-k", `${webPort}/tcp`], { stdio: "ignore" });
} catch {
  // free
}
await new Promise((resolve) => setTimeout(resolve, 200));

const apiPort = await freePort();
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", data], {
  stdio: "ignore",
});
const sleep = spawn("sleep", ["30"], { cwd: workspace, stdio: "ignore" });
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
  { cwd: webRoot, env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` }, stdio: "ignore" },
);

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk(`http://127.0.0.1:${webPort}/`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${webPort}/control-room?daemon=${encodeURIComponent(`http://127.0.0.1:${apiPort}`)}`);
  await page.waitForSelector("[data-retention-days='7']");
  const transport = await page.locator("[data-ssh-transport]").getAttribute("data-ssh-transport");
  if (transport !== "MOCK") fail(criteria.ssh, `ssh transport ${transport}`);
  if ((await page.locator("[data-terminal-wall]").count()) !== 1) fail(criteria.wall, "terminal wall missing");

  await page.fill("[data-shell-workspace]", workspace);
  await page.fill("[data-shell-cwd]", "/tmp");
  await page.click("[data-place-shell]");
  await page.waitForSelector("[data-shell-result]");
  const refusedShell = await page.locator("[data-shell-result]").textContent();
  if (!refusedShell?.includes("agent shells run only inside the card workspace")) {
    fail(criteria.shell, refusedShell ?? "");
  }
  await page.fill("[data-shell-cwd]", inside);
  await page.click("[data-place-shell]");
  await page.waitForFunction(
    () => document.querySelector("[data-shell-result]")?.getAttribute("data-spawned") === "false",
  );
  pass(criteria.shell);

  await page.fill("[data-host-name]", "shell.example");
  await page.selectOption("[data-host-kind]", "ssh");
  await page.click("[data-register-host]");
  await page.waitForSelector("[data-kind='ssh']");
  await page.fill("[data-host-label]", "card vm");
  await page.fill("[data-host-name]", "vm.example");
  await page.selectOption("[data-host-kind]", "workspace_vm");
  await page.click("[data-register-host]");
  await page.waitForSelector("[data-kind='workspace_vm']");
  const sshId = await page.locator("[data-kind='ssh']").getAttribute("data-host-id");
  await page.click(`[data-attach='${sshId}']`);
  await page.waitForSelector("[data-attach-status='501']");
  const attached = await page.locator("[data-attach-result]").textContent();
  if (!attached?.includes("MOCK") || !attached.includes("not connected")) fail(criteria.ssh, attached ?? "");
  if ((await page.locator("[data-attach-result]").getAttribute("data-spawned")) !== "false") {
    fail(criteria.ssh, "attach reported a spawned session");
  }
  await page.fill("[data-host-label]", "loopback");
  await page.fill("[data-host-name]", "127.0.0.1");
  await page.selectOption("[data-host-kind]", "ssh");
  await page.click("[data-register-host]");
  await page.waitForSelector("li[data-host-id]:has-text('127.0.0.1')");
  const localId = await page.locator("li[data-host-id]", { hasText: "127.0.0.1" }).getAttribute("data-host-id");
  await page.click(`[data-attach='${localId}']`);
  await page.waitForSelector("[data-attach-status='403']");
  const localAttach = await page.locator("[data-attach-result]").textContent();
  if (!localAttach?.includes("agent shells run only inside the card workspace")) {
    fail(criteria.ssh, localAttach ?? "");
  }
  if ((await page.locator("[data-attach-result] .mock-badge").count()) !== 0) {
    fail(criteria.ssh, "a refused host attach was labeled as a mock session");
  }
  pass(criteria.ssh);

  await page.fill("[data-claim-session]", "lane-a");
  await page.fill("[data-claim-port]", "4000");
  await page.click("[data-claim]");
  await page.fill("[data-claim-session]", "lane-b");
  await page.click("[data-claim]");
  await page.waitForSelector("[data-port='4000']");
  const conflictText = await page.locator("[data-port='4000']").textContent();
  if (!conflictText?.includes("lane-a") || !conflictText.includes("lane-b")) fail(criteria.ports, conflictText ?? "");
  if ((await page.locator("[data-port='4000']").getAttribute("data-suggested")) !== "4001") {
    fail(criteria.ports, conflictText ?? "");
  }
  pass(criteria.ports);

  await page.fill("[data-scroll-text]", "alpha-marker token");
  await page.fill("[data-scroll-query]", "alpha-marker");
  await page.click("[data-retain]");
  await page.waitForFunction(
    () => (document.querySelector("[data-scrollback]")?.textContent ?? "").includes("alpha-marker token"),
  );
  const days = await page.locator("[data-retention-days]").getAttribute("data-retention-days");
  if (days !== "7") fail(criteria.scroll, `retention days ${days}`);
  pass(criteria.scroll);

  await page.fill("[data-pid]", String(sleep.pid));
  await page.fill("[data-inspect-workspace]", workspace);
  await page.click("[data-measure]");
  await page.waitForSelector("[data-command]");
  const command = await page.locator("[data-command]").textContent();
  const rss = Number(await page.locator("[data-rss]").textContent());
  const exited = await page.locator("[data-exited]").textContent();
  if (!command?.includes("sleep") || !(rss > 0) || exited !== "false") {
    fail(criteria.process, `command=${command} rss=${rss} exited=${exited}`);
  }
  pass(criteria.process);

  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await page.waitForSelector("[data-retention-days='7']");
  await page.waitForSelector("[data-port='4000']");
  await page.waitForSelector("[data-kind='workspace_vm']");
  if ((await page.locator("[data-terminal-wall]").count()) !== 1) fail(criteria.wall, "terminal wall missing after reload");
  await page.fill("[data-scroll-query]", "alpha-marker");
  await page.click("[data-search]");
  await page.waitForFunction(
    () => (document.querySelector("[data-scrollback]")?.textContent ?? "").includes("alpha-marker token"),
  );
  pass(criteria.wall);
  await browser.close();
} finally {
  sleep.kill();
  daemon.kill();
  web.kill();
}
