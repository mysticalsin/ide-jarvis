// Command palette and hotkey hub.
// Each PASS line names one acceptance criterion. This script does not decide a story verdict.
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const catalog = JSON.parse(readFileSync(path.join(webRoot, "src/palette/commands.json"), "utf8"));
const commandIds = catalog.commands.map((command) => command.id);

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

async function waitForOk(url) {
  const started = Date.now();
  for (;;) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // The server is still starting.
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

const port = await freePort();
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(port), "--strictPort"], {
  cwd: webRoot,
  stdio: ["ignore", "pipe", "pipe"],
});
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

try {
  await waitForOk(`http://127.0.0.1:${port}/`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.addInitScript(() => {
    const calls = [];
    const original = window.fetch.bind(window);
    window.fetch = (input, init) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
      calls.push(url);
      window.__jarvisFetches = calls;
      return original(input, init);
    };
    window.__jarvisFetches = calls;
  });
  await page.goto(`http://127.0.0.1:${port}/benchmark`);
  await page.locator("h1").click();

  await page.keyboard.press("Control+k");
  await page.waitForSelector("[data-command-palette]");
  const listed = await page.$$eval("[data-palette-list] [data-command-id]", (nodes) =>
    nodes.map((node) => node.getAttribute("data-command-id")),
  );
  if (listed.join() !== commandIds.join()) fail(`palette ids ${listed.join()} != catalog`);
  pass("Ctrl+K opens the command palette listing every shared command");

  await page.locator("[data-palette-query]").fill("zzzz-no-command");
  await page.waitForSelector(".palette-empty");
  await page.locator("[data-palette-query]").fill("memory");
  const memoryRows = await page.$$eval("[data-palette-list] [data-command-id]", (nodes) =>
    nodes.map((node) => ({
      id: node.getAttribute("data-command-id"),
      mock: node.querySelector("[data-mock]")?.textContent ?? "",
    })),
  );
  if (memoryRows.length !== 1 || memoryRows[0].id !== "mode.memory" || !memoryRows[0].mock.includes("MOCK")) {
    fail(`filter memory ${JSON.stringify(memoryRows)}`);
  }
  pass("typing filters the palette to matching commands");

  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-command-palette]", { state: "detached" });
  pass("Escape closes the palette");

  await page.keyboard.press("Control+5");
  await page.waitForSelector("[data-palette-result='MOCK']");
  const mockText = await page.locator("[data-palette-result='MOCK']").innerText();
  if (!mockText.includes("MOCK") || new URL(page.url()).pathname !== "/benchmark") {
    fail(`memory hotkey navigated or hid MOCK: ${page.url()} ${mockText}`);
  }
  pass("MOCK commands show MOCK and do not navigate");
  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-command-palette]", { state: "detached" });

  await page.keyboard.press("Control+k");
  await page.locator("[data-palette-query]").fill("deploy");
  await page.keyboard.press("Enter");
  await page.waitForSelector("[data-palette-confirm='deploy.start']");
  if (await page.locator("[data-palette-result]").count()) fail("deploy ran before confirmation");
  const confirmText = await page.locator("[data-palette-confirm]").innerText();
  if (!/confirm/i.test(confirmText) || /accepted|success|deployed/i.test(confirmText)) {
    fail(`confirm copy ${confirmText}`);
  }
  pass("a one-way door asks for confirmation before it runs");
  await page.evaluate(() => {
    window.__jarvisFetches = [];
  });
  await page.locator("[data-palette-confirm-yes]").click();
  await page.waitForSelector("[data-palette-result='MOCK']");
  const afterDeploy = await page.locator("[data-palette-result='MOCK']").innerText();
  const fetches = await page.evaluate(() => window.__jarvisFetches ?? []);
  if (!afterDeploy.includes("MOCK") || fetches.some((url) => String(url).includes("/v1/"))) {
    fail(`deploy confirm ${afterDeploy} fetches ${fetches.join(",")}`);
  }
  if (new URL(page.url()).pathname !== "/benchmark") fail(`deploy navigated to ${page.url()}`);
  pass("confirming a MOCK one-way door does not report success and does not call the daemon");
  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-command-palette]", { state: "detached" });

  await page.keyboard.press("Control+k");
  await page.locator("[data-palette-query]").fill("approve merge");
  await page.keyboard.press("Enter");
  await page.waitForSelector("[data-palette-confirm='merge.approve']");
  await page.evaluate(() => {
    window.__jarvisFetches = [];
  });
  await page.locator("[data-palette-confirm-yes]").click();
  await page.waitForSelector("[data-palette-result='need-card']");
  const needCard = await page.locator("[data-palette-result='need-card']").innerText();
  const fetchesAfterMerge = await page.evaluate(() => window.__jarvisFetches ?? []);
  if (!needCard.includes("select a card on the board") || fetchesAfterMerge.some((url) => String(url).includes("/v1/"))) {
    fail(`merge without a card ${needCard} fetches ${fetchesAfterMerge.join(",")}`);
  }
  pass("confirming merge without a selected card does not call the daemon");
  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-command-palette]", { state: "detached" });

  await page.keyboard.press("Control+/");
  await page.waitForSelector("[data-hotkey-hub]");
  const hub = await page.$$eval("[data-hotkey-hub] [data-command-id]", (nodes) =>
    nodes.map((node) => ({
      id: node.getAttribute("data-command-id"),
      shortcut: node.getAttribute("data-shortcut"),
      mode: node.getAttribute("data-mode-index"),
    })),
  );
  if (hub.map((row) => row.id).join() !== commandIds.join()) fail("hotkey hub is not the full catalog");
  const modes = hub.filter((row) => row.mode);
  if (modes.length !== 8) fail(`expected 8 modes, saw ${modes.length}`);
  modes.forEach((row, offset) => {
    const index = offset + 1;
    if (row.mode !== String(index) || row.shortcut !== `Mod+${index}`) {
      fail(`mode ${index} is ${row.mode} ${row.shortcut}`);
    }
  });
  const voice = await page.locator("[data-voice-status]").getAttribute("data-voice-status");
  if (voice !== "not-connected") fail(`voice status ${voice}`);
  pass("the hotkey hub lists every command and eight mode shortcuts Mod+1 through Mod+8");
  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-hotkey-hub]", { state: "detached" });

  await page.keyboard.press("Control+k");
  await page.locator("[data-palette-query]").fill("open");
  await page.keyboard.press("ArrowDown");
  await page.waitForFunction(
    () =>
      document.querySelector("[data-palette-list] [aria-selected='true']")?.getAttribute("data-command-id") ===
      "mode.board",
  );
  const highlighted = await page.locator("[data-palette-list] [aria-selected='true']").getAttribute("data-command-id");
  if (highlighted !== "mode.board") fail(`arrow highlight ${highlighted}`);
  await page.keyboard.press("Enter");
  await page.waitForURL(/\/board/);
  if (!page.url().includes("/board")) fail(`enter did not open the board: ${page.url()}`);
  pass("arrow keys and Enter run the highlighted command");

  await page.goto(`http://127.0.0.1:${port}/benchmark`);
  await page.locator("h1").click();
  await page.keyboard.press("Control+k");
  await page.locator("[data-palette-query]").fill("new idea");
  await page.keyboard.press("Enter");
  await page.waitForSelector("[data-new-idea]");
  if (!page.url().includes("/board")) fail(`new idea stayed on ${page.url()}`);
  pass("New idea from the palette opens the idea form");

  await page.goto(`http://127.0.0.1:${port}/benchmark`);
  await page.locator("h1").click();
  await page.keyboard.press("Control+2");
  await page.waitForURL(/\/board/);
  pass("Ctrl+2 opens the Board mode");

  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
