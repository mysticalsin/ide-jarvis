// FR-13.3: the cost and token HUD is labeled MOCK.
// An empty ledger says "not measured" for call, card, agent, project, and day.
// A stored MOCK line shows that line's tokens and micros and stays unmeasured.
// A line that is not labeled MOCK is refused and its price is not shown.
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { mkdtempSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const scopes = ["call", "card", "agent", "project", "day"];

function fail(message) {
  throw new Error(message);
}

function checked(criterion) {
  console.log(`checked: ${criterion}`);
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

function run(command, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: repoRoot });
    let stderr = "";
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${command} ${args.join(" ")} exited ${code}\n${stderr}`));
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

function banned(text) {
  const names = [
    ["T", "3 Code"],
    ["t", "3code"],
    ["T", "3's"],
    ["T", "3 logo"],
  ].map((parts) => parts.join(""));
  return names.some((name) => text.includes(name));
}

await run("cargo", ["build", "-p", "jarvisd", "--bin", "jarvisd"]);

const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-cost-hud-"));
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
  "pnpm",
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"],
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
  await waitForOk(`http://127.0.0.1:${webPort}/board`);
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`http://127.0.0.1:${webPort}/board?project=jarvis`);
  await page.waitForSelector('[data-cost-hud][data-cost-source="ledger"]');

  const empty = await page.locator("[data-cost-hud]").evaluate((node) => ({
    label: node.getAttribute("data-cost-label"),
    measured: node.getAttribute("data-cost-measured"),
    badge: node.querySelector("[data-cost-badge]")?.textContent ?? "",
    note: node.querySelector("[data-cost-note]")?.textContent ?? "",
    scopes: [...node.querySelectorAll("[data-cost-scope]")].map((item) => ({
      name: item.getAttribute("data-cost-scope"),
      state: item.getAttribute("data-cost-state"),
      value: item.querySelector("[data-cost-scope-value]")?.textContent ?? "",
    })),
    text: node.innerText,
  }));
  if (empty.label !== "MOCK" || empty.badge.trim() !== "MOCK") {
    fail(`empty HUD label ${empty.label} badge ${empty.badge}`);
  }
  if (empty.measured !== "false") fail(`empty HUD measured ${empty.measured}`);
  if (!empty.note.includes("MOCK") || !empty.note.includes("not a provider bill")) {
    fail(`empty HUD note ${empty.note}`);
  }
  if (empty.scopes.length !== scopes.length) fail(`scope count ${empty.scopes.length}`);
  for (const name of scopes) {
    const scope = empty.scopes.find((item) => item.name === name);
    if (!scope || scope.state !== "not-measured" || scope.value !== "not measured") {
      fail(`empty ${name} ${JSON.stringify(scope)}`);
    }
  }
  if (empty.text.includes("$")) fail("empty HUD showed a dollar amount");
  if (banned(empty.text)) fail("upstream editor branding on the cost HUD");
  checked("empty cost HUD is MOCK, unmeasured, and not measured on every scope");

  const ledgerDir = path.join(dataDir, "cost");
  mkdirSync(ledgerDir, { recursive: true });
  const mockLine = {
    label: "MOCK",
    call_id: "call-a",
    card_id: "pty-pool",
    agent_id: "devon",
    project_id: "jarvis",
    org_id: "amaris",
    day: "2026-12-06",
    input_tokens: 3,
    output_tokens: 1,
    cost_micros: 7,
  };
  writeFileSync(path.join(ledgerDir, "jarvis.jsonl"), `${JSON.stringify(mockLine)}\n`);
  await page.reload();
  await page.waitForSelector('[data-cost-scope="call"][data-cost-state="figures"]');
  const filled = await page.locator("[data-cost-hud]").evaluate((node) => ({
    label: node.getAttribute("data-cost-label"),
    measured: node.getAttribute("data-cost-measured"),
    badge: node.querySelector("[data-cost-badge]")?.textContent ?? "",
    values: Object.fromEntries(
      [...node.querySelectorAll("[data-cost-scope]")].map((item) => [
        item.getAttribute("data-cost-scope"),
        item.querySelector("[data-cost-scope-value]")?.textContent ?? "",
      ]),
    ),
  }));
  if (filled.label !== "MOCK" || filled.badge.trim() !== "MOCK" || filled.measured !== "false") {
    fail(`filled HUD lost the MOCK label ${JSON.stringify(filled)}`);
  }
  for (const [name, needle] of [
    ["call", "MOCK · call-a · 4 tokens · 7 micros"],
    ["card", "MOCK · pty-pool · 4 tokens · 7 micros"],
    ["agent", "MOCK · devon · 4 tokens · 7 micros"],
    ["project", "MOCK · jarvis · 4 tokens · 7 micros"],
    ["day", "MOCK · 2026-12-06 · 4 tokens · 7 micros"],
  ]) {
    if (filled.values[name] !== needle) fail(`${name} value ${filled.values[name]}`);
  }
  checked("stored MOCK usage is shown per call, card, agent, project, and day");

  const liveLine = { ...mockLine, label: "live", cost_micros: 999, input_tokens: 100 };
  writeFileSync(path.join(ledgerDir, "jarvis.jsonl"), `${JSON.stringify(liveLine)}\n`);
  await page.reload();
  await page.waitForSelector('[data-cost-hud][data-cost-source="refused"]');
  const refused = await page.locator("[data-cost-hud]").evaluate((node) => ({
    label: node.getAttribute("data-cost-label"),
    measured: node.getAttribute("data-cost-measured"),
    badge: node.querySelector("[data-cost-badge]")?.textContent ?? "",
    note: node.querySelector("[data-cost-note]")?.textContent ?? "",
    text: node.innerText,
    states: [...node.querySelectorAll("[data-cost-scope]")].map((item) =>
      item.getAttribute("data-cost-state"),
    ),
  }));
  if (refused.label !== "MOCK" || refused.badge.trim() !== "MOCK" || refused.measured !== "false") {
    fail(`refused HUD lost the MOCK label ${JSON.stringify(refused)}`);
  }
  if (!refused.note.includes("MOCK") || !refused.note.includes("not measured")) {
    fail(`refused note ${refused.note}`);
  }
  if (refused.states.some((state) => state !== "not-measured")) fail(`refused states ${refused.states}`);
  if (refused.text.includes("999") || refused.text.includes("$")) {
    fail(`refused HUD showed a price ${refused.text}`);
  }
  if (banned(refused.text)) fail("upstream editor branding on the refused HUD");
  checked("a ledger that is not MOCK is refused and its price stays off the HUD");

  await browser.close();
} catch (error) {
  daemon.kill();
  web.kill();
  const message = error instanceof Error ? error.message : String(error);
  console.error(webLog ? `${message}\n${webLog}` : message);
  process.exit(1);
}
daemon.kill();
web.kill();
