import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const eventsPath = path.join(repoRoot, "examples/events.jsonl");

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
      if ((await fetch(url)).ok) return;
    } catch {
      // The server is still starting.
    }
    if (Date.now() - started > 20_000) fail(`timed out waiting for ${url}`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function forbidden(text) {
  const names = ["T3" + " Code", "t3" + "code", "pingdotgg/" + "t3" + "code"];
  return names.find((name) => text.includes(name)) ?? null;
}

async function accessibleName(locator) {
  return locator.evaluate((element) => {
    if (element instanceof HTMLInputElement || element instanceof HTMLSelectElement) {
      const labelled = element.labels?.[0]?.textContent?.replace(/\s+/g, " ").trim();
      return labelled || element.getAttribute("aria-label") || "";
    }
    return "";
  });
}

execFileSync("bash", [path.join(repoRoot, "scripts/check-no-t3-branding.sh")], { stdio: "inherit" });
pass("distributed surfaces pass the branding grep");

const events = readFileSync(eventsPath, "utf8");
const now = events
  .split("\n")
  .filter((line) => line.trim())
  .reduce((max, line) => Math.max(max, JSON.parse(line).ts_ms), 0);

await run("cargo", ["build", "-p", "jarvisd"]);
const apiPort = await freePort();
const webPort = await freePort();
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-a11y-"));
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  env: { ...process.env, JARVIS_ORG_TOKENS: "dev=amaris" },
  stdio: "ignore",
});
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
  const imported = await fetch(`http://127.0.0.1:${apiPort}/v1/projects/jarvis/import`, {
    method: "POST",
    body: events,
  });
  if (!imported.ok) fail(`import failed: ${imported.status} ${await imported.text()}`);
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${webPort}/board`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const origin = `http://127.0.0.1:${webPort}`;
  await page.route("**/v1/projects/**/board**", async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const tickets = Array.isArray(body.factory_tickets) ? body.factory_tickets : [];
    if (!tickets.some((ticket) => ticket.id === "a11y-labels")) {
      tickets.push({ id: "a11y-labels", version: "v1", status: "ready" });
    }
    body.factory_tickets = tickets;
    await route.fulfill({ json: body });
  });

  await page.goto(
    `${origin}/board?project=jarvis&now=${now}&stream=${encodeURIComponent(`ws://127.0.0.1:${apiPort}`)}`,
  );
  await page.waitForSelector('[data-open-card="pty-pool"]');
  if ((await page.title()) !== "Board") fail(`board document title ${await page.title()}`);
  const boardText = await page.locator("body").innerText();
  const boardBrand = forbidden(boardText);
  if (boardBrand) fail(`upstream editor branding on the board: ${boardBrand}`);

  await page.keyboard.press("Tab");
  const first = await page.evaluate(() => document.activeElement?.className ?? "");
  if (!String(first).includes("skip-link")) fail(`first tab stop was ${first}`);
  const ring = await page.evaluate(() => {
    const style = getComputedStyle(document.activeElement);
    return { width: style.outlineWidth, line: style.outlineStyle, color: style.outlineColor };
  });
  if (ring.width !== "2px" || ring.line !== "solid" || ring.color !== "rgb(76, 168, 232)") {
    fail(`focus ring ${JSON.stringify(ring)}`);
  }
  pass("chrome: keyboard focus shows a 2px accent outline");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => document.activeElement?.id === "main");
  pass("board: skip link is first in tab order and moves focus to the board");

  const tone = await page.locator('[data-lane="needs_you"] [data-card-id="pty-pool"]').getAttribute("data-tone");
  const toneLabel = (
    (await page.locator('[data-lane="needs_you"] [data-card-id="pty-pool"] [data-tone-label]').textContent()) ?? ""
  ).trim();
  if (tone !== "wait" || toneLabel.toLowerCase() !== "needs you") fail(`tone text ${tone} ${toneLabel}`);
  pass("board: card tone is named in text");

  const live = await page.locator("[data-stream]").getAttribute("aria-live");
  if (live !== "polite") fail(`stream live region ${live}`);
  pass("board: the event stream is a polite live region");

  await page.locator('[data-open-card="pty-pool"]').focus();
  await page.keyboard.press("Enter");
  await page.waitForSelector('[data-inspector="pty-pool"]');
  pass("board: card title is a button and Enter opens the inspector");

  await page.locator('[data-tab="terminal"]').focus();
  await page.keyboard.press("ArrowRight");
  await page.waitForFunction(
    () => document.querySelector('[role="tab"][aria-selected="true"]')?.getAttribute("data-tab") === "diff",
  );
  const controls = await page.locator('[data-tab="diff"]').getAttribute("aria-controls");
  const panelRole = await page.locator(`#${controls}`).getAttribute("role");
  if (panelRole !== "tabpanel") fail(`diff tab controls ${controls} role ${panelRole}`);
  pass("board: inspector tabs expose tab semantics and arrow keys change the panel");

  await page.keyboard.press("Escape");
  await page.waitForFunction(() => document.activeElement?.getAttribute("data-open-card") === "pty-pool");
  const openInspectors = await page.locator('[data-inspector]:not([data-inspector="closed"])').count();
  if (openInspectors !== 0) fail("inspector stayed open after Escape");
  const resting = ((await page.locator('[data-empty="inspector"]').innerText()) ?? "").trim();
  if (resting !== "Select a card") fail(`inspector did not return to rest (${resting})`);
  pass("board: Escape closes the inspector and restores focus to the card");

  await page.keyboard.press("n");
  await page.waitForSelector("[data-new-idea]");
  const ideaFocused = await page.evaluate(() => document.activeElement?.getAttribute("data-idea-title") === "");
  if (!ideaFocused) fail("new idea field did not take focus");
  await page.locator("[data-idea-title]").fill("a11y labels");
  await page.locator("[data-new-idea] button").click();
  await page.waitForSelector('[data-card-id="a11y-labels"] [data-spec-ref]');
  await page.waitForSelector('[data-factory-status-value="a11y-labels"]');
  const names = {
    spec: await accessibleName(page.locator('[data-spec-ref="a11y-labels"]')),
    paths: await accessibleName(page.locator('[data-touched-paths="a11y-labels"]')),
    size: await accessibleName(page.locator('[data-spec-size="a11y-labels"]')),
    factory: await accessibleName(page.locator('[data-factory-status-value="a11y-labels"]')),
  };
  if (names.spec !== "Spec reference" || names.paths !== "Touched paths" || names.size !== "Size") {
    fail(`idea field names ${JSON.stringify(names)}`);
  }
  if (names.factory !== "Factory status") fail(`factory status name ${names.factory}`);
  pass("board: spec, touched paths, size, and factory status fields have accessible names");

  await page.locator('[data-approve-spec="a11y-labels"]').focus();
  await page.keyboard.press("Enter");
  await page.waitForSelector("[data-command-error]");
  const alertRole = await page.locator("[data-command-error]").getAttribute("role");
  const alertText = (await page.locator("[data-command-error]").innerText()) ?? "";
  if (alertRole !== "alert" || !alertText.includes("spec file not found")) {
    fail(`command alert role=${alertRole} text=${alertText}`);
  }
  pass("board: a failed command is an alert");

  await page.goto(`${origin}/control?project=jarvis&fixture=mock`);
  await page.waitForSelector('[data-mock="control"]');
  if ((await page.title()) !== "Control Room") fail(`control title ${await page.title()}`);
  const controlBanner = (await page.locator('[data-mock="control"]').innerText()) ?? "";
  if (!controlBanner.includes("MOCK") || !controlBanner.toLowerCase().includes("no pty")) {
    fail(`control banner ${controlBanner}`);
  }
  const controlBrand = forbidden((await page.locator("body").innerText()) ?? "");
  if (controlBrand) fail(`upstream editor branding in control: ${controlBrand}`);
  const current = await page.locator('[data-rail] a[href*="/control"]').getAttribute("aria-current");
  if (current !== "page") fail(`control nav current ${current}`);
  const waitingText = (await page.locator('[data-session="pty-auth"]').innerText()) ?? "";
  for (const part of ["jarvis", "auth-fix", "devon-2", "agent", "Waiting for input"]) {
    if (!waitingText.includes(part)) fail(`waiting session missing ${part}: ${waitingText}`);
  }
  pass("control: MOCK list names project, card, agent, owner, and waiting state in text");

  const searchName = await accessibleName(page.locator("[data-session-search]"));
  if (!searchName.toLowerCase().includes("search scrollback")) fail(`search name ${searchName}`);
  await page.locator("[data-session-search]").fill("notes");
  await page.waitForFunction(() => document.querySelectorAll("[data-session]").length === 1);
  const filtered = await page.locator("[data-session]").getAttribute("data-session");
  if (filtered !== "pty-notes") fail(`search kept ${filtered}`);
  await page.locator("[data-session-search]").fill("");
  await page.locator("[data-waiting-only]").click();
  await page.waitForFunction(() => document.querySelectorAll("[data-session]").length === 1);
  if ((await page.locator("[data-session]").getAttribute("data-state")) !== "waiting") {
    fail("waiting filter kept a session that is not waiting");
  }
  pass("control: search has a label and filters the session list");

  await page.locator("[data-waiting-only]").click();
  await page.waitForFunction(() => document.querySelectorAll("[data-session]").length === 3);
  await page.locator('[data-session="pty-auth"]').focus();
  await page.keyboard.press("ArrowDown");
  await page.waitForFunction(
    () => document.querySelector('[role="option"][aria-selected="true"]')?.getAttribute("data-session") === "pty-pool",
  );
  const scrollback = (await page.locator("[data-scrollback]").innerText()) ?? "";
  if (!scrollback.includes("MOCK") || !scrollback.includes("portable-pty")) fail(`scrollback ${scrollback}`);
  pass("control: arrow keys move the session selection and the detail stays marked MOCK");

  await page.goto(`${origin}/studio?project=jarvis&fixture=mock`);
  await page.waitForSelector('[data-mock="studio"]');
  if ((await page.title()) !== "Harness Studio") fail(`studio title ${await page.title()}`);
  const studioBanner = (await page.locator('[data-mock="studio"]').innerText()) ?? "";
  if (!studioBanner.includes("MOCK") || !studioBanner.toLowerCase().includes("not measured")) {
    fail(`studio banner ${studioBanner}`);
  }
  const studioBrand = forbidden((await page.locator("body").innerText()) ?? "");
  if (studioBrand) fail(`upstream editor branding in studio: ${studioBrand}`);
  const caption = (await page.locator("caption").innerText()) ?? "";
  if (!caption.includes("MOCK") || !caption.toLowerCase().includes("not measured")) fail(`caption ${caption}`);
  const cell = (await page.locator('[data-eval="gate-fail"] td').first().innerText()) ?? "";
  if (cell.trim() !== "not measured") fail(`eval cell ${cell}`);
  pass("studio: MOCK harness eval table names cases and does not invent measurements");

  const before = (await page.locator("[data-harness-diff]").innerText()) ?? "";
  if (!before.includes("--- 1.0.0") || !before.includes("+++ 1.1.0-rc")) fail(`initial diff ${before}`);
  await page.locator('[data-version-group="to"] [aria-checked="true"]').focus();
  await page.keyboard.press("ArrowUp");
  await page.waitForFunction(() => (document.querySelector("[data-harness-diff]")?.textContent ?? "").includes("Versions match"));
  pass("studio: arrow keys move the version radios and update the text diff");

  if (!(await page.locator("[data-promote]").isDisabled())) fail("promote was enabled on the fixture");
  if (!(await page.locator("[data-rollback]").isDisabled())) fail("rollback was enabled on the fixture");
  const reason = (await page.locator("#promote-reason").innerText()) ?? "";
  if (!reason.includes("MOCK") || !reason.toLowerCase().includes("human approval")) fail(`promote reason ${reason}`);
  pass("studio: promote and roll back stay disabled on the MOCK fixture");

  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`${origin}/control?project=jarvis&fixture=mock`);
  await page.waitForSelector("[data-session-list]");
  const motion = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--motion-card").trim());
  if (motion !== "0ms") fail(`reduced motion token ${motion}`);
  if ((await page.locator("[data-session]").count()) !== 3) fail("control list missing under reduced motion");
  pass("surfaces: reduced motion zeroes card motion and the control list stays usable");

  await browser.close();
} finally {
  daemon.kill();
  web.kill();
}
