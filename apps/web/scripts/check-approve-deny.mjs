import { spawn, spawnSync } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function fail(message) {
  throw new Error(message);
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

const claudeProbe = spawnSync("bash", ["-lc", "command -v claude || true"], { encoding: "utf8" });
const claudePath = (claudeProbe.stdout ?? "").trim();
console.log(`claude path probe: ${JSON.stringify(claudePath)}`);
if (claudePath === "") {
  console.log("claude is not on PATH. A real permission prompt cannot be approved from this stub.");
} else {
  console.log("claude is on PATH. This stub still does not approve a real permission prompt.");
}

const unit = spawnSync(process.execPath, ["--experimental-strip-types", "src/needs/acceptance.test.ts"], {
  cwd: webRoot,
  stdio: "inherit",
});
if (unit.status !== 0) fail(`approve/deny acceptance checks exited ${unit.status}`);

const port = await freePort();
const web = spawn("pnpm", ["exec", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort"], {
  cwd: webRoot,
  stdio: ["ignore", "pipe", "pipe"],
});
let webLog = "";
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

const forbidden = [
  ["T3", " Code"],
  ["T3", "'s"],
  ["t3", "co", "de"],
  ["T3", " logo"],
  ["T3", " name"],
  ["pingdotgg/", "t3", "co", "de"],
].map((parts) => parts.join(""));

try {
  const viteDied = new Promise((_, reject) => {
    web.on("exit", (code) => reject(new Error(`vite exited ${code}\n${webLog}`)));
  });
  await Promise.race([waitForOk(`http://127.0.0.1:${port}/`), viteDied]);

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const calls = [];
  page.on("request", (request) => {
    const url = request.url();
    if (url.includes("/v1/")) calls.push(url);
  });

  await page.goto(`http://127.0.0.1:${port}/`);
  const homeLink = await page.locator('a[href="/approve-deny"]').innerText();
  if (!homeLink.includes("MOCK")) fail(`home link is missing the MOCK label (${homeLink})`);

  await page.goto(`http://127.0.0.1:${port}/approve-deny`);
  await page.waitForSelector('[data-story="US-014"]');
  const banner = (await page.locator("[data-banner]").innerText()) ?? "";
  if (!banner.includes("MOCK") || !banner.includes("BLOCKED") || !banner.includes("Stage 2 prep")) {
    fail(`banner ${banner}`);
  }
  if ((await page.locator("[data-story-passes]").first().getAttribute("data-story-passes")) !== "false") {
    fail("page claims the story passes");
  }
  const reason = (await page.locator("[data-blocked-reason]").innerText()) ?? "";
  if (!reason.includes("Claude Code") || !reason.includes("cannot be approved")) {
    fail(`blocked reason ${reason}`);
  }

  const waiting = page.locator('[data-mock-card="waiting"]');
  const request = (await waiting.locator("[data-needs-request]").innerText()) ?? "";
  if (!request.includes("MOCK") || !request.includes("not a Claude Code permission prompt")) {
    fail(`request ${request}`);
  }
  for (const action of ["approve", "deny", "reply"]) {
    if ((await waiting.locator(`[data-action="${action}"]`).count()) !== 1) fail(`missing ${action}`);
  }
  if ((await waiting.locator("[data-action-result]").getAttribute("data-action-result")) !== "idle") {
    fail("waiting card already sent an answer");
  }

  await waiting.locator('[data-action="approve"]').click();
  const approved = waiting.locator('[data-action-result=""]');
  await approved.waitFor();
  const approvedText = (await approved.innerText()) ?? "";
  if (approvedText !== "MOCK. Approval was not sent. agent_resumed was not emitted.") {
    fail(`approve result ${approvedText}`);
  }
  if ((await approved.getAttribute("data-event-emitted")) !== "false") fail("approve emitted an event");
  if ((await approved.getAttribute("data-sidecar-called")) !== "false") fail("approve called the sidecar");
  if ((await approved.getAttribute("data-agent-resumed")) !== "false") fail("approve claimed agent_resumed");
  if ((await approved.getAttribute("data-lane-changed")) !== "false") fail("approve moved a lane");
  if ((await approved.getAttribute("data-story-passes")) !== "false") fail("approve set passes");

  await waiting.locator('[data-action="deny"]').click();
  const denied = (await waiting.locator('[data-action-result=""]').innerText()) ?? "";
  if (denied !== "MOCK. Denial was not sent. No event was emitted.") fail(`deny result ${denied}`);

  await waiting.locator("[data-reply-text]").fill("use the sandbox");
  await waiting.locator('[data-action="reply"]').click();
  const replied = (await waiting.locator('[data-action-result=""]').innerText()) ?? "";
  if (replied !== "MOCK. Reply was not sent. No event was emitted. Reply text stayed on this screen.") {
    fail(`reply result ${replied}`);
  }
  if (replied.includes("use the sandbox")) fail("reply result echoed the draft as if it were sent");

  const exited = page.locator('[data-mock-card="exited"]');
  if ((await exited.getAttribute("data-stub")) !== "MOCK") fail("exited card is missing MOCK");
  await exited.locator('[data-action="approve"]').click();
  const exitedText = (await exited.locator('[data-action-result=""]').innerText()) ?? "";
  if (exitedText !== "agent no longer running") fail(`exited result ${exitedText}`);
  if ((await exited.locator('[data-action-result=""]').getAttribute("data-event-emitted")) !== "false") {
    fail("exited approve emitted an event");
  }

  const statuses = await page.locator("[data-criterion]").evaluateAll((nodes) =>
    nodes.map((node) => ({
      id: node.getAttribute("data-criterion"),
      status: node.getAttribute("data-status"),
      text: node.textContent ?? "",
    })),
  );
  const expected = [
    ["buttons", "stub", "Needs-you cards show the request text and Approve, Deny, Reply buttons"],
    [
      "approve-resumed",
      "unmet",
      "Given Approve, When clicked, Then the approval is sent to the agent through the sidecar and agent_resumed is emitted",
    ],
    [
      "exited",
      "stub",
      "Given the agent already exited, When Approve is clicked, Then the UI shows `agent no longer running` and no event is emitted",
    ],
    ["web-gate", "gate", "pnpm typecheck && pnpm test pass"],
    [
      "browser-claude",
      "blocked",
      "Verify in the browser: approve a real Claude Code permission prompt and see the card return to its previous lane",
    ],
  ];
  if (statuses.length !== expected.length) fail(`criterion count ${statuses.length}`);
  for (let i = 0; i < expected.length; i += 1) {
    const row = statuses[i];
    const want = expected[i];
    if (!row || row.id !== want[0] || row.status !== want[1] || !row.text.includes(want[2])) {
      fail(`criterion ${i} ${JSON.stringify(row)}`);
    }
    if (row.status === "met" || row.status === "pass" || row.status === "passed") fail(`criterion ${row.id} claims met`);
  }

  if (calls.length !== 0) fail(`stub called the API ${calls.join(" ")}`);

  const html = await page.content();
  for (const phrase of forbidden) {
    if (html.includes(phrase)) fail(`upstream editor branding: ${phrase}`);
  }
  const body = (await page.locator("body").innerText()) ?? "";
  if (!body.includes("MOCK")) fail("MOCK label missing from the screen");
  if (body.includes("card return") && body.includes("previous lane") && !body.includes("Verify in the browser")) {
    fail("screen claims the card returned to its previous lane");
  }

  await page.setViewportSize({ width: 390, height: 800 });
  const actions = await waiting.locator(".answer-actions").boundingBox();
  const card = await waiting.boundingBox();
  if (!actions || !card) fail("missing narrow layout");
  if (actions.width > card.width + 1) fail("actions overflow the card");
  if ((await waiting.locator('[data-action="approve"]').count()) !== 1) fail("approve missing on a narrow viewport");

  await browser.close();
  console.log("approve/deny stub: MOCK buttons, no event, US-014 stays blocked");
} finally {
  web.kill();
}
