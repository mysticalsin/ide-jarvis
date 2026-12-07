/**
 * Light/dark theme switch.
 * Each PASS line is an acceptance criterion. Expected colors are the
 * DESIGN_SYSTEM.md table, not values read back from the theme module.
 */
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const CRITERIA = {
  default:
    "Dark is the default AstroCortex appearance when no theme preference is stored",
  tokens: "The theme switch paints through applyAstrocortexTheme and does not invent a palette",
  light: "Activating the theme switch paints the DESIGN_SYSTEM.md light tokens",
  restore: "Activating the theme switch again restores the DESIGN_SYSTEM.md dark tokens",
  persist: "The chosen appearance persists across a reload",
  unknown: "An unknown stored appearance falls back to the dark AstroCortex tokens",
  shells: "The theme switch is on the home, board, factory, registry, universe, and editor shells",
  keyboard: "The theme switch is a button that changes appearance from the keyboard",
  brand: "Distributed surfaces, including the theme switch, contain no upstream editor branding",
};

const DARK = {
  bg: "#050508",
  panel: "#0b0d12",
  ink: "#e6ebf0",
  accent: "#4ca8e8",
  pass: "#6dcea0",
  fail: "#ffb4ab",
  wait: "#e6c07a",
  star: "#ffffff",
};

const LIGHT = {
  bg: "#f4f6f8",
  panel: "#fbfcfd",
  ink: "#16202b",
  accent: "#1f5fa8",
  pass: "#1d7a4c",
  fail: "#9d221c",
  wait: "#8a5a00",
  star: "#16202b",
};

const SHELLS = [
  ["/", "home"],
  ["/board?project=jarvis", "board"],
  ["/factory?project=jarvis", "factory"],
  ["/registry", "registry"],
  ["/universe", "universe"],
  ["/universe?universe=1", "universe-on"],
  ["/codemirror?lines=20", "editor"],
];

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

function waitForOk(url) {
  const started = Date.now();
  return (async () => {
    for (;;) {
      try {
        const response = await fetch(url);
        if (response.ok) return;
      } catch {
        // The server is still starting.
      }
      if (Date.now() - started > 20_000) fail(CRITERIA.shells, `timed out waiting for ${url}`);
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  })();
}

function channels(value) {
  const match = String(value).match(/rgba?\(([^)]+)\)/i);
  if (!match) return null;
  const parts = match[1]
    .trim()
    .split(/[\s,/]+/)
    .slice(0, 3)
    .map((part) => Number(part));
  if (parts.length !== 3 || parts.some((part) => Number.isNaN(part))) return null;
  return parts;
}

function hexChannels(hex) {
  const raw = hex.slice(1);
  const value = Number.parseInt(raw, 16);
  return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
}

function sameColor(actual, hex) {
  const left = channels(actual);
  const right = hexChannels(hex);
  return left !== null && left.every((part, index) => part === right[index]);
}

async function painted(page, token) {
  return page.evaluate((name) => {
    const probe = document.createElement("div");
    probe.style.color = `var(${name})`;
    document.body.appendChild(probe);
    const value = getComputedStyle(probe).color;
    probe.remove();
    return value;
  }, token);
}

async function snapshot(page) {
  const body = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const theme = await page.evaluate(() => ({
    themeId: document.documentElement.dataset.themeId ?? "",
    theme: document.documentElement.dataset.theme ?? "",
    scheme: getComputedStyle(document.documentElement).colorScheme,
  }));
  const colors = {};
  for (const token of ["--panel", "--ink", "--accent", "--pass", "--fail", "--wait", "--star"]) {
    colors[token] = await painted(page, token);
  }
  return { body, ...theme, colors };
}

function expectPalette(shot, palette, criterion) {
  if (shot.themeId !== "astrocortex" || shot.theme !== palette.name) {
    fail(criterion, `theme ${shot.themeId} ${shot.theme}`);
  }
  if (!shot.scheme.split(/\s+/).includes(palette.name)) fail(criterion, `color-scheme ${shot.scheme}`);
  if (!sameColor(shot.body, palette.bg)) fail(criterion, `body ${shot.body}`);
  const pairs = [
    ["--panel", palette.panel],
    ["--ink", palette.ink],
    ["--accent", palette.accent],
    ["--pass", palette.pass],
    ["--fail", palette.fail],
    ["--wait", palette.wait],
    ["--star", palette.star],
  ];
  for (const [token, hex] of pairs) {
    if (!sameColor(shot.colors[token], hex)) {
      fail(criterion, `${token} painted ${shot.colors[token]}, expected ${hex}`);
    }
  }
}

const switchSource = readFileSync(path.join(webRoot, "src/theme/ThemeSwitch.tsx"), "utf8");
const preferenceSource = readFileSync(path.join(webRoot, "src/theme/preference.ts"), "utf8");
const mainSource = readFileSync(path.join(webRoot, "src/main.tsx"), "utf8");
const css = readFileSync(path.join(webRoot, "src/styles.css"), "utf8");

