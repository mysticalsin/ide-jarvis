import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const log = [
  '{"id":"v1","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"idea_captured","title":"PTY pool"}}',
  '{"id":"v2","seq":2,"ts_ms":2,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"spec_approved","spec_ref":"openspec/changes/pty-pool","size":"m"}}',
  '{"id":"v3","seq":3,"ts_ms":3,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"task_ready"}}',
  '{"id":"v4","seq":4,"ts_ms":4,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_started","family":"anthropic","workspace":{"kind":"worktree","path":"/wt/x"},"branch":"jarvis/x"}}',
  '{"id":"v5","seq":5,"ts_ms":5,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_needs_input","reason":"permission: run docker compose up"}}',
].join("\n");

const sentence =
  "Card PTY pool, agent devon-2, is asking: permission: run docker compose up.";

function fail(message) {
  console.error(message);
  process.exit(1);
}

async function laneOf(apiPort, cardId) {
  const board = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/voice/board`).then((response) =>
    response.json(),
  );
  for (const lane of board.lanes ?? []) {
    if ((lane.cards ?? []).some((card) => card.id === cardId)) return lane.lane;
  }
  return "";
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

await run("cargo", ["build", "-p", "jarvisd"]);
const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-voice-web-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  stdio: "ignore",
});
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
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/voice/import`, {
    method: "POST",
    body: `${log}\n`,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/board`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  await page.goto(
    `http://127.0.0.1:${webPort}/voice?project=voice&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector('[data-voice-board-card="pty-pool"]');
  await page.waitForSelector("[data-voice-channel]");
  if ((await page.locator("[data-voice-open]").getAttribute("aria-expanded")) !== "true") {
    await page.locator("[data-voice-open]").click();
  }
  await page.waitForFunction(
    (expected) => {
      const node = document.querySelector("[data-voice-transcript]");
      return (node?.textContent ?? "").includes(expected);
    },
    sentence,
    { timeout: 5000 },
  );

  const channel = page.locator("[data-voice-channel]");
  if ((await channel.getAttribute("data-voice-label")) !== "MOCK") fail("voice label is not MOCK");
  if ((await channel.getAttribute("data-voice-live")) !== "false") fail("voice channel reports a live session");
  if ((await channel.getAttribute("data-voice-hook")) !== "board") fail("announcement did not use the board hook");
  const mockText = (await channel.locator("[data-voice-mock]").innerText()) ?? "";
  if (mockText !== "MOCK") fail(`mock label ${mockText}`);
  const session = (await channel.locator("[data-voice-session]").innerText()) ?? "";
  if (!session.includes("No audio session")) fail(`session copy ${session}`);
  if ((await channel.locator("audio, video").count()) !== 0) fail("voice stub rendered an audio element");

  await page.locator("[data-voice-text]").fill("Jarvis, what needs me?");
  await page.locator("[data-voice-send]").click();
  await page.waitForFunction(
    () => document.querySelector("[data-voice-transcript]")?.textContent?.includes("Nothing needs you") === false
      && (document.querySelector("[data-voice-transcript]")?.textContent ?? "").includes("what needs me"),
  );
  if ((await channel.getAttribute("data-voice-executed")) !== "false") {
    fail("listing needs you claimed execution");
  }

  await page.locator("[data-voice-text]").fill("approve the docker request on PTY pool");
  await page.locator("[data-voice-send]").click();
  await page.waitForSelector("[data-voice-readback]");
  const readback = (await page.locator("[data-voice-readback]").innerText()) ?? "";
  if (!readback.startsWith("Approve ") || !readback.includes("pty-pool") || !readback.includes("docker compose up")) {
    fail(`readback ${readback}`);
  }
  if ((await channel.getAttribute("data-voice-hook")) !== "control") fail("approval did not use the control hook");
  if ((await channel.getAttribute("data-voice-executed")) !== "false") fail("approval executed");
  if ((await laneOf(apiPort, "pty-pool")) !== "needs_you") fail("card left Needs you before confirmation");

  await page.locator("[data-voice-confirm-yes]").click();
  await page.waitForFunction(
    () => (document.querySelector("[data-voice-transcript]")?.textContent ?? "").includes("The board was not changed."),
  );
  if ((await channel.getAttribute("data-voice-executed")) !== "false") fail("confirmed answer executed");
  if ((await laneOf(apiPort, "pty-pool")) !== "needs_you") fail("confirmed answer moved the card");

  await page.locator("[data-voice-text]").fill("merge pty-pool");
  await page.locator("[data-voice-send]").click();
  await page.waitForSelector("[data-voice-readback]");
  const mergeReadback = (await page.locator("[data-voice-readback]").innerText()) ?? "";
  if (!mergeReadback.startsWith("Merge ")) fail(`merge readback ${mergeReadback}`);
  await page.locator("[data-voice-confirm-yes]").click();
  await page.waitForFunction(
    () => (document.querySelector("[data-voice-transcript]")?.textContent ?? "").includes("recorded merge"),
  );
  if ((await channel.getAttribute("data-voice-executed")) !== "false") fail("merge executed");
  if ((await laneOf(apiPort, "pty-pool")) !== "needs_you") fail("merge moved the card");

  await page.locator("[data-voice-text]").fill("interrupt");
  await page.locator("[data-voice-send]").click();
  await page.waitForFunction(
    () => (document.querySelector("[data-voice-transcript]")?.textContent ?? "").includes("No audio session was open"),
  );

  const branded = (await page.locator("body").innerText()) ?? "";
  const upstreamName = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];
  if (upstreamName.some((name) => branded.includes(name))) fail("upstream editor branding in the voice panel");
  if (!branded.includes("MOCK")) fail("MOCK is not on screen");

  await browser.close();
  console.log("voice channel stub: board announcement, control readback, MOCK label, card stayed in Needs you");
} finally {
  daemon.kill();
  web.kill();
}
