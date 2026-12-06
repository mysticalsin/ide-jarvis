/**
 * AstroCortex Universe and Brain tokens.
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
  dark: "Dark default applies the DESIGN_SYSTEM.md canvas, panel, line, ink, muted, accent, pass, fail, and wait tokens",
  light: "Light mode keeps the same token names with the DESIGN_SYSTEM.md light values",
  universe:
    "Universe tokens map the sky: star, filament, comet read, comet write, needs-you, gate failure, and overlap",
  brain: "Brain tokens map the fold: lobe, neuron, lesson, dim lesson, synapse, spark, and a 900ms fold",
  motion: "Card motion is 180ms and prefers-reduced-motion holds the Universe and the fold still",
  apply: "Theme applies through the role-variable map onto data-theme-id astrocortex",
  metrics: "Panes use 2px radius, controls use 6px, prose is 65ch, and the sans and mono stacks match the design system",
  brand: "Distributed surfaces, including the web client, contain no upstream editor branding",
};

const DARK = {
  bg: "#050508",
  panel: "#0b0d12",
  panel2: "#11141b",
  line: "#1c222c",
  ink: "#e6ebf0",
  muted: "#9aa6b2",
  accent: "#4ca8e8",
  accentHot: "#6ec4ff",
  pass: "#6dcea0",
  fail: "#ffb4ab",
  wait: "#e6c07a",
  star: "#ffffff",
};

const LIGHT = {
  bg: "#f4f6f8",
  panel: "#fbfcfd",
  panel2: "#eef2f5",
  line: "#d5dde3",
  ink: "#16202b",
  muted: "#4e5b68",
  accent: "#1f5fa8",
  accentHot: "#2f7fd0",
  pass: "#1d7a4c",
  fail: "#9d221c",
  wait: "#8a5a00",
};

const ROLE_VARIABLE = {
  bg: "--app-theme-bg",
  panel: "--app-theme-panel",
  panel2: "--app-theme-panel-2",
  line: "--app-theme-line",
  ink: "--app-theme-ink",
  muted: "--app-theme-muted",
  accent: "--app-theme-accent",
  accentHot: "--app-theme-accent-hot",
  pass: "--app-theme-pass",
  fail: "--app-theme-fail",
  wait: "--app-theme-wait",
  star: "--app-theme-star",
};

const PUBLIC = {
  bg: "--bg",
  panel: "--panel",
  panel2: "--panel-2",
  line: "--line",
  ink: "--ink",
  muted: "--muted",
  accent: "--accent",
  accentHot: "--accent-hot",
  pass: "--pass",
  fail: "--fail",
  wait: "--wait",
  star: "--star",
};

const UNIVERSE = {
  "--universe-canvas": "var(--bg)",
  "--universe-star": "var(--star)",
  "--universe-filament": "var(--line)",
  "--universe-comet-read": "var(--accent)",
  "--universe-comet-write": "var(--star)",
  "--universe-needs-you": "var(--wait)",
  "--universe-gate-fail": "var(--fail)",
  "--universe-overlap": "var(--accent-hot)",
};

const BRAIN = {
  "--brain-lobe": "var(--panel-2)",
  "--brain-neuron": "var(--star)",
  "--brain-lesson": "var(--accent-hot)",
  "--brain-lesson-dim": "var(--muted)",
  "--brain-synapse": "var(--line)",
  "--brain-spark": "var(--accent-hot)",
  "--brain-fold": "var(--motion-fold)",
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

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function hasDecl(css, name, value) {
  const pattern = new RegExp(`${escapeRegExp(name)}\\s*:\\s*${escapeRegExp(value)}\\s*;`);
  return pattern.test(css);
}

function sliceExport(source, name) {
  const marker = `export const ${name}`;
  const start = source.indexOf(marker);
  if (start < 0) return "";
  const next = source.indexOf("\nexport ", start + marker.length);
  return source.slice(start, next === -1 ? undefined : next);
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
      if (Date.now() - started > 20_000) fail(CRITERIA.apply, `timed out waiting for ${url}`);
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

async function painted(page, property, token) {
  return page.evaluate(
    ([cssProperty, name]) => {
      const probe = document.createElement("div");
      probe.style[cssProperty] = `var(${name})`;
      document.body.appendChild(probe);
      const value = getComputedStyle(probe)[cssProperty];
      probe.remove();
      return value;
    },
    [property, token],
  );
}

const css = readFileSync(path.join(webRoot, "src/styles.css"), "utf8");
const theme = readFileSync(path.join(webRoot, "src/theme/astrocortex.ts"), "utf8");
const html = readFileSync(path.join(webRoot, "index.html"), "utf8");
const main = readFileSync(path.join(webRoot, "src/main.tsx"), "utf8");

const lightAt = css.indexOf('html[data-theme="light"]');
const motionAt = css.indexOf("prefers-reduced-motion");
if (lightAt < 0 || motionAt < lightAt) {
  fail(CRITERIA.light, "light theme and reduced-motion blocks are missing or out of order");
}
const rootCss = css.slice(0, lightAt);
const lightCss = css.slice(lightAt, motionAt);
const reducedCss = css.slice(motionAt);

const darkBlock = sliceExport(theme, "ASTROCORTEX_DARK");
const lightBlock = sliceExport(theme, "ASTROCORTEX_LIGHT");
const variableBlock = sliceExport(theme, "ASTROCORTEX_VARIABLES");

for (const [role, hex] of Object.entries(DARK)) {
  if (!hasDecl(rootCss, ROLE_VARIABLE[role], hex)) {
    fail(CRITERIA.dark, `root css missing ${ROLE_VARIABLE[role]}: ${hex}`);
  }
  if (!darkBlock.includes(`${role}: "${hex}"`)) {
    fail(CRITERIA.dark, `theme module missing dark ${role}: ${hex}`);
  }
  if (!hasDecl(rootCss, PUBLIC[role], `var(${ROLE_VARIABLE[role]})`)) {
    fail(CRITERIA.dark, `root css missing ${PUBLIC[role]}`);
  }
}

for (const [role, hex] of Object.entries(LIGHT)) {
  if (!hasDecl(lightCss, ROLE_VARIABLE[role], hex)) {
    fail(CRITERIA.light, `light css missing ${ROLE_VARIABLE[role]}: ${hex}`);
  }
  if (!lightBlock.includes(`${role}: "${hex}"`)) {
    fail(CRITERIA.light, `theme module missing light ${role}: ${hex}`);
  }
}
if (!hasDecl(lightCss, "--app-theme-star", "var(--ink)")) {
  fail(CRITERIA.light, "light star must follow ink; DESIGN_SYSTEM.md marks a separate light star as n/a");
}
if (!lightBlock.includes('star: "var(--ink)"')) {
  fail(CRITERIA.light, "theme module light star must be var(--ink)");
}

for (const [name, value] of Object.entries(UNIVERSE)) {
  if (!hasDecl(rootCss, name, value)) fail(CRITERIA.universe, `missing ${name}: ${value}`);
}
for (const [name, value] of Object.entries(BRAIN)) {
  if (!hasDecl(rootCss, name, value)) fail(CRITERIA.brain, `missing ${name}: ${value}`);
}
if (!hasDecl(rootCss, "--motion-fold", "900ms")) fail(CRITERIA.brain, "fold duration is not 900ms");
if (!hasDecl(rootCss, "--motion-card", "180ms")) fail(CRITERIA.motion, "card motion is not 180ms");
if (!hasDecl(reducedCss, "--motion-card", "0ms") || !hasDecl(reducedCss, "--motion-fold", "0ms")) {
  fail(CRITERIA.motion, "reduced motion does not hold card and fold motion at 0ms");
}

for (const [role, variable] of Object.entries(ROLE_VARIABLE)) {
  if (!variableBlock.includes(`${role}: "${variable}"`)) {
    fail(CRITERIA.apply, `role map missing ${role} -> ${variable}`);
  }
}
if (!html.includes('data-theme="dark"') || !html.includes('data-theme-id="astrocortex"')) {
  fail(CRITERIA.apply, "index.html does not boot the astrocortex dark theme");
}
if (!main.includes('applyAstrocortexTheme("dark")')) {
  fail(CRITERIA.apply, "main.tsx does not apply the dark AstroCortex theme");
}
if (!theme.includes('root.dataset.themeId = ASTROCORTEX_THEME_ID')) {
  fail(CRITERIA.apply, "applyAstrocortexTheme does not set data-theme-id");
}

for (const [name, value] of [
  ["--radius", "2px"],
  ["--radius-control", "6px"],
  ["--prose", "65ch"],
]) {
  if (!hasDecl(rootCss, name, value)) fail(CRITERIA.metrics, `missing ${name}: ${value}`);
}
if (!rootCss.includes("system-ui") || !rootCss.includes("-apple-system") || !rootCss.includes("Segoe UI")) {
  fail(CRITERIA.metrics, "sans stack does not match the design system");
}
if (!rootCss.includes("ui-monospace") || !rootCss.includes('"SF Mono"') || !rootCss.includes("Menlo")) {
  fail(CRITERIA.metrics, "mono stack does not match the design system");
}
if (!css.includes("background: var(--panel-2);") || !css.includes("var(--wait)")) {
  fail(CRITERIA.apply, "inspector and Needs you chrome do not use the tokens");
}
if (!hasDecl(rootCss, "--pane-radius", "var(--radius)") || !css.includes("border-radius: var(--radius-control);")) {
  fail(CRITERIA.metrics, "panes or controls do not use the radius tokens");
}
if (!css.includes("max-width: var(--prose);")) fail(CRITERIA.metrics, "prose measure is not applied");

const port = await freePort();
const web = spawn(
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort", "--bypass-lock"],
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
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${port}/`);
    await page.waitForSelector("h1");

    const boot = await page.evaluate(() => ({
      themeId: document.documentElement.dataset.themeId ?? "",
      theme: document.documentElement.dataset.theme ?? "",
      bg: getComputedStyle(document.documentElement).getPropertyValue("--app-theme-bg").trim(),
      prose: getComputedStyle(document.documentElement).getPropertyValue("--prose").trim(),
      radius: getComputedStyle(document.documentElement).getPropertyValue("--radius").trim(),
      radiusControl: getComputedStyle(document.documentElement).getPropertyValue("--radius-control").trim(),
      card: getComputedStyle(document.documentElement).getPropertyValue("--motion-card").trim(),
      fold: getComputedStyle(document.documentElement).getPropertyValue("--motion-fold").trim(),
      body: getComputedStyle(document.body).backgroundColor,
    }));
    if (boot.themeId !== "astrocortex" || boot.theme !== "dark") {
      fail(CRITERIA.apply, `boot theme ${boot.themeId} ${boot.theme}`);
    }
    if (boot.bg.toLowerCase() !== DARK.bg) fail(CRITERIA.dark, `applied bg ${boot.bg}`);
    if (!sameColor(boot.body, DARK.bg)) fail(CRITERIA.dark, `body background ${boot.body}`);
    if (boot.prose !== "65ch" || boot.radius !== "2px" || boot.radiusControl !== "6px") {
      fail(CRITERIA.metrics, JSON.stringify(boot));
    }
    if (boot.card !== "180ms" || boot.fold !== "900ms") fail(CRITERIA.motion, JSON.stringify(boot));

    const darkPaint = {
      "--panel": DARK.panel,
      "--panel-2": DARK.panel2,
      "--line": DARK.line,
      "--ink": DARK.ink,
      "--muted": DARK.muted,
      "--accent": DARK.accent,
      "--accent-hot": DARK.accentHot,
      "--pass": DARK.pass,
      "--fail": DARK.fail,
      "--wait": DARK.wait,
      "--star": DARK.star,
      "--universe-star": DARK.star,
      "--universe-filament": DARK.line,
      "--universe-comet-read": DARK.accent,
      "--universe-comet-write": DARK.star,
      "--universe-needs-you": DARK.wait,
      "--universe-gate-fail": DARK.fail,
      "--universe-overlap": DARK.accentHot,
      "--brain-neuron": DARK.star,
      "--brain-lesson": DARK.accentHot,
      "--brain-lesson-dim": DARK.muted,
      "--brain-synapse": DARK.line,
      "--brain-spark": DARK.accentHot,
    };
    for (const [token, hex] of Object.entries(darkPaint)) {
      const actual = await painted(page, "color", token);
      const criterion = token.startsWith("--universe")
        ? CRITERIA.universe
        : token.startsWith("--brain")
          ? CRITERIA.brain
          : CRITERIA.dark;
      if (!sameColor(actual, hex)) fail(criterion, `${token} painted ${actual}, expected ${hex}`);
    }
    const lobe = await painted(page, "backgroundColor", "--brain-lobe");
    if (!sameColor(lobe, DARK.panel2)) fail(CRITERIA.brain, `lobe ${lobe}`);
    const canvas = await painted(page, "backgroundColor", "--universe-canvas");
    if (!sameColor(canvas, DARK.bg)) fail(CRITERIA.universe, `canvas ${canvas}`);

    const chrome = await page.evaluate(() => {
      const lane = document.createElement("div");
      lane.className = "lane";
      lane.dataset.lane = "needs_you";
      const inspector = document.createElement("aside");
      inspector.className = "inspector";
      const card = document.createElement("div");
      card.className = "card";
      const button = document.createElement("button");
      card.append(button);
      document.body.append(lane, inspector, card);
      const laneStyle = getComputedStyle(lane);
      const inspectorStyle = getComputedStyle(inspector);
      const buttonStyle = getComputedStyle(button);
      const snapshot = {
        needs: laneStyle.boxShadow,
        inspector: inspectorStyle.backgroundColor,
        radius: laneStyle.borderTopLeftRadius,
        control: buttonStyle.borderTopLeftRadius,
      };
      lane.remove();
      inspector.remove();
      card.remove();
      return snapshot;
    });
    if (!String(chrome.needs).includes("rgb(230, 192, 122)")) {
      fail(CRITERIA.universe, `Needs you mark ${chrome.needs}`);
    }
    if (!sameColor(chrome.inspector, DARK.panel2)) fail(CRITERIA.brain, `inspector ${chrome.inspector}`);
    if (chrome.radius !== "2px" || chrome.control !== "6px") {
      fail(CRITERIA.metrics, `applied radii ${chrome.radius} ${chrome.control}`);
    }

    await page.evaluate(async () => {
      const mod = await import("/src/theme/astrocortex.ts");
      mod.applyAstrocortexTheme("light");
    });
    const lightBoot = await page.evaluate(() => ({
      theme: document.documentElement.dataset.theme ?? "",
      themeId: document.documentElement.dataset.themeId ?? "",
      body: getComputedStyle(document.body).backgroundColor,
    }));
    if (lightBoot.theme !== "light" || lightBoot.themeId !== "astrocortex") {
      fail(CRITERIA.light, JSON.stringify(lightBoot));
    }
    if (!sameColor(lightBoot.body, LIGHT.bg)) fail(CRITERIA.light, `body ${lightBoot.body}`);
    const lightPaint = {
      "--panel": LIGHT.panel,
      "--panel-2": LIGHT.panel2,
      "--line": LIGHT.line,
      "--ink": LIGHT.ink,
      "--muted": LIGHT.muted,
      "--accent": LIGHT.accent,
      "--accent-hot": LIGHT.accentHot,
      "--pass": LIGHT.pass,
      "--fail": LIGHT.fail,
      "--wait": LIGHT.wait,
      "--star": LIGHT.ink,
      "--universe-star": LIGHT.ink,
      "--brain-neuron": LIGHT.ink,
      "--brain-lesson": LIGHT.accentHot,
    };
    for (const [token, hex] of Object.entries(lightPaint)) {
      const actual = await painted(page, "color", token);
      if (!sameColor(actual, hex)) fail(CRITERIA.light, `${token} painted ${actual}, expected ${hex}`);
    }

    const reduced = await browser.newContext({ reducedMotion: "reduce" });
    const still = await reduced.newPage();
    await still.goto(`http://127.0.0.1:${port}/`);
    const held = await still.evaluate(() => ({
      card: getComputedStyle(document.documentElement).getPropertyValue("--motion-card").trim(),
      fold: getComputedStyle(document.documentElement).getPropertyValue("--motion-fold").trim(),
      brain: getComputedStyle(document.documentElement).getPropertyValue("--brain-fold").trim(),
    }));
    if (held.card !== "0ms" || held.fold !== "0ms" || held.brain !== "0ms") {
      fail(CRITERIA.motion, JSON.stringify(held));
    }
    await still.close();
    await page.close();
  } finally {
    await browser.close();
  }
} finally {
  web.kill("SIGTERM");
}

const brand = spawn("bash", ["scripts/check-no-t3-branding.sh"], { cwd: repoRoot, stdio: "inherit" });
const brandCode = await new Promise((resolve, reject) => {
  brand.on("error", reject);
  brand.on("exit", resolve);
});
if (brandCode !== 0) fail(CRITERIA.brand, `branding check exited ${brandCode}`);

pass(CRITERIA.dark);
pass(CRITERIA.light);
pass(CRITERIA.universe);
pass(CRITERIA.brain);
pass(CRITERIA.motion);
pass(CRITERIA.apply);
pass(CRITERIA.metrics);
pass(CRITERIA.brand);
