/**
 * Brain fold UI beyond the fixture banks.
 * The page reads GET /v1/orgs/{org}/projects/{project}/brain from jarvisd.
 * Rows come from the local stub seeded in this check. The screen says MOCK.
 */
import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");

const CRITERIA = {
  lobes: "Brain fold UI lists the daemon lobes and hides another project's memory",
  neurons: "Brain fold UI shows memory neurons and lesson neurons from the daemon fold",
  light: "Brain fold UI lights a lesson by measured effect and dims a lesson inside the effect window",
  retired: "Brain fold UI marks a retired lesson",
  links: "Brain fold UI lists recall sparks and synapses from the daemon fold",
  mock: "Brain fold UI labels the local stub MOCK and does not present it as a memory service",
  list: "Brain fold UI keeps a list view, filters by search, and inspects the selected neuron",
  motion: "Brain fold UI animates the fold for 900ms once per mode switch",
  reduced: "Brain fold UI holds the fold still under reduced motion",
  empty: "Brain fold UI shows an empty project with no neurons",
  error: "Brain fold UI shows a daemon error without inventing neurons",
  brand: "Distributed surfaces, including the brain fold, contain no upstream editor branding",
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
    if (Date.now() - started > 20_000) throw new Error(`timed out waiting for ${url}`);
  }
}

function attrs(page, selector, name) {
  return page.locator(selector).evaluateAll((rows, attr) => rows.map((row) => row.getAttribute(attr)), name);
}

const forbidden = [
  ["T3", " Code"],
  ["T3", "'s"],
  ["t3", "co", "de"],
  ["T3", " logo"],
  ["T3", " name"],
  ["pingdotgg/", "t3", "co", "de"],
].map((parts) => parts.join(""));

await run("cargo", ["build", "-p", "jarvisd"]);
await run("cargo", ["build", "-p", "jarvis-memory", "--example", "seed_fold"]);
const dataDir = mkdtempSync(path.join(os.tmpdir(), "jarvis-brain-fold-"));
await run(path.join(repoRoot, "target/debug/examples/seed_fold"), [dataDir]);

const apiPort = await freePort();
const webPort = await freePort();
let daemonLog = "";
let webLog = "";
const daemon = spawn(path.join(repoRoot, "target/debug/jarvisd"), ["--port", String(apiPort), "--data-dir", dataDir], {
  cwd: repoRoot,
  stdio: ["ignore", "pipe", "pipe"],
});
daemon.stdout?.on("data", (chunk) => {
  daemonLog += chunk;
});
daemon.stderr?.on("data", (chunk) => {
  daemonLog += chunk;
});
const web = spawn(process.execPath, ["./node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", String(webPort), "--strictPort"], {
  cwd: webRoot,
  env: { ...process.env, JARVIS_API: `http://127.0.0.1:${apiPort}` },
  stdio: ["ignore", "pipe", "pipe"],
});
web.stdout?.on("data", (chunk) => {
  webLog += chunk;
});
web.stderr?.on("data", (chunk) => {
  webLog += chunk;
});

