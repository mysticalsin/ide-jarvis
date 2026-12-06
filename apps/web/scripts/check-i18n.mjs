// Acceptance: the web shell has an EN/PT catalog.
// Default chrome stays English. ?lang=pt renders Portuguese and sets the
// document language. The switch keeps the project query. A stored Portuguese
// locale survives a later navigation. An invalid lang query falls back to English.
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

const branding = path.join(repoRoot, "scripts/check-no-t3-branding.sh");
execFileSync("bash", [branding], { stdio: "inherit" });
pass("distributed surfaces pass the branding grep");

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/i18n/acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) {
  console.error(`i18n acceptance checks exited ${unit.status}`);
  process.exit(1);
}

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

try {
  await waitForOk(`http://127.0.0.1:${port}/`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const origin = `http://127.0.0.1:${port}`;

  await page.goto(`${origin}/board?project=jarvis`);
  await page.waitForSelector("[data-locale-switch]");
  const initial = await page.evaluate(() => ({
    lang: document.documentElement.lang,
    h1: document.querySelector("h1")?.textContent ?? "",
    project: document.querySelector("[data-project]")?.getAttribute("data-project"),
    homeLinks: document.querySelectorAll('[data-rail] a[href="/"]').length,
    current: document.querySelector("[data-locale-switch]")?.getAttribute("data-current"),
  }));
  const ptHref = await page.locator('[data-locale-switch] a[data-locale="pt"]').getAttribute("href");
  if (
    initial.lang !== "en" ||
    initial.h1 !== "Board" ||
    initial.project !== "jarvis" ||
    initial.homeLinks !== 1 ||
    initial.current !== "en" ||
    ptHref !== "/board?project=jarvis&lang=pt"
  ) {
    fail(`default English shell (${JSON.stringify(initial)} pt=${ptHref})`);
  }
  pass("i18n: the default shell is English and the home link stays /");

  await page.locator('[data-locale-switch] a[data-locale="pt"]').click();
  await page.waitForURL(/[?&]lang=pt/);
  await page.waitForFunction(
    () =>
      document.documentElement.lang === "pt" &&
      document.querySelector("h1")?.textContent === "Quadro" &&
      document.querySelector("[data-locale-switch]")?.getAttribute("data-current") === "pt",
  );
  const portuguese = await page.evaluate(() => ({
    project: document.querySelector("[data-project]")?.getAttribute("data-project"),
    language: document.querySelector(".rail-locale-block .rail-label")?.textContent ?? "",
    board: document.querySelector('[data-rail] a[href="/board?project=jarvis&lang=pt"] span')?.textContent ?? "",
  }));
  if (portuguese.project !== "jarvis" || portuguese.language !== "Idioma" || portuguese.board !== "Quadro") {
    fail(`Portuguese board chrome (${JSON.stringify(portuguese)})`);
  }
  pass("i18n: lang=pt renders Portuguese chrome, keeps the project, and sets the document language");

  await page.locator('[data-locale-switch] a[data-locale="en"]').click();
  await page.waitForFunction(
    () =>
      document.documentElement.lang === "en" &&
      document.querySelector("h1")?.textContent === "Board" &&
      document.querySelector("[data-project]")?.getAttribute("data-project") === "jarvis",
  );
  pass("i18n: the English switch restores the board title and the document language");

  await page.goto(`${origin}/`);
  await page.waitForSelector("h1");
  const home = await page.locator("h1").innerText();
  const benchmark = await page.locator('[data-rail] a[href="/"]').innerText();
  if (home !== "Jarvis editor benchmark" || benchmark !== "Benchmark") {
    fail(`English home (${home} / ${benchmark})`);
  }
  pass("i18n: the home title and benchmark rail stay English");

  await page.locator('[data-locale-switch] a[data-locale="pt"]').click();
  await page.waitForFunction(
    () => document.querySelector("h1")?.textContent === "Benchmark do editor Jarvis",
  );
  const lead = await page.locator(".home-body p").innerText();
  if (lead !== "Abra um editor com um arquivo gerado de 50.000 linhas.") {
    fail(`Portuguese home lead (${lead})`);
  }
  pass("i18n: the home title and lead follow Portuguese");

  await page.goto(`${origin}/board`);
  await page.waitForFunction(() => document.querySelector("h1")?.textContent === "Quadro");
  const storedLang = await page.evaluate(() => document.documentElement.lang);
  if (storedLang !== "pt") fail(`stored locale did not stick (${storedLang})`);
  pass("i18n: a stored Portuguese locale survives navigation without a lang query");

  await page.goto(`${origin}/?lang=zz`);
  await page.waitForFunction(
    () =>
      document.documentElement.lang === "en" &&
      document.querySelector("h1")?.textContent === "Jarvis editor benchmark",
  );
  pass("i18n: an invalid lang query falls back to English");

  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
