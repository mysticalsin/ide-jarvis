/**
 * Quiet-sky empty states for the board and the control room.
 * Each PASS line is an acceptance criterion.
 */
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
  throw new Error(message);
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

const branding = path.join(repoRoot, "scripts/check-no-t3-branding.sh");
execFileSync("bash", [branding], { stdio: "inherit" });

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-empty-"));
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
const apiPort = await freePort();
const webPort = await freePort();
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", data], {
  env: { ...process.env, JARVIS_CLAUDE_BIN: claude },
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

const upstreamName = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk(`http://127.0.0.1:${webPort}/board?project=quiet`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${webPort}/board?project=quiet`);
  await page.waitForSelector('[data-empty-sky="board"]');

  const boardSky = page.locator('[data-empty-sky="board"]');
  if ((await boardSky.count()) !== 1) fail("empty board should show one quiet sky");
  const boardTitle = (await boardSky.locator("h3").innerText()).trim();
  const boardBody = (await boardSky.locator(".empty-copy").innerText()).trim();
  if (boardTitle !== "The board is a quiet sky") fail(`board empty title ${boardTitle}`);
  if (
    boardBody !==
    "No cards are in any lane. Capture an idea with New idea or the N key. Empty lanes stay folded until a card arrives."
  ) {
    fail(`board empty copy ${boardBody}`);
  }
  if ((await boardSky.getAttribute("data-motion")) !== "still") fail("empty sky should stay still");
  const drawing = await boardSky.locator('[data-illustration="quiet-sky"]').evaluate((node) => {
    const style = getComputedStyle(node);
    const stars = [...node.querySelectorAll("[data-sky-stars] circle")].map((circle) => circle.getAttribute("fill"));
    const arm = [...node.querySelectorAll("[data-sky-arm] circle")].map((circle) => circle.getAttribute("fill"));
    return {
      stars,
      arm,
      core: node.querySelector("[data-sky-core]")?.getAttribute("fill") ?? "",
      disk: node.querySelector("[data-sky-disk]")?.getAttribute("stroke") ?? "",
      animation: style.animationName,
      animateTags: node.querySelectorAll("animate, animateTransform, animateMotion").length,
    };
  });
  if (drawing.stars.length < 6 || drawing.stars.some((fill) => fill !== "var(--star)")) {
    fail(`quiet-sky stars ${JSON.stringify(drawing.stars)}`);
  }
  if (drawing.arm.length < 8 || drawing.arm.some((fill) => fill !== "var(--muted)")) {
    fail(`quiet-sky arm ${JSON.stringify(drawing.arm)}`);
  }
  if (drawing.core !== "var(--accent)" || drawing.disk !== "var(--line)") {
    fail(`quiet-sky tokens core=${drawing.core} disk=${drawing.disk}`);
  }
  if (drawing.animation !== "none" || drawing.animateTags !== 0) {
    fail(`quiet-sky motion animation=${drawing.animation} tags=${drawing.animateTags}`);
  }
  const lanes = await page.locator("[data-lane]").evaluateAll((nodes) =>
    nodes.map((node) => ({
      lane: node.getAttribute("data-lane"),
      collapsed: node.getAttribute("data-collapsed"),
    })),
  );
  if (lanes.length !== 12 || lanes.some((lane) => lane.collapsed !== "yes")) {
    fail(`empty lanes ${JSON.stringify(lanes)}`);
  }
  pass(
    "Empty board shows a still quiet-sky illustration and finished copy, and every lane stays collapsed",
  );

  await page.goto(`http://127.0.0.1:${webPort}/control-room?project=quiet`);
  await page.waitForSelector('[data-empty-sky="control-room"]');
  const room = page.locator('[data-empty-sky="control-room"]');
  const roomTitle = (await room.locator("h3").innerText()).trim();
  const roomBody = (await room.locator(".empty-copy").innerText()).trim();
  if (roomTitle !== "The wall has no terminals") fail(`control room title ${roomTitle}`);
  if (!roomBody.includes("jarvisd owns every session") || !roomBody.includes("does not invent a session")) {
    fail(`control room copy ${roomBody}`);
  }
  if ((await page.locator(".xterm").count()) !== 0) fail("empty control room rendered a terminal");
  if ((await page.locator("[data-terminal-wall] [data-tile]").count()) !== 0) {
    fail("empty control room rendered a terminal tile");
  }
  if ((await page.locator("[data-terminal-wall]").count()) !== 1) {
    fail("control room should keep one terminal wall frame with no session");
  }
  const wallText = (await page.locator("[data-terminal-wall]").innerText()) ?? "";
  if (wallText.includes("MOCK")) fail("empty control room wall is marked MOCK");
  pass("Control room with no PTY shows the quiet-sky illustration and does not render a terminal");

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
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);

  await page.goto(`http://127.0.0.1:${webPort}/board?project=jarvis`);
  await page.waitForSelector('[data-card-id="plain"]');
  if ((await page.locator('[data-empty-sky="board"]').count()) !== 0) {
    fail("board quiet sky stayed up after cards arrived");
  }
  if ((await page.locator('[data-lane="dropped"]').getAttribute("data-collapsed")) !== "yes") {
    fail("empty lane should stay collapsed once the board has cards");
  }
  if ((await page.locator('[data-lane="ideas"]').getAttribute("data-collapsed")) !== "no") {
    fail("Ideas lane should stay open");
  }
  pass("A card on the board removes the quiet-sky illustration and leaves an empty lane collapsed");

  await page.goto(
    `http://127.0.0.1:${webPort}/control-room?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector('[data-empty-sky="control-room"]');
  if ((await page.locator(".xterm").count()) !== 0) fail("cards without a PTY rendered a terminal");
  pass("Control room stays on the quiet-sky illustration when cards exist but no PTY is attached");

  await page.goto(`http://127.0.0.1:${webPort}/board?project=jarvis`);
  await page.locator('[data-card-id="plain"]').click();
  await page.waitForSelector('[data-empty="terminal"]');
  const terminalLine = await page.locator('[data-empty="terminal"]').textContent();
  const terminalTitle = await page.locator('[data-empty-sky="terminal"] h3').innerText();
  if (terminalLine !== "no workspace yet") fail(`terminal empty line ${terminalLine}`);
  if (terminalTitle !== "This card has no terminal") fail(`terminal empty title ${terminalTitle}`);
  if ((await page.locator('[data-empty-sky="terminal"] [data-illustration="quiet-sky"]').count()) !== 1) {
    fail("terminal empty state has no illustration");
  }
  await page.locator('[data-tab="diff"]').click();
  const diffLine = await page.locator('[data-empty="diff"]').textContent();
  const diffTitle = await page.locator('[data-empty-sky="diff"] h3').innerText();
  if (diffLine !== "no workspace yet") fail(`diff empty line ${diffLine}`);
  if (diffTitle !== "This card has no diff") fail(`diff empty title ${diffTitle}`);
  if ((await page.locator('[data-empty-sky="diff"] [data-illustration="quiet-sky"]').count()) !== 1) {
    fail("diff empty state has no illustration");
  }
  pass('Terminal and Diff empty states keep the line "no workspace yet" and show the quiet-sky illustration');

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
  const startedBody = await started.text();
  if (started.status !== 201) fail(`start ${started.status} ${startedBody}`);
  const startedJson = JSON.parse(startedBody);
  await page.goto(
    `http://127.0.0.1:${webPort}/control-room?project=jarvis&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector(`[data-terminal="${startedJson.terminal_id}"]`);
  if ((await page.locator('[data-empty-sky="control-room"]').count()) !== 0) {
    fail("control room quiet sky stayed up after a PTY attached");
  }
  if ((await page.locator(".xterm").count()) < 1) fail("control room did not attach the live terminal");
  const session = await page.locator('[data-session="live"]').count();
  if (session !== 1) fail(`live session count ${session}`);
  pass("Control room attaches the card PTY and hides the quiet-sky illustration");

  const branded = (await page.locator("body").innerText()) ?? "";
  if (upstreamName.some((name) => branded.includes(name))) fail("upstream editor branding in the control room");
  await page.goto(`http://127.0.0.1:${webPort}/board?project=quiet`);
  await page.waitForSelector('[data-empty-sky="board"]');
  const boardBranded = (await page.locator("body").innerText()) ?? "";
  if (upstreamName.some((name) => boardBranded.includes(name))) fail("upstream editor branding on the empty board");
  pass("Empty states and distributed surfaces contain no upstream editor branding");

  await browser.close();
} catch (error) {
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exitCode = 1;
} finally {
  daemon.kill();
  web.kill();
}
if (process.exitCode) process.exit(process.exitCode);
