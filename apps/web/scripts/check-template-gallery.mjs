import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

// Acceptance criteria named in the assertions below:
// - /factory/templates lists the five FR-5.5 templates from GET /v1/factory/templates
// - Search filters by template name and by node title
// - Seven-agent chain, Bug fix loop, Spec to PR (OpenSpec), and Spec to PR (Spec Kit) show MOCK
// - Software factory 12-stage is shipped and its card does not show MOCK
// - Selecting a template shows its nodes, and the 12-stage QA failure edge returns to build
// - The shipped template links to the live factory canvas
// - The gallery does not write events
// - A narrow viewport still lists the five templates
// - The distributed surface has no upstream editor branding

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const NAMES = [
  "Software factory 12-stage",
  "Seven-agent chain",
  "Bug fix loop",
  "Spec to PR (OpenSpec)",
  "Spec to PR (Spec Kit)",
];
const MOCK_IDS = [
  "seven-agent-chain",
  "bug-fix-loop",
  "spec-to-pr-openspec",
  "spec-to-pr-spec-kit",
];
const BRAND_NEEDLES = [
  ["T", "3", " Code"].join(""),
  ["T", "3", "'s"].join(""),
  ["t", "3", "code"].join(""),
  ["T", "3", " logo"].join(""),
  ["T", "3", " name"].join(""),
  ["pingdotgg/", "t", "3", "code"].join(""),
];

function fail(message) {
  console.error(message);
  process.exit(1);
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
    if (Date.now() - started > 30_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

await run("cargo", ["build", "-p", "jarvisd"]);
const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-template-gallery-"));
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
  ["exec", "vite", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort", "--bypass-lock"],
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
  const api = await fetch(`http://127.0.0.1:${apiPort}/v1/factory/templates`);
  if (!api.ok) fail(`GET /v1/factory/templates returned ${api.status}`);
  const catalog = await api.json();
  const names = catalog.map((item) => item.name);
  if (JSON.stringify(names) !== JSON.stringify(NAMES)) {
    fail(`gallery names ${names.join(" | ")}`);
  }
  const shipped = catalog.find((item) => item.id === "software-factory-12-stage");
  if (!shipped || shipped.availability !== "shipped" || shipped.nodes.length !== 12) {
    fail("software factory 12-stage must be the shipped twelve-node template");
  }
  for (const id of MOCK_IDS) {
    const item = catalog.find((entry) => entry.id === id);
    if (!item || item.availability !== "mock" || !item.note.includes("MOCK")) {
      fail(`${id} must be a mock definition`);
    }
  }
  const catalogText = JSON.stringify(catalog);
  if (catalogText.includes('"tokens"') || catalogText.includes('"cost"')) {
    fail("gallery payload invented tokens or cost");
  }

  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([
    waitForOk(`http://127.0.0.1:${webPort}/factory/templates`),
    viteDied,
  ]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const posts = [];
  page.on("request", (request) => {
    if (request.method() === "POST") posts.push(request.url());
  });

  await page.goto(`http://127.0.0.1:${webPort}/factory/templates?project=jarvis`);
  await page.waitForSelector("[data-template-gallery] [data-template-id]");
  const visible = await page.locator("[data-template-id]").count();
  if (visible !== 5) fail(`expected 5 templates, saw ${visible}`);
  for (const name of NAMES) {
    const text = await page.locator("[data-template-gallery]").innerText();
    if (!text.includes(name)) fail(`missing template name ${name}`);
  }

  const shippedCard = page.locator('[data-template-id="software-factory-12-stage"]');
  if ((await shippedCard.getAttribute("data-availability")) !== "shipped") {
    fail("12-stage card is not marked shipped");
  }
  if ((await shippedCard.innerText()).includes("MOCK")) {
    fail("shipped template card is labeled MOCK");
  }
  const shippedDetail = await page.locator("[data-inspector]").innerText();
  if (shippedDetail.includes("MOCK")) fail("shipped template detail is labeled MOCK");
  const canvasLink = page.locator("[data-inspector] a");
  const href = await canvasLink.getAttribute("href");
  if (href !== "/factory?project=jarvis") fail(`canvas link ${href}`);
  const qaReturn = page.locator('[data-edges] [data-from="qa"][data-to="build"][data-kind="fail"]');
  if ((await qaReturn.count()) !== 1) fail("QA failure edge back to build is missing");

  for (const id of MOCK_IDS) {
    const card = page.locator(`[data-template-id="${id}"]`);
    if ((await card.getAttribute("data-availability")) !== "mock") fail(`${id} availability`);
    if (!(await card.innerText()).includes("MOCK")) fail(`${id} card does not show MOCK`);
  }

  await page.locator('[data-template-id="seven-agent-chain"]').click();
  await page.waitForSelector('[data-selected-template="seven-agent-chain"]');
  const nodeCount = await page.locator("[data-gallery-node]").count();
  if (nodeCount !== 7) fail(`seven-agent chain shows ${nodeCount} nodes`);
  if (!(await page.locator("[data-inspector]").innerText()).includes("MOCK")) {
    fail("seven-agent chain detail does not show MOCK");
  }

  await page.locator("[data-template-search]").fill("Researcher");
  await page.waitForFunction(
    () => document.querySelector("[data-visible-count]")?.getAttribute("data-visible-count") === "1",
  );
  if ((await page.locator("[data-template-id]").count()) !== 1) fail("node-title search");
  if ((await page.locator('[data-template-id="seven-agent-chain"]').count()) !== 1) {
    fail("Researcher search did not keep the seven-agent chain");
  }

  await page.locator("[data-template-search]").fill("Bug fix");
  await page.waitForFunction(
    () => document.querySelector("[data-visible-count]")?.getAttribute("data-visible-count") === "1",
  );
  if ((await page.locator('[data-template-id="bug-fix-loop"]').count()) !== 1) {
    fail("name search did not keep the bug fix loop");
  }

  await page.locator("[data-template-search]").fill("zzzz-no-match");
  await page.waitForSelector("[data-empty-gallery]");
  if ((await page.locator("[data-template-id]").count()) !== 0) fail("empty search still lists cards");

  await page.locator("[data-template-search]").fill("");
  await page.waitForFunction(
    () => document.querySelector("[data-visible-count]")?.getAttribute("data-visible-count") === "5",
  );

  await page.setViewportSize({ width: 390, height: 800 });
  if ((await page.locator("[data-template-id]").count()) !== 5) {
    fail("narrow viewport dropped a template");
  }

  const bodyText = await page.locator("body").innerText();
  if (BRAND_NEEDLES.some((needle) => bodyText.includes(needle))) {
    fail("upstream editor branding rendered in the template gallery");
  }
  if (posts.length !== 0) fail(`gallery issued POST ${posts.join(" ")}`);

  await browser.close();
  console.log("template gallery lists five templates; mock entries are labeled MOCK");
} finally {
  daemon.kill("SIGTERM");
  web.kill("SIGTERM");
}