if (!switchSource.includes("applyAstrocortexTheme(")) {
  fail(CRITERIA.tokens, "ThemeSwitch does not call applyAstrocortexTheme");
}
if (!switchSource.includes('from "./astrocortex"')) {
  fail(CRITERIA.tokens, "ThemeSwitch does not use the AstroCortex theme module");
}
if (/#[0-9a-fA-F]{3,8}\b/.test(switchSource) || /#[0-9a-fA-F]{3,8}\b/.test(preferenceSource)) {
  fail(CRITERIA.tokens, "theme switch sources contain a hex color");
}
if (switchSource.includes("fetch(") || preferenceSource.includes("fetch(")) {
  fail(CRITERIA.tokens, "theme switch writes through the network");
}
if (!preferenceSource.includes('export const APPEARANCE_STORAGE_KEY = "jarvis.appearance"')) {
  fail(CRITERIA.persist, "appearance storage key missing");
}
if (!mainSource.includes('applyAstrocortexTheme("dark")') || !mainSource.includes("readStoredAppearance()")) {
  fail(CRITERIA.default, "boot does not keep dark as the default AstroCortex appearance");
}
for (const decl of [
  "border: 1px solid var(--line)",
  "border-radius: var(--radius-control)",
  "background: var(--panel-2)",
  "color: var(--ink)",
  "border-color: var(--accent)",
]) {
  if (!css.includes(decl)) fail(CRITERIA.tokens, `theme switch chrome missing ${decl}`);
}

const port = await freePort();
const web = spawn(
  process.execPath,
  ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(port), "--strictPort", "--bypass-lock"],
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
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${port}/`), viteDied]);

  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    await page.goto(`http://127.0.0.1:${port}/`);
    await page.waitForSelector("[data-theme-switch]");

    const stored = await page.evaluate(() => localStorage.getItem("jarvis.appearance"));
    if (stored !== null) fail(CRITERIA.default, `unexpected stored appearance ${stored}`);
    const control = page.locator("[data-theme-switch]");
    if ((await control.count()) !== 1) fail(CRITERIA.shells, "home did not render one theme switch");
    if ((await control.getAttribute("data-appearance")) !== "dark") {
      fail(CRITERIA.default, "switch did not boot dark");
    }
    if ((await control.getAttribute("aria-pressed")) !== "false") {
      fail(CRITERIA.default, "light theme is pressed on a dark boot");
    }
    const tag = await control.evaluate((node) => node.tagName);
    if (tag !== "BUTTON") fail(CRITERIA.keyboard, `theme switch is a ${tag}`);
    expectPalette(await snapshot(page), { name: "dark", ...DARK }, CRITERIA.default);

    await control.focus();
    await page.keyboard.press("Enter");
    await page.waitForSelector('[data-theme-switch][data-appearance="light"]');
    if ((await control.getAttribute("aria-pressed")) !== "true") {
      fail(CRITERIA.keyboard, "light theme is not pressed after keyboard toggle");
    }
    const storedLight = await page.evaluate(() => localStorage.getItem("jarvis.appearance"));
    if (storedLight !== "light") fail(CRITERIA.persist, `stored ${storedLight}`);
    expectPalette(await snapshot(page), { name: "light", ...LIGHT }, CRITERIA.light);

    await page.reload();
    await page.waitForSelector('[data-theme-switch][data-appearance="light"]');
    expectPalette(await snapshot(page), { name: "light", ...LIGHT }, CRITERIA.persist);

    await page.locator("[data-theme-switch]").click();
    await page.waitForSelector('[data-theme-switch][data-appearance="dark"]');
    const storedDark = await page.evaluate(() => localStorage.getItem("jarvis.appearance"));
    if (storedDark !== "dark") fail(CRITERIA.restore, `stored ${storedDark}`);
    expectPalette(await snapshot(page), { name: "dark", ...DARK }, CRITERIA.restore);

    await page.reload();
    await page.waitForSelector('[data-theme-switch][data-appearance="dark"]');
    expectPalette(await snapshot(page), { name: "dark", ...DARK }, CRITERIA.persist);

    await page.evaluate(() => localStorage.setItem("jarvis.appearance", "neon"));
    await page.reload();
    await page.waitForSelector('[data-theme-switch][data-appearance="dark"]');
    const kept = await page.evaluate(() => localStorage.getItem("jarvis.appearance"));
    if (kept !== "neon") fail(CRITERIA.unknown, `storage was rewritten to ${kept}`);
    expectPalette(await snapshot(page), { name: "dark", ...DARK }, CRITERIA.unknown);

    for (const [href, name] of SHELLS) {
      await page.goto(`http://127.0.0.1:${port}${href}`);
      await page.waitForSelector("[data-theme-switch]");
      const count = await page.locator("[data-theme-switch]").count();
      if (count !== 1) fail(CRITERIA.shells, `${name} rendered ${count} theme switches`);
      const appearance = await page.locator("[data-theme-switch]").getAttribute("data-appearance");
      if (appearance !== "dark") fail(CRITERIA.shells, `${name} switch appearance ${appearance}`);
    }

    await page.close();
  } finally {
    await browser.close();
  }
} catch (error) {
  if (!process.exitCode) {
    process.exitCode = 1;
    const message = error instanceof Error ? error.message : String(error);
    console.error(webLog ? `${message}\n${webLog}` : message);
  }
} finally {
  web.kill("SIGTERM");
}

if (process.exitCode) process.exit(process.exitCode);

const brand = spawn("bash", ["scripts/check-no-t3-branding.sh"], { cwd: repoRoot, stdio: "inherit" });
const brandCode = await new Promise((resolve, reject) => {
  brand.on("error", reject);
  brand.on("exit", resolve);
});
if (brandCode !== 0) fail(CRITERIA.brand, `branding check exited ${brandCode}`);

pass(CRITERIA.default);
pass(CRITERIA.tokens);
pass(CRITERIA.light);
pass(CRITERIA.restore);
pass(CRITERIA.persist);
pass(CRITERIA.unknown);
pass(CRITERIA.shells);
pass(CRITERIA.keyboard);
pass(CRITERIA.brand);
