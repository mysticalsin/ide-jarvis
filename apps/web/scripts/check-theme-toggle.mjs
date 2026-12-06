/**
 * Theme toggle depth.
 * Each PASS line is an acceptance criterion. Design-system colors are the
 * DESIGN_SYSTEM.md table. Hover and scrollbar values are the depth tokens.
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
  surfaces: "Theme toggle is on the board, factory, control room, registry, and universe prep",
  switch: "Toggle switches the document to the DESIGN_SYSTEM.md light tokens and back to dark",
  persist: "The choice persists across reload and the next route",
  depth: "Hover, sheen, and scrollbar surfaces follow the theme instead of a fixed dark paint",
  terminal: "Terminal palette follows the theme through the same binder the board and control room use",
  editors: "Benchmark editors keep the measured dark theme while the surrounding chrome follows the toggle",
  mock: "Universe prep keeps its MOCK label",
  brand: "Distributed surfaces contain no upstream editor branding",
};

const DARK = {
  bg: "#050508",
  ink: "#e6ebf0",
  accent: "#4ca8e8",
  line: "#1c222c",
  hover: "#10141c",
  buttonHover: "#161b24",
};

const LIGHT = {
  bg: "#f4f6f8",
  ink: "#16202b",
  accent: "#1f5fa8",
  line: "#d5dde3",
  hover: "#e7edf2",
  buttonHover: "#e3e9ee",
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
      if (Date.now() - started > 20_000) fail(CRITERIA.surfaces, `timed out waiting for ${url}`);
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  })();
}

const css = readFileSync(path.join(webRoot, "src/styles.css"), "utf8");
const toggleSource = readFileSync(path.join(webRoot, "src/theme/toggle.ts"), "utf8");
const inspector = readFileSync(path.join(webRoot, "src/board/Inspector.tsx"), "utf8");
const control = readFileSync(path.join(webRoot, "src/control/ControlRoom.tsx"), "utf8");
const codeMirror = readFileSync(path.join(webRoot, "src/editors/CodeMirrorPane.tsx"), "utf8");
const monaco = readFileSync(path.join(webRoot, "src/editors/MonacoPane.tsx"), "utf8");

const lightAt = css.indexOf('html[data-theme="light"]');
const motionAt = css.indexOf("prefers-reduced-motion");
if (lightAt < 0 || motionAt < lightAt) fail(CRITERIA.depth, "light theme block is missing");
const rootCss = css.slice(0, lightAt);
const lightCss = css.slice(lightAt, motionAt);
if (!hasDecl(rootCss, "--app-theme-hover", DARK.hover) || !hasDecl(lightCss, "--app-theme-hover", LIGHT.hover)) {
  fail(CRITERIA.depth, "hover tokens are not split by theme");
}
if (
  !hasDecl(rootCss, "--app-theme-button-hover", DARK.buttonHover) ||
  !hasDecl(lightCss, "--app-theme-button-hover", LIGHT.buttonHover)
) {
  fail(CRITERIA.depth, "button hover tokens are not split by theme");
}
if (!css.includes("background: var(--hover);") || !css.includes("background: var(--button-hover);")) {
  fail(CRITERIA.depth, "card or button hover still uses a fixed paint");
}
if (!css.includes("scrollbar-color: var(--scrollbar)")) {
  fail(CRITERIA.depth, "scrollbars still use a fixed paint");
}
if (css.includes("background: #161b24") || css.includes("background: #10141c")) {
  fail(CRITERIA.depth, "fixed dark hover hex is still a paint rule");
}

if (!inspector.includes("bindTerminalTheme(") || !inspector.includes("terminalPalette(currentAppearance())")) {
  fail(CRITERIA.terminal, "board inspector terminal does not bind the theme palette");
}
if (!control.includes("bindTerminalTheme(") || !control.includes("terminalPalette(currentAppearance())")) {
  fail(CRITERIA.terminal, "control room terminal does not bind the theme palette");
}
if (inspector.includes("#050508") || control.includes("#050508")) {
  fail(CRITERIA.terminal, "a terminal still hardcodes the dark canvas");
}
if (!toggleSource.includes('THEME_STORAGE_KEY = "jarvis.theme"')) {
  fail(CRITERIA.persist, "theme storage key is missing");
}
if (!codeMirror.includes('theme: "dark"') || !codeMirror.includes("does not restyle this editor")) {
  fail(CRITERIA.editors, "CodeMirror benchmark theme changed");
}
if (!monaco.includes('theme: "vs-dark"') || !monaco.includes("does not restyle this editor")) {
  fail(CRITERIA.editors, "Monaco benchmark theme changed");
}
const monacoCreate = monaco.slice(monaco.indexOf("monaco.editor.create"));
if (!monacoCreate.includes('theme: "vs-dark"')) {
  fail(CRITERIA.editors, "Monaco create() no longer uses the measured vs-dark theme");
}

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
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    const origin = `http://127.0.0.1:${port}`;

    async function appearance() {
      return page.evaluate(() => ({
        theme: document.documentElement.dataset.theme ?? "",
        themeId: document.documentElement.dataset.themeId ?? "",
        terminalBg: document.documentElement.dataset.terminalBg ?? "",
        terminalFg: document.documentElement.dataset.terminalFg ?? "",
        terminalCursor: document.documentElement.dataset.terminalCursor ?? "",
        terminalSelection: document.documentElement.dataset.terminalSelection ?? "",
        body: getComputedStyle(document.body).backgroundColor,
        toggles: document.querySelectorAll("[data-theme-toggle]").length,
        label: document.querySelector("[data-theme-toggle]")?.textContent?.trim() ?? "",
        stored: localStorage.getItem("jarvis.theme"),
      }));
    }

    async function painted(token) {
      return page.evaluate((name) => {
        const probe = document.createElement("div");
        probe.style.backgroundColor = `var(${name})`;
        document.body.appendChild(probe);
        const value = getComputedStyle(probe).backgroundColor;
        probe.remove();
        return value;
      }, token);
    }

    async function hoverPaint(build) {
      await page.evaluate(build);
      await page.hover("[data-probe]");
      const color = await page.evaluate(() => {
        const node = document.querySelector("[data-probe]");
        return node ? getComputedStyle(node).backgroundColor : "";
      });
      await page.evaluate(() => {
        document.querySelector("[data-probe-host]")?.remove();
      });
      return color;
    }

    const cardProbe = () => {
      const host = document.createElement("div");
      host.dataset.probeHost = "";
      const card = document.createElement("div");
      card.className = "card";
      card.dataset.probe = "";
      card.style.width = "220px";
      card.style.height = "48px";
      host.style.position = "fixed";
      host.style.left = "420px";
      host.style.top = "80px";
      host.style.zIndex = "20";
      host.append(card);
      document.body.append(host);
    };

    const buttonProbe = () => {
      const host = document.createElement("header");
      host.className = "topbar";
      host.dataset.probeHost = "";
      host.style.position = "fixed";
      host.style.left = "420px";
      host.style.top = "160px";
      host.style.zIndex = "20";
      const button = document.createElement("button");
      button.type = "button";
      button.dataset.probe = "";
      button.textContent = "Probe";
      host.append(button);
      document.body.append(host);
    };

    const routes = [
      ["/board?project=jarvis", "Board"],
      ["/factory?project=jarvis", "Factory"],
      ["/control-room", "Control Room"],
      ["/registry", "Runtime registry"],
      ["/universe?universe=1", "Universe and Brain"],
    ];
    for (const [route, title] of routes) {
      await page.goto(`${origin}${route}`);
      await page.waitForSelector("[data-theme-toggle]");
      const h1 = await page.locator("h1").first().innerText();
      const count = await page.locator("[data-theme-toggle]").count();
      if (h1 !== title || count !== 1) {
        fail(CRITERIA.surfaces, `${route} h1=${h1} toggles=${count}`);
      }
    }

    const banner = await page.locator("[data-banner='stub']").innerText();
    const toggleText = await page.locator("[data-theme-toggle]").innerText();
    if (!banner.includes("MOCK")) fail(CRITERIA.mock, banner);
    if (toggleText.includes("MOCK")) fail(CRITERIA.mock, `toggle labeled ${toggleText}`);

    await page.goto(`${origin}/board?project=jarvis`);
    await page.waitForSelector("[data-theme-toggle]");
    await page.evaluate(() => localStorage.removeItem("jarvis.theme"));
    await page.reload();
    await page.waitForSelector("[data-theme-toggle]");
    const booted = await appearance();
    if (booted.theme !== "dark" || booted.themeId !== "astrocortex" || booted.stored !== null) {
      fail(CRITERIA.switch, `boot ${JSON.stringify(booted)}`);
    }
    if (!sameColor(booted.body, DARK.bg) || booted.terminalBg !== DARK.bg) {
      fail(CRITERIA.switch, `dark boot paint ${booted.body} ${booted.terminalBg}`);
    }

    await page.evaluate(async () => {
      const mod = await import("/src/theme/terminal.ts");
      const probe = { options: {} };
      window.__terminalProbe = probe;
      window.__unbindTerminal = mod.bindTerminalTheme(probe);
    });
    const boundDark = await page.evaluate(() => window.__terminalProbe.options.theme);
    if (
      boundDark.background !== DARK.bg ||
      boundDark.foreground !== DARK.ink ||
      boundDark.cursor !== DARK.accent ||
      boundDark.selectionBackground !== DARK.line
    ) {
      fail(CRITERIA.terminal, `dark binder ${JSON.stringify(boundDark)}`);
    }

    const darkCard = await hoverPaint(cardProbe);
    const darkButton = await hoverPaint(buttonProbe);
    const darkScroll = await painted("--scrollbar");
    if (!sameColor(darkCard, DARK.hover)) fail(CRITERIA.depth, `dark card hover ${darkCard}`);
    if (!sameColor(darkButton, DARK.buttonHover)) fail(CRITERIA.depth, `dark button hover ${darkButton}`);
    if (!sameColor(darkScroll, "#ffffff")) fail(CRITERIA.depth, `dark scrollbar ${darkScroll}`);

    await page.locator("[data-theme-toggle]").click();
    const lit = await appearance();
    if (lit.theme !== "light" || lit.themeId !== "astrocortex" || lit.label !== "Light" || lit.stored !== "light") {
      fail(CRITERIA.switch, `light ${JSON.stringify(lit)}`);
    }
    if (!sameColor(lit.body, LIGHT.bg) || lit.terminalBg !== LIGHT.bg || lit.terminalFg !== LIGHT.ink) {
      fail(CRITERIA.switch, `light paint ${JSON.stringify(lit)}`);
    }
    if (lit.terminalCursor !== LIGHT.accent || lit.terminalSelection !== LIGHT.line) {
      fail(CRITERIA.terminal, `light palette ${JSON.stringify(lit)}`);
    }
    const boundLight = await page.evaluate(() => window.__terminalProbe.options.theme);
    if (
      boundLight.background !== LIGHT.bg ||
      boundLight.foreground !== LIGHT.ink ||
      boundLight.cursor !== LIGHT.accent ||
      boundLight.selectionBackground !== LIGHT.line
    ) {
      fail(CRITERIA.terminal, `light binder ${JSON.stringify(boundLight)}`);
    }
    const lightCard = await hoverPaint(cardProbe);
    const lightButton = await hoverPaint(buttonProbe);
    const lightScroll = await painted("--scrollbar");
    if (!sameColor(lightCard, LIGHT.hover)) fail(CRITERIA.depth, `light card hover ${lightCard}`);
    if (!sameColor(lightButton, LIGHT.buttonHover)) fail(CRITERIA.depth, `light button hover ${lightButton}`);
    if (!sameColor(lightScroll, "#16202b")) fail(CRITERIA.depth, `light scrollbar ${lightScroll}`);

    await page.reload();
    await page.waitForSelector("[data-theme-toggle]");
    const kept = await appearance();
    if (kept.theme !== "light" || kept.stored !== "light" || !sameColor(kept.body, LIGHT.bg)) {
      fail(CRITERIA.persist, `reload ${JSON.stringify(kept)}`);
    }
    await page.goto(`${origin}/factory?project=jarvis`);
    await page.waitForSelector("[data-theme-toggle]");
    const factory = await appearance();
    if (factory.theme !== "light" || factory.toggles !== 1 || !sameColor(factory.body, LIGHT.bg)) {
      fail(CRITERIA.persist, `factory ${JSON.stringify(factory)}`);
    }
    await page.locator("[data-theme-toggle]").click();
    await page.goto(`${origin}/control-room`);
    await page.waitForSelector("[data-theme-toggle]");
    const room = await appearance();
    if (room.theme !== "dark" || room.stored !== "dark" || !sameColor(room.body, DARK.bg)) {
      fail(CRITERIA.persist, `control room ${JSON.stringify(room)}`);
    }

    async function editorStays(route, selector) {
      await page.goto(`${origin}${route}`);
      await page.waitForSelector(selector, { timeout: 30_000 });
      await page.waitForSelector("[data-theme-toggle]");
      const before = await page.evaluate((sel) => {
        const editor = document.querySelector(sel);
        return {
          editor: editor ? getComputedStyle(editor).backgroundColor : "",
          body: getComputedStyle(document.body).backgroundColor,
          theme: document.documentElement.dataset.theme ?? "",
        };
      }, selector);
      await page.locator("[data-theme-toggle]").click();
      const after = await page.evaluate((sel) => {
        const editor = document.querySelector(sel);
        return {
          editor: editor ? getComputedStyle(editor).backgroundColor : "",
          body: getComputedStyle(document.body).backgroundColor,
          theme: document.documentElement.dataset.theme ?? "",
        };
      }, selector);
      if (!before.editor || before.editor !== after.editor) {
        fail(CRITERIA.editors, `${route} editor ${before.editor} -> ${after.editor}`);
      }
      if (before.theme === after.theme || sameColor(after.body, before.theme === "dark" ? DARK.bg : LIGHT.bg)) {
        fail(CRITERIA.editors, `${route} chrome did not follow the toggle ${JSON.stringify({ before, after })}`);
      }
      if (sameColor(after.editor, after.theme === "light" ? LIGHT.bg : DARK.bg) && sameColor(after.editor, after.body)) {
        fail(CRITERIA.editors, `${route} editor followed the chrome ${after.editor}`);
      }
    }

    await editorStays("/codemirror?lines=1", ".cm-editor");
    await editorStays("/monaco?lines=1", ".monaco-editor");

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

pass(CRITERIA.surfaces);
pass(CRITERIA.switch);
pass(CRITERIA.persist);
pass(CRITERIA.depth);
pass(CRITERIA.terminal);
pass(CRITERIA.editors);
pass(CRITERIA.mock);
pass(CRITERIA.brand);
