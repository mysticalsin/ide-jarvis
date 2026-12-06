import { execFileSync, spawn, spawnSync } from "node:child_process";
import net from "node:net";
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

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/palette/acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`command palette acceptance checks exited ${unit.status}`);
pass("command palette acceptance checks name each search criterion");

const branding = path.join(repoRoot, "scripts/check-no-t3-branding.sh");
execFileSync("bash", [branding], { stdio: "inherit" });
pass("distributed surfaces pass the branding grep");

const port = await freePort();
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
  { cwd: webRoot, stdio: ["ignore", "pipe", "pipe"] },
);
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

const home = `http://127.0.0.1:${port}/?palette=mock&project=jarvis`;

async function openWith(page, combo) {
  if ((await page.locator("[data-command-palette]").count()) !== 0) {
    await page.keyboard.press("Escape");
    await page.waitForSelector("[data-command-palette]", { state: "detached" });
  }
  await page.locator("h1").click();
  await page.keyboard.press(combo);
  await page.waitForSelector("[data-command-palette]", { timeout: 3_000 });
  await page.waitForFunction(() => document.activeElement?.matches("[data-palette-input]"));
}

try {
  await waitForOk(home);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(home);
  await page.waitForSelector("[data-app-shell]");
  await page.waitForSelector('[data-palette-status="ready"]');
  await page.waitForSelector("[data-palette-open]");

  const launch = await page.locator("[data-palette-open]").innerText();
  if (!launch.toLowerCase().includes("search") || !launch.toLowerCase().includes("k")) {
    fail(`search control names the shortcut (got ${launch})`);
  }
  pass("search control shows the keyboard shortcut");

  await openWith(page, "Control+KeyK");
  const banner = await page.locator("[data-palette-banner]").innerText();
  const mockGroups = await page.locator("[data-palette-status]").getAttribute("data-palette-mock");
  if (!banner.includes("MOCK") || mockGroups !== "card agent file") {
    fail(`palette shows MOCK cards, agents, and files (banner ${banner}, groups ${mockGroups})`);
  }
  pass("palette shows MOCK cards, agents, and files");

  const input = page.locator("[data-palette-input]");
  if (!(await input.evaluate((node) => node === document.activeElement))) {
    fail("Ctrl+K focuses the search field");
  }
  pass("Ctrl+K opens the command palette");

  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-command-palette]", { state: "detached" });
  pass("Escape closes the command palette");

  await openWith(page, "Meta+KeyK");
  if ((await page.locator("[data-command-palette]").count()) !== 1) {
    fail("Cmd+K opens the command palette");
  }
  pass("Cmd+K opens the command palette");
  await page.keyboard.press("Escape");
  await page.waitForSelector("[data-command-palette]", { state: "detached" });

  await page.locator("[data-palette-open]").click();
  await page.waitForSelector("[data-command-palette]");
  pass("Search opens the command palette");

  await input.fill("inspector");
  await page.waitForFunction(() => {
    const ids = [...document.querySelectorAll("[data-palette-id]")].map((node) => node.getAttribute("data-palette-id"));
    return ids.includes("mock-card-inspector") && ids.every((id) => id === "mock-card-inspector");
  });
  pass("typing filters cards");

  await input.fill("mock-codex");
  const agentKind = await page.locator('[data-palette-id="mock-codex"]').getAttribute("data-palette-kind");
  const agentSelected = await page.locator('[data-palette-id="mock-codex"]').getAttribute("aria-selected");
  if (agentKind !== "agent" || agentSelected !== "true") {
    fail(`typing filters agents (kind ${agentKind}, selected ${agentSelected})`);
  }
  pass("typing filters agents");

  await input.fill("BoardPage");
  const fileKind = await page.locator('[data-palette-kind="file"]').first().getAttribute("data-palette-kind");
  const fileSource = await page.locator('[data-palette-kind="file"]').first().getAttribute("data-palette-source");
  const fileDetail = await page.locator('[data-palette-kind="file"] .palette-detail').first().innerText();
  if (fileKind !== "file" || fileSource !== "mock" || !fileDetail.includes("BoardPage.tsx")) {
    fail(`typing filters files (${fileKind}, ${fileSource}, ${fileDetail})`);
  }
  pass("typing filters files");

  await page.keyboard.press("Enter");
  await page.waitForSelector("[data-palette-reveal]");
  const reveal = await page.locator("[data-palette-reveal]").innerText();
  const revealKind = await page.locator("[data-palette-reveal]").getAttribute("data-palette-reveal-kind");
  if (revealKind !== "file" || !reveal.includes("MOCK") || !reveal.includes("BoardPage.tsx")) {
    fail(`Enter on a file reveals the MOCK path (${revealKind}, ${reveal})`);
  }
  if (!page.url().includes("palette=mock") || page.url().includes("/board")) {
    fail(`Enter on a file stays on the page (${page.url()})`);
  }
  pass("Enter on a file reveals the MOCK path and does not open it");

  await input.fill("zzz-no-match");
  await page.waitForSelector("[data-palette-empty]");
  const empty = await page.locator("[data-palette-empty]").innerText();
  if (!empty.toLowerCase().includes("no cards")) {
    fail(`empty query state (${empty})`);
  }
  pass("a query with no match shows an empty state");

  await input.fill("");
  await page.waitForSelector('[data-palette-id="mock-card-board"]');
  const first = await page.locator('[aria-selected="true"]').getAttribute("data-palette-id");
  if (first !== "mock-card-board") fail(`first result is the first card (${first})`);
  await page.keyboard.press("ArrowDown");
  const second = await page.locator('[aria-selected="true"]').getAttribute("data-palette-id");
  if (second !== "mock-card-inspector") fail(`arrow keys move the highlight (${second})`);
  await page.keyboard.press("Enter");
  await page.waitForURL((url) => url.pathname === "/board" && url.searchParams.get("card") === "mock-card-inspector");
  pass("arrow keys move the highlight and Enter opens the card on the board");

  await page.goto(home);
  await page.waitForSelector('[data-palette-status="ready"]');
  await openWith(page, "Control+KeyK");
  await input.fill("mock-codex");
  await page.locator('[data-palette-id="mock-codex"]').click();
  await page.waitForURL((url) => url.pathname === "/board" && url.searchParams.get("agent") === "mock-codex");
  pass("choosing an agent opens the board for that agent");

  await page.goto(home);
  await page.waitForSelector('[data-palette-status="ready"]');
  await page.locator("[data-palette-open]").click();
  await input.fill("registry");
  await page.locator('[data-palette-id="go-registry"]').click();
  await page.waitForURL((url) => url.pathname === "/registry");
  pass("choosing a command navigates to that mode");

  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
