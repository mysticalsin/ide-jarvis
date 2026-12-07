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
  orb: "Orb tokens: the title bar is 22px, idle is accent, listening grows 8%, thinking is accent-hot, attention is wait pulsed three times at the 180ms card motion, and speaking is the audio envelope",
  cards: "Card colour tokens follow chief.colour(): ready is pass, judgment is wait, and blocked is fail",
  fallback: "The title-bar presence is a static SVG fallback labeled MOCK",
  orbMotion: "Reduced motion drops the listen scale and keeps the attention pulse as opacity only",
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

const ORB = {
  "--orb-size": "22px",
  "--orb-idle": "var(--accent)",
  "--orb-thinking": "var(--accent-hot)",
  "--orb-attention": "var(--wait)",
  "--orb-listen-scale": "1.08",
  "--orb-attention-pulses": "3",
  "--orb-pulse": "180ms",
  "--orb-speak": "envelope",
};

const CARD_COLOUR = {
  "--card-ready": "var(--pass)",
  "--card-judgment": "var(--wait)",
  "--card-blocked": "var(--fail)",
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
if (css.includes("font-family: ui-monospace, SFMono-Regular, Menlo, monospace")) {
  fail(CRITERIA.metrics, "a rule still hardcodes the mono stack");
}
if (css.includes("font-family: system-ui, -apple-system, sans-serif")) {
  fail(CRITERIA.metrics, "a rule still hardcodes the sans stack");
}
if (css.includes("border-radius: 2px") || css.includes("border-radius: 6px")) {
  fail(CRITERIA.metrics, "a pane or control still hardcodes its radius");
}

const orbBlock = sliceExport(theme, "ORB_TOKENS");
const cardBlock = sliceExport(theme, "CARD_COLOUR_TOKENS");
for (const [name, value] of Object.entries(ORB)) {
  if (!hasDecl(rootCss, name, value)) fail(CRITERIA.orb, `root css missing ${name}: ${value}`);
  if (!orbBlock.includes(`"${name}": "${value}"`)) fail(CRITERIA.orb, `theme module missing ${name}`);
}
for (const [name, value] of Object.entries(CARD_COLOUR)) {
  if (!hasDecl(rootCss, name, value)) fail(CRITERIA.cards, `root css missing ${name}: ${value}`);
  if (!cardBlock.includes(`"${name}": "${value}"`)) fail(CRITERIA.cards, `theme module missing ${name}`);
}
if (!css.includes("scale(var(--orb-listen-scale))")) fail(CRITERIA.orb, "listening does not grow by the scale token");
if (!css.includes("animation-iteration-count: var(--orb-attention-pulses)")) {
  fail(CRITERIA.orb, "attention does not pulse the token count");
}
if (!css.includes("animation-duration: var(--orb-pulse)")) fail(CRITERIA.orb, "attention pulse does not use the 180ms token");
const keyStart = css.indexOf("@keyframes orb-attention");
const keyEnd = css.indexOf("@media (prefers-reduced-motion: reduce)", keyStart);
const attentionKeyframes = keyStart >= 0 && keyEnd > keyStart ? css.slice(keyStart, keyEnd) : "";
if (!attentionKeyframes.includes("opacity") || attentionKeyframes.includes("transform")) {
  fail(CRITERIA.orbMotion, "attention keyframes must pulse opacity and not transform");
}
if (!css.includes("box-shadow: inset 2px 0 0 var(--card-ready)")) {
  fail(CRITERIA.cards, "a ready card does not use the green border token");
}
if (!css.includes("box-shadow: inset 2px 0 0 var(--card-judgment)")) {
  fail(CRITERIA.cards, "a judgment card does not use the yellow border token");
}
if (!css.includes("box-shadow: inset 2px 0 0 var(--card-blocked)")) {
  fail(CRITERIA.cards, "a blocked card does not use the red border token");
}
const mark = readFileSync(path.join(webRoot, "src/chrome/PresenceMark.tsx"), "utf8");
const home = readFileSync(path.join(webRoot, "src/App.tsx"), "utf8");
if (!mark.includes(">MOCK<") || !mark.includes("<svg") || mark.includes("<canvas")) {
  fail(CRITERIA.fallback, "title-bar presence is not an SVG labeled MOCK");
}
if (!home.includes("<PresenceMark />")) fail(CRITERIA.fallback, "the benchmark title bar does not mount the presence");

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

    const presence = await page.evaluate(() => {
      const mark = document.querySelector("[data-presence]");
      const orb = mark?.querySelector("svg.presence-orb");
      const box = orb?.getBoundingClientRect();
      const root = getComputedStyle(document.documentElement);
      const read = (name) => root.getPropertyValue(name).trim();
      const card = document.createElement("article");
      card.className = "card";
      card.dataset.tone = "pass";
      document.body.appendChild(card);
      const readyShadow = getComputedStyle(card).boxShadow;
      card.dataset.tone = "wait";
      const judgmentShadow = getComputedStyle(card).boxShadow;
      card.dataset.tone = "fail";
      const blockedShadow = getComputedStyle(card).boxShadow;
      card.remove();
      if (!mark || !orb) return null;
      mark.setAttribute("data-orb", "listening");
      const listening = getComputedStyle(orb).transform;
      mark.setAttribute("data-orb", "thinking");
      const thinking = getComputedStyle(mark).color;
      mark.setAttribute("data-orb", "attention");
      const attentionStyle = getComputedStyle(mark);
      const attentionName = attentionStyle.animationName;
      const attentionCount = attentionStyle.animationIterationCount;
      const attentionDuration = attentionStyle.animationDuration;
      const attentionColor = attentionStyle.color;
      mark.setAttribute("data-orb", "speaking");
      const speaking = getComputedStyle(orb).transform;
      mark.setAttribute("data-orb", "idle");
      return {
        mock: mark.querySelector(".presence-mock")?.textContent ?? "",
        svg: orb.tagName,
        width: box ? Math.round(box.width) : 0,
        height: box ? Math.round(box.height) : 0,
        size: read("--orb-size"),
        listen: read("--orb-listen-scale"),
        pulses: read("--orb-attention-pulses"),
        pulse: read("--orb-pulse"),
        speak: read("--orb-speak"),
        listening,
        thinking,
        attentionName,
        attentionCount,
        attentionDuration,
        attentionColor,
        speaking,
        readyShadow,
        judgmentShadow,
        blockedShadow,
      };
    });
    if (!presence) fail(CRITERIA.fallback, "title bar has no presence mark");
    if (presence.mock !== "MOCK" || presence.svg !== "svg") {
      fail(CRITERIA.fallback, JSON.stringify(presence));
    }
    if (presence.size !== "22px" || presence.width !== 22 || presence.height !== 22) {
      fail(CRITERIA.orb, `orb size ${presence.size} ${presence.width}x${presence.height}`);
    }
    if (presence.listen !== "1.08" || !String(presence.listening).includes("1.08")) {
      fail(CRITERIA.orb, `listen scale ${presence.listen} transform ${presence.listening}`);
    }
    if (!sameColor(presence.thinking, DARK.accentHot)) {
      fail(CRITERIA.orb, `thinking ${presence.thinking}`);
    }
    if (
      presence.pulses !== "3" ||
      presence.attentionCount !== "3" ||
      presence.pulse !== "180ms" ||
      !String(presence.attentionName).includes("orb-attention") ||
      !sameColor(presence.attentionColor, DARK.wait)
    ) {
      fail(CRITERIA.orb, JSON.stringify(presence));
    }
    if (presence.attentionDuration !== "0.18s" && presence.attentionDuration !== "180ms") {
      fail(CRITERIA.orb, `attention duration ${presence.attentionDuration}`);
    }
    if (presence.speak !== "envelope" || presence.speaking !== "none") {
      fail(CRITERIA.orb, `speaking ${presence.speak} ${presence.speaking}`);
    }
    if (!String(presence.readyShadow).includes("rgb(109, 206, 160)")) {
      fail(CRITERIA.cards, `ready border ${presence.readyShadow}`);
    }
    if (!String(presence.judgmentShadow).includes("rgb(230, 192, 122)")) {
      fail(CRITERIA.cards, `judgment border ${presence.judgmentShadow}`);
    }
    if (!String(presence.blockedShadow).includes("rgb(255, 180, 171)")) {
      fail(CRITERIA.cards, `blocked border ${presence.blockedShadow}`);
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
      "--card-ready": LIGHT.pass,
      "--card-judgment": LIGHT.wait,
      "--card-blocked": LIGHT.fail,
      "--orb-idle": LIGHT.accent,
      "--orb-thinking": LIGHT.accentHot,
      "--orb-attention": LIGHT.wait,
    };
    for (const [token, hex] of Object.entries(lightPaint)) {
      const actual = await painted(page, "color", token);
      if (!sameColor(actual, hex)) fail(CRITERIA.light, `${token} painted ${actual}, expected ${hex}`);
    }

    const reduced = await browser.newContext({ reducedMotion: "reduce" });
    const still = await reduced.newPage();
    await still.goto(`http://127.0.0.1:${port}/`);
    const held = await still.evaluate(() => {
      const root = getComputedStyle(document.documentElement);
      const mark = document.querySelector("[data-presence]");
      const orb = mark?.querySelector(".presence-orb");
      if (!mark || !orb) return null;
      mark.setAttribute("data-orb", "listening");
      const listening = getComputedStyle(orb).transform;
      mark.setAttribute("data-orb", "attention");
      const attention = getComputedStyle(mark);
      return {
        card: root.getPropertyValue("--motion-card").trim(),
        fold: root.getPropertyValue("--motion-fold").trim(),
        brain: root.getPropertyValue("--brain-fold").trim(),
        pulse: root.getPropertyValue("--orb-pulse").trim(),
        listening,
        attentionName: attention.animationName,
        attentionCount: attention.animationIterationCount,
        attentionDuration: attention.animationDuration,
      };
    });
    if (!held || held.card !== "0ms" || held.fold !== "0ms" || held.brain !== "0ms") {
      fail(CRITERIA.motion, JSON.stringify(held));
    }
    if (
      held.listening !== "none" ||
      held.pulse !== "180ms" ||
      !String(held.attentionName).includes("orb-attention") ||
      held.attentionCount !== "3" ||
      (held.attentionDuration !== "0.18s" && held.attentionDuration !== "180ms")
    ) {
      fail(CRITERIA.orbMotion, JSON.stringify(held));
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
pass(CRITERIA.orb);
pass(CRITERIA.cards);
pass(CRITERIA.fallback);
pass(CRITERIA.orbMotion);
pass(CRITERIA.brand);
