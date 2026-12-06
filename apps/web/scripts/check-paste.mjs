/**
 * Clipboard paste into the board and a spec.
 * Each PASS line is one acceptance criterion. A line is printed only after the check holds.
 */
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const CRITERIA = {
  idea: "Pasting text on the board creates idea_captured whose title is the first line of the clipboard",
  spec: "Pasting a spec document writes it under specs/ or openspec/changes/ and emits spec_approved",
  missing:
    "Given a pasted spec path that does not exist, the UI shows spec file not found and no event is emitted",
  escape: "A pasted spec path outside the allowed prefixes or containing .. is rejected",
  onto: "Pasting a spec onto an existing idea approves that card and does not capture a second idea",
  field: "Pasting a single line into the idea title field does not capture a second card",
  mock: "The paste surface is a real command, so it is not labeled MOCK",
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

const root = mkdtempSync(path.join(os.tmpdir(), "jarvis-paste-"));
const repo = path.join(root, "repo");
mkdirSync(path.join(repo, "openspec/changes"), { recursive: true });
const shipPath = path.join(repo, "openspec/changes/ship.md");
const shipBody = "# ship\n\ntouched-paths:\n- src/a.rs\n";
writeFileSync(shipPath, shipBody);

const apiPort = await freePort();
const dataDir = path.join(root, "data");
await new Promise((resolve, reject) => {
  const child = spawn("cargo", ["build", "-p", "jarvisd"], { cwd: repoRoot, stdio: "inherit" });
  child.on("error", reject);
  child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`cargo ${code}`))));
});
try {
  spawnSync("fuser", ["-k", "4173/tcp"], { stdio: "ignore" });
} catch {
  // Nothing was listening.
}
await new Promise((resolve) => setTimeout(resolve, 200));

const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  stdio: "ignore",
});
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", "4173", "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: "ignore",
});

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // still starting
    }
    if (Date.now() - started > 20_000) throw new Error(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 80));
  }
}