try {
  await waitForOk(`http://127.0.0.1:${apiPort}/v1/health`);
  await waitForOk(`http://127.0.0.1:${webPort}/`);
  const foldUrl = `http://127.0.0.1:${apiPort}/v1/orgs/amaris/projects/jarvis/brain`;
  const foldResponse = await fetch(foldUrl);
  if (!foldResponse.ok) fail(CRITERIA.neurons, `daemon brain ${foldResponse.status}`);
  const fold = await foldResponse.json();
  if (fold.source !== "local_stub") fail(CRITERIA.mock, `source ${fold.source}`);
  const lobeIds = fold.lobes.map((lobe) => lobe.id);
  if (!lobeIds.includes("user:amaris:tony") || !lobeIds.includes("project:amaris:jarvis")) {
    fail(CRITERIA.lobes, `lobes ${lobeIds.join(" ")}`);
  }
  if (lobeIds.includes("project:amaris:other")) fail(CRITERIA.lobes, "other project lobe was included");
  const titles = fold.neurons.map((neuron) => neuron.title).join("\n");
  if (titles.includes("other project only")) fail(CRITERIA.lobes, "other project memory was included");
  const bright = fold.neurons.find((neuron) => neuron.id === "bright-lesson");
  const dim = fold.neurons.find((neuron) => neuron.id === "dim-lesson");
  const retired = fold.neurons.find((neuron) => neuron.id === "retired-lesson");
  const memory = fold.neurons.find((neuron) => neuron.kind === "memory" && String(neuron.title).includes("compile failed"));
  if (!bright || bright.brightness_millis !== 1000 || bright.dim || bright.retired) {
    fail(CRITERIA.light, JSON.stringify(bright));
  }
  if (!dim || !dim.dim || dim.retired || dim.brightness_millis !== 0) fail(CRITERIA.light, JSON.stringify(dim));
  if (!retired || !retired.retired || retired.dim) fail(CRITERIA.retired, JSON.stringify(retired));
  if (!memory) fail(CRITERIA.neurons, "missing memory neuron");
  const spark = fold.sparks.find((item) => item.agent_id === "devon" && item.memory_ids.includes(memory.id));
  if (!spark) fail(CRITERIA.links, JSON.stringify(fold.sparks));
  const eventLink = fold.synapses.find(
    (item) => item.kind === "event" && item.from_id === memory.id && item.to_id === "event:e1",
  );
  if (!eventLink) fail(CRITERIA.links, JSON.stringify(fold.synapses));

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const live = `http://127.0.0.1:${webPort}/brain?universe=1&org=amaris&project=jarvis`;
  await page.goto(live);
  await page.waitForSelector('[data-brain-status="ready"]');
  await page.waitForSelector('[data-stage="brain-fold"]');
  await page.waitForSelector('[data-animated="true"]');
  const duration = await page.locator("[data-fold-layer]").evaluate((el) => getComputedStyle(el).animationDuration);
  const iteration = await page.locator("[data-fold-layer]").evaluate((el) => getComputedStyle(el).animationIterationCount);
  if (duration !== "0.9s" && duration !== "900ms") fail(CRITERIA.motion, `duration ${duration}`);
  if (iteration !== "1") fail(CRITERIA.motion, `iteration ${iteration}`);
  if ((await page.locator("[data-fold-duration]").getAttribute("data-fold-duration")) !== "900") {
    fail(CRITERIA.motion, "fold duration attribute");
  }

  const shownLobes = await attrs(page, "[data-lobe]", "data-lobe");
  if (shownLobes.join(" ") !== lobeIds.join(" ")) fail(CRITERIA.lobes, `shown ${shownLobes.join(" ")}`);
  const body = await page.locator("body").innerText();
  if (body.includes("other project only")) fail(CRITERIA.lobes, "other project text is on screen");
  if ((await page.locator("canvas").count()) !== 0) fail(CRITERIA.list, "brain fold rendered a canvas");
  pass(CRITERIA.lobes);

  const shownNeurons = await attrs(page, "[data-neuron]", "data-neuron");
  const neuronIds = fold.neurons.map((neuron) => neuron.id);
  if (shownNeurons.join(" ") !== neuronIds.join(" ")) {
    fail(CRITERIA.neurons, `shown ${shownNeurons.join(" ")} daemon ${neuronIds.join(" ")}`);
  }
  const shownKinds = await attrs(page, "[data-neuron]", "data-neuron-kind");
  if (!shownKinds.includes("memory") || !shownKinds.includes("lesson")) {
    fail(CRITERIA.neurons, shownKinds.join(" "));
  }
  pass(CRITERIA.neurons);

  const brightRow = page.locator('[data-neuron="bright-lesson"]');
  const dimRow = page.locator('[data-neuron="dim-lesson"]');
  if ((await brightRow.getAttribute("data-brightness")) !== "1") fail(CRITERIA.light, "bright brightness");
  if ((await brightRow.getAttribute("data-brightness-millis")) !== "1000") fail(CRITERIA.light, "bright millis");
  if ((await brightRow.getAttribute("data-dim")) !== "no") fail(CRITERIA.light, "bright dim flag");
  if ((await dimRow.getAttribute("data-dim")) !== "yes") fail(CRITERIA.light, "dim flag");
  if ((await dimRow.getAttribute("data-brightness")) !== "0") fail(CRITERIA.light, "dim brightness");
  pass(CRITERIA.light);

  const retiredRow = page.locator('[data-neuron="retired-lesson"]');
  if ((await retiredRow.getAttribute("data-retired")) !== "yes") fail(CRITERIA.retired, "retired flag");
  if ((await retiredRow.getAttribute("data-dim")) !== "no") fail(CRITERIA.retired, "retired is not dim");
  pass(CRITERIA.retired);

  const shownSparks = await attrs(page, "[data-spark]", "data-spark");
  const sparkIds = fold.sparks.map((item) => item.id);
  if (shownSparks.join(" ") !== sparkIds.join(" ")) fail(CRITERIA.links, `sparks ${shownSparks.join(" ")}`);
  if ((await page.locator(`[data-spark="${spark.id}"]`).getAttribute("data-spark-agent")) !== "devon") {
    fail(CRITERIA.links, "spark agent");
  }
  if ((await page.locator(`[data-spark="${spark.id}"]`).getAttribute("data-spark-memories")) !== spark.memory_ids.join(" ")) {
    fail(CRITERIA.links, "spark memories");
  }
  const shownLinks = await page.locator("[data-synapse-kind]").evaluateAll((rows) =>
    rows.map((row) => `${row.getAttribute("data-synapse-kind")}|${row.getAttribute("data-synapse-from")}|${row.getAttribute("data-synapse-to")}`),
  );
  const daemonLinks = fold.synapses.map((item) => `${item.kind}|${item.from_id}|${item.to_id}`);
  if (shownLinks.join(" ") !== daemonLinks.join(" ")) fail(CRITERIA.links, `links ${shownLinks.join(" ")}`);
  pass(CRITERIA.links);

  const banner = await page.locator("[data-banner]").innerText();
  const note = await page.locator("[data-brain-note]").innerText();
  if (!banner.includes("MOCK") || !banner.includes("local memory stub")) fail(CRITERIA.mock, banner);
  if (!note.toLowerCase().includes("not a memory service")) fail(CRITERIA.mock, note);
  if (note.toLowerCase().includes("connected")) fail(CRITERIA.mock, note);
  if ((await page.locator("[data-stub]").getAttribute("data-stub")) !== "MOCK") fail(CRITERIA.mock, "stub attribute");
  if ((await page.locator("[data-brain-source]").getAttribute("data-brain-source")) !== "local_stub") {
    fail(CRITERIA.mock, "source");
  }
  pass(CRITERIA.mock);

  await page.waitForSelector('[data-animated="false"]', { timeout: 3000 });
  await page.locator(".sky-shell").focus();
  await page.keyboard.press("7");
  await page.waitForSelector('[data-mode="universe"]');
  await page.keyboard.press("8");
  await page.waitForSelector('[data-mode="brain"]');
  await page.waitForSelector('[data-animated="true"]');
  await page.waitForSelector('[data-animated="false"]', { timeout: 3000 });
  pass(CRITERIA.motion);

  await page.locator("[data-sky-search]").fill("bright cause");
  if ((await page.locator("[data-neuron]").count()) !== 1) fail(CRITERIA.list, "search did not filter");
  await page.locator('[data-neuron="bright-lesson"]').click();
  const inspected = await page.locator("[data-inspector-neuron]").innerText();
  if (!inspected.includes("bright cause")) fail(CRITERIA.list, inspected);
  if ((await page.locator("[data-inspector-brightness]").getAttribute("data-inspector-brightness")) !== "1") {
    fail(CRITERIA.list, "inspector brightness");
  }
  await page.locator("[data-sky-search]").fill("");
  if ((await page.locator("[data-neuron]").count()) !== neuronIds.length) fail(CRITERIA.list, "search clear");
  const rail = await page.locator(".sky-rail").boundingBox();
  const center = await page.locator(".sky-center").boundingBox();
  const inspector = await page.locator(".sky-inspector").boundingBox();
  if (!rail || !center || !inspector) fail(CRITERIA.list, "missing shell boxes");
  if (!(rail.x < center.x && center.x < inspector.x)) fail(CRITERIA.list, "desktop shell is not rail, center, inspector");
  await page.setViewportSize({ width: 390, height: 800 });
  const railNarrow = await page.locator(".sky-rail").boundingBox();
  const centerNarrow = await page.locator(".sky-center").boundingBox();
  const inspectorNarrow = await page.locator(".sky-inspector").boundingBox();
  if (!railNarrow || !centerNarrow || !inspectorNarrow) fail(CRITERIA.list, "missing narrow boxes");
  if (!(railNarrow.y < centerNarrow.y && centerNarrow.y < inspectorNarrow.y)) {
    fail(CRITERIA.list, "narrow shell did not stack");
  }
  pass(CRITERIA.list);

  const html = await page.content();
  for (const phrase of forbidden) {
    if (html.includes(phrase)) fail(CRITERIA.brand, phrase);
  }
  pass(CRITERIA.brand);

  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`http://127.0.0.1:${webPort}/brain?universe=1&org=amaris&project=empty`);
  await page.waitForSelector('[data-brain-status="ready"]');
  await page.waitForSelector("[data-brain-empty]");
  if ((await page.locator("[data-neuron]").count()) !== 0) fail(CRITERIA.empty, "empty project rendered neurons");
  if ((await page.locator("[data-spark]").count()) !== 0) fail(CRITERIA.empty, "empty project rendered sparks");
  if ((await page.locator('[data-lobe="project:amaris:jarvis"]').count()) !== 0) {
    fail(CRITERIA.empty, "empty project showed the jarvis lobe");
  }
  const emptyText = await page.locator("body").innerText();
  if (emptyText.includes("other project only") || emptyText.includes("bright cause")) {
    fail(CRITERIA.empty, "empty project reused another fold");
  }
  pass(CRITERIA.empty);

  await page.goto(`http://127.0.0.1:${webPort}/brain?universe=1&org=${encodeURIComponent("bad id")}&project=jarvis`);
  await page.waitForSelector('[data-brain-status="error"]');
  if ((await page.locator("[data-neuron]").count()) !== 0) fail(CRITERIA.error, "error rendered neurons");
  if ((await page.locator("[data-lesson]").count()) !== 0) fail(CRITERIA.error, "error fell back to the fixture");
  const errorText = await page.locator("[data-brain-error]").innerText();
  if (!errorText.trim()) fail(CRITERIA.error, "missing error text");
  pass(CRITERIA.error);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(live);
  await page.waitForSelector('[data-brain-status="ready"]');
  if ((await page.locator("[data-animated]").getAttribute("data-animated")) !== "false") {
    fail(CRITERIA.reduced, "reduced motion animates");
  }
  if ((await page.locator("[data-fold-duration]").getAttribute("data-fold-duration")) !== "0") {
    fail(CRITERIA.reduced, "reduced motion duration");
  }
  const reducedName = await page.locator("[data-fold-layer]").evaluate((el) => getComputedStyle(el).animationName);
  if (reducedName !== "none") fail(CRITERIA.reduced, `animation ${reducedName}`);
  if ((await page.locator('[data-neuron="dim-lesson"]').count()) !== 1) fail(CRITERIA.reduced, "reduced motion dropped the list");
  pass(CRITERIA.reduced);

  await browser.close();
} catch (err) {
  if (!process.exitCode) process.exitCode = 1;
  console.error(err instanceof Error ? err.message : err);
  console.error(daemonLog);
  console.error(webLog);
} finally {
  daemon.kill();
  web.kill();
}

if (process.exitCode) process.exit(process.exitCode);
