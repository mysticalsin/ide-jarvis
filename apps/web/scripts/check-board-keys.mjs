import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const eventsPath = path.join(repoRoot, "examples/events.jsonl");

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

const unit = spawnSync(
  process.execPath,
  ["--experimental-strip-types", "src/board/keys.test.ts"],
  { cwd: webRoot, encoding: "utf8" },
);
if (unit.stdout) process.stdout.write(unit.stdout);
if (unit.status !== 0) {
  if (unit.stderr) process.stderr.write(unit.stderr);
  fail(unit.error ? unit.error.message : "board key unit checks failed");
}
pass("AC-keys unit checks name each acceptance criterion");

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

const events = readFileSync(eventsPath, "utf8");
const built = spawnSync("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, encoding: "utf8" });
if (built.status !== 0) {
  if (built.stderr) process.stderr.write(built.stderr);
  fail("jarvisd build failed");
}
const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-board-keys-"));
const daemon = spawn(
  path.join(repoRoot, "target/debug/jarvisd"),
  ["--port", String(apiPort), "--data-dir", dataDir],
  {
    cwd: repoRoot,
    env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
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
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: events,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  await waitForOk(`http://127.0.0.1:${webPort}/board`);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${webPort}/board?project=jarvis`);
  await page.waitForSelector("[data-board-keys]");
  await page.waitForSelector("[data-card-id]");

  const stops = await page
    .locator('[data-card-id][tabindex="0"], [data-lane-focus][tabindex="0"]')
    .count();
  if (stops !== 1) fail(`AC-focus-roving expected one tab stop, got ${stops}`);
  pass("AC-focus-roving keeps one card in the tab sequence");

  await page.locator("h1").click();
  await page.keyboard.press("ArrowDown");
  await page.waitForFunction(
    () => document.activeElement?.getAttribute("data-kb-focus") === "yes" &&
      document.activeElement?.hasAttribute("data-card-id"),
  );
  const firstId = await page.evaluate(() => document.activeElement?.getAttribute("data-card-id"));
  const firstLane = await page.evaluate(() => document.activeElement?.closest("[data-lane]")?.getAttribute("data-lane"));
  if (!firstId || !firstLane) fail("AC-keys-arrows did not focus a card");

  await page.keyboard.press("ArrowRight");
  await page.waitForFunction(
    (lane) => {
      const active = document.activeElement;
      const next = active?.closest("[data-lane]")?.getAttribute("data-lane");
      return active?.getAttribute("data-kb-focus") === "yes" && next && next !== lane;
    },
    firstLane,
  );
  pass("AC-keys-arrows move focus across cards and lanes");

  const pair = await page.evaluate(() => {
    for (const lane of document.querySelectorAll("[data-lane]")) {
      const ids = [...lane.querySelectorAll("[data-card-id]")].map((node) => node.getAttribute("data-card-id"));
      if (ids.length >= 2 && ids[0] && ids[1]) return [ids[0], ids[1]];
    }
    return null;
  });
  if (!pair) fail("AC-keys-hjkl needs a lane with two cards");
  await page.locator(`[data-card-id="${pair[0]}"]`).focus();
  await page.keyboard.press("j");
  await page.waitForFunction(
    (id) => document.activeElement?.getAttribute("data-card-id") === id,
    pair[1],
  );
  await page.keyboard.press("k");
  await page.waitForFunction(
    (id) => document.activeElement?.getAttribute("data-card-id") === id,
    pair[0],
  );
  pass("AC-keys-hjkl move focus inside a lane");

  let sawEmpty = false;
  for (let step = 0; step < 14; step += 1) {
    await page.keyboard.press("ArrowRight");
    sawEmpty = await page.evaluate(
      () =>
        document.activeElement?.getAttribute("data-kb-focus") === "yes" &&
        document.activeElement?.hasAttribute("data-lane-focus") &&
        document.activeElement?.closest("[data-lane]")?.getAttribute("data-collapsed") === "yes",
    );
    if (sawEmpty) break;
  }
  if (!sawEmpty) fail("AC-keys-empty-lane did not focus an empty lane header");
  pass("AC-keys-empty-lane focuses the lane header");

  await page.locator(`[data-card-id="${pair[0]}"]`).focus();
  await page.keyboard.press("Enter");
  await page.waitForSelector(`[data-inspector="${pair[0]}"]`);
  await page.waitForFunction(() => document.activeElement?.hasAttribute("data-inspector-close"));
  const announced = (await page.locator("[data-focus-announcement]").innerText()).trim();
  const title = await page.locator(`[data-card-id="${pair[0]}"] [data-title]`).getAttribute("data-title");
  if (!title || !announced.includes(title)) fail(`AC-focus-announcement ${announced}`);
  pass("AC-keys-enter opens the inspector and moves focus into it");

  await page.locator('[data-tab="terminal"]').focus();
  await page.keyboard.press("ArrowRight");
  await page.waitForFunction(() => {
    const diff = document.querySelector('[data-tab="diff"]');
    return diff?.getAttribute("aria-selected") === "true" && document.activeElement === diff;
  });
  const still = await page.locator('[data-kb-focus="yes"]').getAttribute("data-card-id");
  if (still !== pair[0]) fail(`AC-keys-inspector-tabs moved the board to ${still}`);
  pass("AC-keys-inspector-tabs move Terminal, Diff, and Timeline");

  await page.locator("[data-inspector-close]").focus();
  await page.keyboard.press("Escape");
  await page.waitForFunction(
    (id) =>
      !document.querySelector("[data-inspector]") &&
      document.activeElement?.getAttribute("data-card-id") === id,
    pair[0],
  );
  pass("AC-keys-escape closes the inspector and returns focus to the card");

  await page.keyboard.press("n");
  await page.waitForFunction(() => document.activeElement?.matches("[data-idea-title]"));
  const focusedBefore = await page.locator('[data-kb-focus="yes"]').getAttribute("data-card-id");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("a");
  const focusedAfter = await page.locator('[data-kb-focus="yes"]').getAttribute("data-card-id");
  const auditWhileTyping = await page.locator('[data-audit="open"]').count();
  const stillInField = await page.evaluate(() => document.activeElement?.matches("[data-idea-title]") ?? false);
  if (focusedBefore !== focusedAfter || auditWhileTyping !== 0 || !stillInField) {
    fail(`AC-keys-typing focus ${focusedBefore} -> ${focusedAfter} audit ${auditWhileTyping}`);
  }
  pass("AC-keys-typing ignores board shortcuts inside the idea field");

  await page.keyboard.press("Escape");
  await page.waitForFunction(
    (id) =>
      !document.querySelector("[data-new-idea]") &&
      document.activeElement?.getAttribute("data-card-id") === id,
    pair[0],
  );
  pass("AC-keys-escape closes the idea field and returns focus");

  await page.keyboard.press("n");
  await page.waitForFunction(() => document.activeElement?.matches("[data-idea-title]"));
  pass("AC-keys-new-idea focuses the new idea field");
  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-new-idea]", { state: "detached" });

  await page.locator("h1").click();
  await page.keyboard.press("a");
  await page.waitForSelector('[data-audit="open"]');
  await page.keyboard.press("a");
  await page.waitForSelector('[data-audit="open"]', { state: "detached" });
  pass("AC-keys-audit toggles the audit drawer");

  await page.keyboard.press("?");
  await page.waitForSelector("[data-shortcut-help]");
  const helpFocused = await page.evaluate(() => document.activeElement?.matches("[data-shortcut-help]") ?? false);
  const helpText = await page.locator("[data-shortcut-help]").innerText();
  const upstream = ["T3" + " Code", "t3" + "code"].filter((name) => helpText.includes(name));
  if (!helpFocused || !helpText.includes("New idea") || !helpText.includes("audit") || upstream.length > 0) {
    fail(`AC-keys-help focused=${helpFocused} text=${helpText}`);
  }
  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-shortcut-help]", { state: "detached" });
  pass("AC-keys-help opens the shortcut list and Escape closes it");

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