async function pasteText(page, selector, text) {
  await page.locator(selector).focus();
  await page.evaluate(async (value) => {
    await navigator.clipboard.writeText(value);
  }, text);
  await page.keyboard.press("Control+v");
}

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk("http://127.0.0.1:4173/board");
  const browser = await chromium.launch({ headless: true });
  const context = await browser.newContext();
  await context.grantPermissions(["clipboard-read", "clipboard-write"], {
    origin: "http://127.0.0.1:4173",
  });
  const page = await context.newPage();
  await page.setViewportSize({ width: 1440, height: 1100 });
  const params = new URLSearchParams({
    project: "paste",
    repo,
    stream: `ws://127.0.0.1:${apiPort}`,
  });
  await page.goto(`http://127.0.0.1:4173/board?${params}`);
  await page.locator("[data-paste-board]").waitFor();

  const zone = page.locator("[data-paste-board]");
  const zoneText = `${await zone.innerText()} ${await zone.getAttribute("aria-label")}`;
  if (!zoneText.includes("Paste an idea or spec")) fail(CRITERIA.mock, zoneText);
  if (zoneText.includes("MOCK")) fail(CRITERIA.mock, zoneText);
  pass(CRITERIA.mock);

  await pasteText(page, "[data-paste-board]", "Clipboard idea");
  await page.waitForSelector('[data-lane="ideas"] [data-title="Clipboard idea"]');
  const ideaEvents = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/paste/board`).then((response) =>
    response.json(),
  );
  const ideaCard = ideaEvents.lanes
    .find((lane) => lane.lane === "ideas")
    ?.cards.find((card) => card.id === "clipboard-idea");
  if (!ideaCard || ideaCard.title !== "Clipboard idea") {
    fail(CRITERIA.idea, JSON.stringify(ideaCard));
  }
  const ideaCount = await page.locator('[data-card-id="clipboard-idea"]').count();
  if (ideaCount !== 1) fail(CRITERIA.idea, `card count ${ideaCount}`);
  pass(CRITERIA.idea);

  const specText = "# Paste spec\nsize: L\n\ntouched-paths:\n- src/paste.rs\n\nThe board accepts a pasted spec.\n";
  await pasteText(page, "[data-paste-board]", specText);
  await page.waitForSelector('[data-lane="specced"] [data-pasted-spec="specs/paste-spec.md"]');
  const written = readFileSync(path.join(repo, "specs/paste-spec.md"), "utf8");
  if (!written.includes("The board accepts a pasted spec.")) fail(CRITERIA.spec, written);
  const note = await page.locator("[data-paste-note]").innerText();
  if (!note.includes("specs/paste-spec.md")) fail(CRITERIA.spec, note);
  pass(CRITERIA.spec);

  await pasteText(page, "[data-paste-board]", "specs/missing.md");
  await page.waitForSelector("[data-command-error]");
  const missingText = await page.locator("[data-command-error]").innerText();
  if (!missingText.includes("spec file not found")) fail(CRITERIA.missing, missingText);
  const missingCount = await page.locator('[data-card-id="missing"]').count();
  if (missingCount !== 0) fail(CRITERIA.missing, "missing spec emitted a card");
  pass(CRITERIA.missing);

  await pasteText(page, "[data-paste-board]", "../secret");
  await page.waitForFunction(
    () => document.querySelector("[data-command-error]")?.textContent?.includes("openspec/changes/") ?? false,
  );
  const escapeText = await page.locator("[data-command-error]").innerText();
  if (!escapeText.includes("spec path must be under openspec/changes/ or specs/")) {
    fail(CRITERIA.escape, escapeText);
  }
  if (await page.locator('[data-card-id="secret"]').count()) fail(CRITERIA.escape, "escape created a card");
  pass(CRITERIA.escape);

  await page.locator("h1").click();
  await page.keyboard.press("n");
  await page.locator("[data-idea-title]").click();
  await pasteText(page, "[data-idea-title]", "Typed only");
  const fieldValue = await page.locator("[data-idea-title]").inputValue();
  if (fieldValue !== "Typed only") fail(CRITERIA.field, fieldValue);
  if (await page.locator('[data-card-id="typed-only"]').count()) {
    fail(CRITERIA.field, "title paste captured a card");
  }
  pass(CRITERIA.field);
  await pasteText(page, "[data-paste-board]", "Hold for spec");
  await page.waitForSelector('[data-lane="ideas"] [data-card-id="hold-for-spec"]');
  const before = await page.locator("[data-card-id='hold-for-spec']").count();
  if (before !== 1) fail(CRITERIA.onto, `expected one card, saw ${before}`);
  await page.locator('[data-card-id="hold-for-spec"] [data-title]').click();
  await page.waitForSelector('[data-card-id="hold-for-spec"][data-selected="yes"]');
  const onto = "openspec/changes/ship.md\nsize: S\n";
  await page.evaluate(async (value) => {
    await navigator.clipboard.writeText(value);
  }, onto);
  await page.keyboard.press("Control+v");
  await page.waitForSelector('[data-lane="specced"] [data-card-id="hold-for-spec"]');
  await page.waitForSelector('[data-card-id="hold-for-spec"] [data-pasted-spec="openspec/changes/ship.md"]');
  const still = await page.locator("[data-card-id='hold-for-spec']").count();
  if (still !== 1) fail(CRITERIA.onto, `second idea captured, count ${still}`);
  const specOnCard = await page
    .locator('[data-card-id="hold-for-spec"] [data-pasted-spec]')
    .getAttribute("data-pasted-spec");
  if (specOnCard !== "openspec/changes/ship.md") fail(CRITERIA.onto, String(specOnCard));
  if (readFileSync(shipPath, "utf8") !== shipBody) fail(CRITERIA.onto, "reference paste rewrote the spec");
  pass(CRITERIA.onto);

  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
