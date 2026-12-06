import { readFileSync } from "node:fs";
import { spawn } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

function brandPatterns() {
  const script = readFileSync(path.join(repoRoot, "scripts/check-no-t3-branding.sh"), "utf8");
  const line = script.split("\n").find((item) => item.startsWith("pattern="));
  if (!line || !line.startsWith("pattern='")) fail("branding pattern missing");
  let parsed = "";
  for (let i = "pattern='".length; i < line.length; i += 1) {
    if (line[i] === "'") {
      if (line.slice(i, i + 5) === "'\"'\"'") {
        parsed += "'";
        i += 4;
        continue;
      }
      break;
    }
    parsed += line[i];
  }
  return parsed.split("|").filter(Boolean);
}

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
  await waitForOk(`http://127.0.0.1:${port}/board`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });

  await page.goto(`http://127.0.0.1:${port}/board?project=jarvis`);
  await page.waitForSelector("[data-app-shell]");
  const browserShell = await page.evaluate(() => {
    const brand = document.querySelector("[data-rail-brand]");
    const shell = document.querySelector("[data-app-shell]");
    return {
      shell: document.documentElement.dataset.shell ?? "",
      desktop: shell?.getAttribute("data-desktop-shell"),
      drag: brand?.hasAttribute("data-tauri-drag-region") ?? false,
      text: document.querySelector("[data-rail]")?.textContent ?? "",
    };
  });
  if (browserShell.shell === "desktop" || browserShell.desktop !== "0" || browserShell.drag) {
    fail(`browser shell claimed the desktop frame (${JSON.stringify(browserShell)})`);
  }
  pass("The browser shell does not claim the Mac window frame");

  await page.goto(`http://127.0.0.1:${port}/board?project=jarvis&shell=desktop`);
  await page.waitForSelector('[data-desktop-shell="1"]');
  const desktop = await page.evaluate(() => {
    const brand = document.querySelector("[data-rail-brand]");
    const rail = document.querySelector("[data-rail]");
    const style = brand ? getComputedStyle(brand) : null;
    const text = document.querySelector("[data-rail]")?.textContent ?? "";
    return {
      shell: document.documentElement.dataset.shell ?? "",
      drag: brand?.hasAttribute("data-tauri-drag-region") ?? false,
      paddingLeft: style?.paddingLeft ?? "",
      height: style?.height ?? "",
      rail: rail ? Math.round(rail.getBoundingClientRect().width) : 0,
      brandText: brand?.textContent ?? "",
      text,
      body: document.body.textContent ?? "",
    };
  });
  if (desktop.shell !== "desktop" || !desktop.drag) {
    fail(`desktop shell has no drag region (${JSON.stringify(desktop)})`);
  }
  if (desktop.paddingLeft !== "78px" || desktop.height !== "48px") {
    fail(
      `traffic-light inset is not 78px by 48px (padding ${desktop.paddingLeft}, height ${desktop.height})`,
    );
  }
  if (desktop.rail !== 256) {
    fail(`desktop shell changed the 16rem rail (got ${desktop.rail}px)`);
  }
  pass("The desktop shell insets the rail brand for the Mac traffic lights and drags from that brand");

  if (desktop.brandText.includes("MOCK")) {
    fail("the desktop window chrome is labelled MOCK");
  }
  if (/disk image|notariz/i.test(desktop.body)) {
    fail("the desktop shell claims an installer that this client did not build");
  }
  const brand = brandPatterns();
  if (brand.some((item) => desktop.body.includes(item))) {
    fail("the desktop shell shows an upstream editor name");
  }
  pass("The desktop window chrome is unlabelled as MOCK and does not claim a built disk image");

  await browser.close();
} catch (error) {
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
web.kill();
