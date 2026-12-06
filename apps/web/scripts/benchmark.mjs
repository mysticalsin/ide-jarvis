import { spawn } from "node:child_process";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";
import { selfCheckPercentile, summarizeLatencies } from "./stats.mjs";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const OFFICIAL_LINES = 50_000;
const OFFICIAL_KEYS = 1_000;
const VIEWPORT = { width: 1280, height: 800 };
const LAUNCH_ARGS = ["--enable-precise-memory-info", "--disable-dev-shm-usage"];
const ALPHABET = "abcdefghijklmnopqrstuvwxyz";
const official = process.env.US024_SMOKE !== "1";
const lineCount = official ? OFFICIAL_LINES : Number(process.env.US024_LINES ?? 200);
const keyCount = official ? OFFICIAL_KEYS : Number(process.env.US024_KEYS ?? 20);
const port = 4173;

const DIRECT_PACKAGES = [
  "react",
  "react-dom",
  "typescript",
  "vite",
  "@vitejs/plugin-react",
  "@types/react",
  "@types/react-dom",
  "codemirror",
  "@codemirror/state",
  "@codemirror/view",
  "@codemirror/commands",
  "@codemirror/language",
  "@codemirror/autocomplete",
  "@codemirror/search",
  "@codemirror/lint",
  "monaco-editor",
  "playwright",
];

function jsonNumber(value) {
  return JSON.stringify(value);
}

function typedText(count) {
  let out = "";
  for (let i = 0; i < count; i += 1) out += ALPHABET[i % ALPHABET.length];
  return out;
}

function parsePackageFile(pkgPath) {
  const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
  const license = typeof pkg.license === "string" ? pkg.license : JSON.stringify(pkg.license ?? "not declared");
  return { name: pkg.name, version: pkg.version, license };
}

function readInstalled(name) {
  const direct = path.join(webRoot, "node_modules", name, "package.json");
  if (existsSync(direct)) return parsePackageFile(direct);
  const codeMirrorRoot = realpathSync(path.join(webRoot, "node_modules", "codemirror"));
  const nested = path.resolve(codeMirrorRoot, "..", name, "package.json");
  if (existsSync(nested)) return parsePackageFile(nested);
  throw new Error(`installed package.json not found for ${name}`);
}

function listProcesses() {
  const out = execFileSync("ps", ["-o", "pid=,ppid=,rss=,comm="], { encoding: "utf8" });
  const rows = [];
  for (const line of out.trim().split("\n")) {
    const match = line.trim().match(/^(\d+)\s+(\d+)\s+(\d+)\s+(.+)$/);
    if (!match) continue;
    rows.push({
      pid: Number(match[1]),
      ppid: Number(match[2]),
      rss: Number(match[3]),
      comm: match[4],
    });
  }
  return rows;
}

function rssOfPidTree(rows, rootPids) {
  const children = new Map();
  for (const row of rows) {
    const list = children.get(row.ppid) ?? [];
    list.push(row.pid);
    children.set(row.ppid, list);
  }
  const seen = new Set();
  const stack = [...rootPids];
  let totalKb = 0;
  while (stack.length > 0) {
    const current = stack.pop();
    if (current === undefined || seen.has(current)) continue;
    seen.add(current);
    const row = rows.find((item) => item.pid === current);
    if (row) totalKb += row.rss;
    for (const child of children.get(current) ?? []) stack.push(child);
  }
  return { bytes: totalKb * 1024, processCount: seen.size };
}

function processTreeRss(rootPid) {
  return rssOfPidTree(listProcesses(), [rootPid]);
}

function rssOfBrowsersLaunchedAfter(pidsBefore) {
  const before = new Set(pidsBefore);
  const rows = listProcesses();
  const roots = rows
    .filter((row) => !before.has(row.pid) && /chrome|chromium/i.test(row.comm))
    .map((row) => row.pid);
  if (roots.length === 0) return null;
  return rssOfPidTree(rows, roots);
}

function runCommand(command, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: webRoot, stdio: "inherit" });
    child.on("error", reject);
    child.on("exit", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${command} ${args.join(" ")} exited ${code}`));
    });
  });
}

function startPreview() {
  const viteBin = path.join(webRoot, "node_modules", "vite", "bin", "vite.js");
  const child = spawn(
    process.execPath,
    [viteBin, "preview", "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
    { cwd: webRoot, stdio: ["ignore", "pipe", "pipe"] },
  );
  let log = "";
  child.stdout.on("data", (chunk) => {
    log += chunk.toString();
  });
  child.stderr.on("data", (chunk) => {
    log += chunk.toString();
  });
  child.log = () => log;
  return child;
}

async function waitForPreview(child) {
  const url = `http://127.0.0.1:${port}/`;
  const started = Date.now();
  while (Date.now() - started < 30_000) {
    if (child.exitCode !== null) {
      throw new Error(`vite preview exited ${child.exitCode}\n${child.log()}`);
    }
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {
      // retry until the preview server accepts connections
    }
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  throw new Error(`vite preview did not start\n${child.log()}`);
}

function stopPreview(child) {
  if (!child || child.killed || child.exitCode !== null) return;
  child.kill("SIGTERM");
}

async function readCdpHeap(page) {
  const client = await page.context().newCDPSession(page);
  try {
    await client.send("Performance.enable");
    const { metrics } = await client.send("Performance.getMetrics");
    const map = Object.fromEntries(metrics.map((metric) => [metric.name, metric.value]));
    if (typeof map.JSHeapUsedSize !== "number" || !Number.isFinite(map.JSHeapUsedSize)) {
      throw new Error("JSHeapUsedSize missing from CDP Performance.getMetrics");
    }
    return {
      jsHeapUsedBytes: map.JSHeapUsedSize,
      jsHeapTotalBytes: typeof map.JSHeapTotalSize === "number" ? map.JSHeapTotalSize : null,
    };
  } finally {
    await client.detach();
  }
}

async function readHeapAfterGc(page) {
  const client = await page.context().newCDPSession(page);
  try {
    await client.send("HeapProfiler.enable");
    await client.send("HeapProfiler.collectGarbage");
    await client.send("Performance.enable");
    const { metrics } = await client.send("Performance.getMetrics");
    const map = Object.fromEntries(metrics.map((metric) => [metric.name, metric.value]));
    if (typeof map.JSHeapUsedSize !== "number") {
      return { collected: false, error: "JSHeapUsedSize missing after GC" };
    }
    return { collected: true, cdpJsHeapUsedBytes: map.JSHeapUsedSize, cdpJsHeapTotalBytes: map.JSHeapTotalSize ?? null };
  } catch (error) {
    return { collected: false, error: error instanceof Error ? error.message : String(error) };
  } finally {
    await client.detach();
  }
}

async function readPerformanceMemory(page) {
  return page.evaluate(() => {
    const memory = performance.memory;
    if (!memory) return null;
    return {
      usedJSHeapSize: memory.usedJSHeapSize,
      totalJSHeapSize: memory.totalJSHeapSize,
      jsHeapSizeLimit: memory.jsHeapSizeLimit,
    };
  });
}

function editorUrl(kind) {
  const url = new URL(`http://127.0.0.1:${port}/${kind}`);
  if (!official) url.searchParams.set("lines", String(lineCount));
  return url.toString();
}

async function runEditor(kind) {
  const packageName = kind === "codemirror" ? "codemirror" : "monaco-editor";
  const installed = readInstalled(packageName);
  const processesBeforeLaunch = listProcesses().map((row) => row.pid);
  const browser = await chromium.launch({ headless: true, args: LAUNCH_ARGS });
  const pageErrors = [];
  try {
    const context = await browser.newContext({ viewport: VIEWPORT, deviceScaleFactor: 1 });
    const page = await context.newPage();
    page.on("pageerror", (error) => pageErrors.push(String(error)));
    const url = editorUrl(kind);
    console.log(`opening ${kind}: ${url}`);
    await page.goto(url, { waitUntil: "load", timeout: 120_000 });
    await page.waitForFunction(
      () => {
        const bench = window.__jarvisBench;
        return Boolean(bench && (bench.ready === true || typeof bench.error === "string"));
      },
      null,
      { timeout: 120_000 },
    );
    const opened = await page.evaluate(() => {
      const bench = window.__jarvisBench;
      return {
        ready: bench?.ready === true,
        error: bench?.error ?? null,
        lineCount: bench?.getLineCount() ?? 0,
        docLength: bench?.getDocLength() ?? 0,
        config: bench?.config ?? null,
        eventTimingError: window.__jarvisEventTimingError ?? null,
      };
    });
    if (!opened.ready) {
      return failed(installed, opened.error ?? "editor did not become ready", { opened, pageErrors, url });
    }
    if (opened.lineCount !== lineCount) {
      return failed(installed, `model line count was ${opened.lineCount}, expected ${lineCount}`, {
        opened,
        pageErrors,
        url,
      });
    }
    const selector = kind === "codemirror" ? ".cm-content" : ".native-edit-context";
    const activeElement = await page.evaluate((target) => {
      const element = document.querySelector(target);
      if (!element) return `missing ${target}`;
      element.focus();
      const active = document.activeElement;
      return active ? `${active.tagName}.${active.className}` : "none";
    }, selector);
    if (activeElement.startsWith("missing ")) {
      return failed(installed, activeElement, { opened, pageErrors, url });
    }
    const heapBefore = await readCdpHeap(page);
    const performanceMemoryBefore = await readPerformanceMemory(page);
    const expected = typedText(keyCount);
    for (let i = 0; i < keyCount; i += 1) {
      await page.keyboard.type(expected[i]);
      const n = i + 1;
      try {
        await page.waitForFunction(
          (count) => (window.__jarvisBench?.latenciesMs.length ?? 0) >= count,
          n,
          { timeout: 5_000 },
        );
      } catch (error) {
        const partial = await page.evaluate(() => window.__jarvisBench?.latenciesMs.slice() ?? []);
        return failed(
          installed,
          `timed out waiting for keystroke ${n} to paint: ${error instanceof Error ? error.message : String(error)}`,
          { opened, pageErrors, url, activeElement, partialSamplesMs: partial, heapBefore, performanceMemoryBefore },
        );
      }
      if (n % 100 === 0) console.log(`${kind}: ${n}/${keyCount} keystrokes painted`);
    }
    await page.waitForTimeout(300);
    const after = await page.evaluate(() => {
      const bench = window.__jarvisBench;
      return {
        lineCount: bench?.getLineCount() ?? 0,
        docLength: bench?.getDocLength() ?? 0,
        value: bench?.getValue() ?? "",
        samples: bench?.latenciesMs.slice() ?? [],
        eventTiming: bench?.eventTimingMs.slice() ?? [],
      };
    });
    const charactersInserted = after.docLength - opened.docLength;
    const insertedAtEnd = after.value.endsWith(expected);
    if (charactersInserted !== keyCount || !insertedAtEnd || after.samples.length !== keyCount) {
      return failed(
        installed,
        `typing check failed: inserted ${charactersInserted}, atEnd ${insertedAtEnd}, samples ${after.samples.length}, expected ${keyCount}`,
        {
          opened,
          pageErrors,
          url,
          activeElement,
          partialSamplesMs: after.samples,
          docTail: after.value.slice(-80),
        },
      );
    }
    const heapAfter = await readCdpHeap(page);
    const performanceMemoryAfter = await readPerformanceMemory(page);
    const postGc = await readHeapAfterGc(page);
    let rss = null;
    let rssError = null;
    try {
      const launched = typeof browser.process === "function" ? browser.process() : null;
      rss = launched?.pid ? processTreeRss(launched.pid) : rssOfBrowsersLaunchedAfter(processesBeforeLaunch);
    } catch (error) {
      rssError = error instanceof Error ? error.message : String(error);
    }
    if (pageErrors.length > 0) {
      return failed(installed, `page error: ${pageErrors[0]}`, {
        opened,
        pageErrors,
        url,
        activeElement,
        partialSamplesMs: after.samples,
      });
    }
    const latencyMs = summarizeLatencies(after.samples);
    if (!(latencyMs.p95 > 0)) {
      return failed(installed, `p95 was ${latencyMs.p95}; the paint probe did not observe time passing`, {
        opened,
        pageErrors,
        url,
        activeElement,
        partialSamplesMs: after.samples,
        latencyMs,
      });
    }
    let eventTiming = { count: after.eventTiming.length, p95: null, note: opened.eventTimingError };
    if (after.eventTiming.length > 0) {
      eventTiming = {
        count: after.eventTiming.length,
        p95: summarizeLatencies(after.eventTiming).p95,
        note: after.eventTiming.length === keyCount ? null : "count is not the keystroke count; not used for the decision",
      };
    } else if (!eventTiming.note) {
      eventTiming.note = "no event timing entries; not used for the decision";
    }
    return {
      status: "ok",
      packageName: installed.name,
      packageVersion: installed.version,
      browserVersion: browser.version(),
      url,
      lineCount: after.lineCount,
      docLengthBefore: opened.docLength,
      docLengthAfter: after.docLength,
      charactersInserted,
      insertedAtEnd,
      keystrokesMeasured: after.samples.length,
      activeElement,
      config: opened.config,
      pageErrors,
      latencyMs,
      eventTiming,
      memory: {
        cdpJsHeapUsedBytesBeforeTyping: heapBefore.jsHeapUsedBytes,
        cdpJsHeapTotalBytesBeforeTyping: heapBefore.jsHeapTotalBytes,
        cdpJsHeapUsedBytesAfterTyping: heapAfter.jsHeapUsedBytes,
        cdpJsHeapTotalBytesAfterTyping: heapAfter.jsHeapTotalBytes,
        performanceMemoryBefore,
        performanceMemoryAfter,
        postGc,
        browserProcessRssBytesAfterTyping: rss?.bytes ?? null,
        browserProcessCount: rss?.processCount ?? null,
        browserProcessRssError: rssError,
      },
      samplesMs: after.samples,
      eventTimingSamplesMs: after.eventTiming,
    };
  } finally {
    await browser.close();
  }
}

async function measureSafely(kind) {
  const packageName = kind === "codemirror" ? "codemirror" : "monaco-editor";
  let installed = { name: packageName, version: "unknown", license: "unknown" };
  try {
    installed = readInstalled(packageName);
    const result = await runEditor(kind);
    const detail = result.status === "ok" ? `p95 ${result.latencyMs.p95} ms` : result.error.split("\n")[0];
    console.log(`${kind}: ${result.status} — ${detail}`);
    return result;
  } catch (error) {
    const message = error instanceof Error ? `${error.message}\n${error.stack ?? ""}` : String(error);
    console.log(`${kind}: failed — ${message.split("\n")[0]}`);
    return failed(installed, message, {});
  }
}

function failed(installed, error, extra) {
  return {
    status: "failed",
    packageName: installed.name,
    packageVersion: installed.version,
    error,
    ...extra,
  };
}

function usable(editor) {
  return (
    editor?.status === "ok" &&
    editor.lineCount === OFFICIAL_LINES &&
    editor.charactersInserted === OFFICIAL_KEYS &&
    editor.insertedAtEnd === true &&
    editor.latencyMs?.count === OFFICIAL_KEYS &&
    editor.latencyMs.p95 > 0 &&
    typeof editor.memory?.cdpJsHeapUsedBytesAfterTyping === "number"
  );
}

function decide(codemirror, monaco) {
  if (!official || !usable(codemirror) || !usable(monaco)) {
    return {
      winner: null,
      reason:
        "One or both editor measurements failed the acceptance checks (50,000 lines, 1,000 characters inserted at the end of the document, a positive keystroke-to-paint p95, and a CDP JS heap reading). No winner.",
    };
  }
  const codemirrorP95 = codemirror.latencyMs.p95;
  const monacoP95 = monaco.latencyMs.p95;
  if (codemirrorP95 < monacoP95) {
    return {
      winner: "codemirror",
      reason: `CodeMirror 6 keystroke-to-paint p95 (${jsonNumber(codemirrorP95)} ms) is lower than Monaco (${jsonNumber(monacoP95)} ms).`,
    };
  }
  if (monacoP95 < codemirrorP95) {
    return {
      winner: "monaco",
      reason: `Monaco keystroke-to-paint p95 (${jsonNumber(monacoP95)} ms) is lower than CodeMirror 6 (${jsonNumber(codemirrorP95)} ms).`,
    };
  }
  const codemirrorHeap = codemirror.memory.cdpJsHeapUsedBytesAfterTyping;
  const monacoHeap = monaco.memory.cdpJsHeapUsedBytesAfterTyping;
  if (codemirrorHeap < monacoHeap) {
    return {
      winner: "codemirror",
      reason: `p95 is equal at ${jsonNumber(codemirrorP95)} ms. CodeMirror 6 JS heap after typing (${codemirrorHeap} bytes) is lower than Monaco (${monacoHeap} bytes).`,
    };
  }
  if (monacoHeap < codemirrorHeap) {
    return {
      winner: "monaco",
      reason: `p95 is equal at ${jsonNumber(monacoP95)} ms. Monaco JS heap after typing (${monacoHeap} bytes) is lower than CodeMirror 6 (${codemirrorHeap} bytes).`,
    };
  }
  return {
    winner: null,
    reason: `p95 (${jsonNumber(codemirrorP95)} ms) and JS heap after typing (${codemirrorHeap} bytes) are equal. No winner.`,
  };
}

function resultRows(editor, label) {
  if (editor.status !== "ok") {
    return `| ${label} | ${editor.packageName}@${editor.packageVersion} | failed |  |  |  |`;
  }
  return `| ${label} | ${editor.packageName}@${editor.packageVersion} | ${jsonNumber(editor.latencyMs.p95)} ms | ${editor.latencyMs.count} | ${editor.memory.cdpJsHeapUsedBytesAfterTyping} bytes | ${editor.charactersInserted} |`;
}

function failureBlock(editor) {
  if (editor.status !== "failed") return "";
  const error = editor.error ?? "unknown error";
  return `\n${editor.packageName} measurement failed:\n\n~~~~\n${error}\n~~~~\n`;
}

function choiceLine(decision) {
  if (decision.winner === "codemirror") return "CodeMirror 6";
  if (decision.winner === "monaco") return "Monaco";
  return "none";
}

function budgetSentence(editor, label) {
  if (editor.status !== "ok") return `${label} has no measured p95.`;
  const p95 = editor.latencyMs.p95;
  const relation = p95 < 16 ? "below" : "not below";
  return `${label} p95 of ${jsonNumber(p95)} ms is ${relation} the 16 ms product target in PRD section 9.`;
}

function eventTimingSentence(editor, label) {
  if (editor.status !== "ok") return "";
  const timing = editor.eventTiming;
  if (!timing || timing.p95 === null || timing.p95 === undefined) {
    return `${label} Event Timing API: ${timing?.note ?? "not recorded"}.`;
  }
  const note = timing.note ? ` ${timing.note}.` : "";
  return `${label} Event Timing keydown duration p95 was ${jsonNumber(timing.p95)} ms across ${timing.count} entries.${note} That figure is not the decision metric.`;
}

function heapSentence(editor, label) {
  if (editor.status !== "ok") return "";
  const memory = editor.memory;
  const postGc = memory.postGc?.collected
    ? ` After HeapProfiler.collectGarbage the same metric was ${memory.postGc.cdpJsHeapUsedBytes} bytes.`
    : ` Forced GC was not applied: ${memory.postGc?.error ?? "not recorded"}.`;
  const rss = memory.browserProcessRssBytesAfterTyping === null
    ? ` Browser process RSS was not available${memory.browserProcessRssError ? `: ${memory.browserProcessRssError}` : ""}.`
    : ` Browser process tree RSS after typing was ${memory.browserProcessRssBytesAfterTyping} bytes across ${memory.browserProcessCount} processes.`;
  return `${label} CDP JSHeapUsedSize was ${memory.cdpJsHeapUsedBytesBeforeTyping} bytes before typing and ${memory.cdpJsHeapUsedBytesAfterTyping} bytes after typing.${postGc}${rss}`;
}

function buildAdr(evidence) {
  const { codemirror, monaco } = evidence.editors;
  const choice = choiceLine(evidence.decision);
  const packages = evidence.dependencies
    .map((pkg) => `| ${pkg.name} | ${pkg.version} | ${pkg.license} |`)
    .join("\n");
  return `# ADR-013: Editor component

**Status.** Accepted
**Date.** 2026-12-06
**Story.** US-024
**Evidence.** [docs/evidence/us-024/benchmark.json](../evidence/us-024/benchmark.json)

## Decision

**Choice.** ${choice}

${evidence.decision.reason}

${budgetSentence(codemirror, "CodeMirror 6")} ${budgetSentence(monaco, "Monaco")}

The product target is context. The choice follows the rule in the evidence file: lower keystroke-to-paint p95, then lower CDP JS heap after typing if the p95 values are equal. A failed measurement names no winner.

## Context

The web client needs one editor component. The candidates measured here are CodeMirror 6 and Monaco. This record is the US-024 editor selection. It does not change the pack note about Universe and Brain views.

## Method

\`apps/web\` builds with Vite and serves the production bundle through \`vite preview\`. Playwright launches headless Chromium (${evidence.environment.chromiumVersions.join(", ")}) at ${evidence.environment.viewport.width}×${evidence.environment.viewport.height}, device scale 1, with launch args \`${evidence.environment.launchArgs.join(" ")}\`. Node ${evidence.environment.node} ran the harness at ${evidence.measuredAt}.

Each route generates the document in the browser and mounts one editor. The official run does not pass a line-count override. CodeMirror 6 uses \`basicSetup\` from the \`codemirror\` package and a dark 14px theme, with no language mode. Monaco uses \`monaco.editor.create\` with \`language: "plaintext"\`, theme \`vs-dark\`, and a 14px monospace font. Every other Monaco option stays at the library default, including the EditContext input path in Monaco 0.58. The harness focuses CodeMirror's \`.cm-content\` and Monaco's \`.native-edit-context\`. Monaco's \`.ime-text-area\` is read-only and does not accept the typed characters. The cursor is placed at the end of the document before typing starts.

Keystroke-to-paint is measured in the page. A capture-phase \`keydown\` listener stores \`performance.now()\` for a single printable character. The editor reports the document change (a CodeMirror user-event \`input\` transaction, or a Monaco content change that adds text and is not a flush or undo). The page then waits for one animation frame and a message-channel task, which runs after that frame's paint. The next character is sent only after that sample is stored. The characters are the lowercase letters a through z, cycling, ${evidence.methodology.keystrokes} of them. p95 is the nearest-rank percentile: sort ascending and take index \`ceil(0.95 * n) - 1\`.

Memory for the decision is Chromium's CDP \`Performance.getMetrics\` value \`JSHeapUsedSize\` after the last keystroke paint, without a forced collection. The same metric before typing, \`performance.memory\` when the browser exposes it, a post-GC read when \`HeapProfiler.collectGarbage\` succeeds, and the browser process-tree RSS are recorded in the evidence file and are not substituted when the primary read fails.

${eventTimingSentence(codemirror, "CodeMirror 6")}
${eventTimingSentence(monaco, "Monaco")}

${heapSentence(codemirror, "CodeMirror 6")}
${heapSentence(monaco, "Monaco")}
${failureBlock(codemirror)}${failureBlock(monaco)}
## Results

| Editor | Package | Keystroke-to-paint p95 | Samples | JS heap after typing | Characters inserted |
| --- | --- | --- | --- | --- | --- |
${resultRows(codemirror, "CodeMirror 6")}
${resultRows(monaco, "Monaco")}

## Why

${evidence.decision.reason} Syntax highlighting and language services were left off so the run compares the editing surface rather than a language server. One headless Chromium run is not a distribution; a later run can reverse the order.

## What would reverse it

Run the same harness in the desktop webview, or turn on a language mode and language service, and get a lower p95 for the editor this record did not choose. Also revisit it if the retained heap of the chosen editor, on that later run, is too large for the client budget.

## Dependencies checked 2026-12-06

Versions and license fields below were read from the installed \`package.json\` files on the measurement machine. Direct dependencies are pinned without ranges in \`apps/web/package.json\`. The lockfile pins the resolved tree. Registry metadata for the direct dependencies was checked the same day before install.

| Package | Version | License |
| --- | --- | --- |
${packages}
`;
}

async function main() {
  selfCheckPercentile();
  if (!official && (!Number.isInteger(lineCount) || !Number.isInteger(keyCount) || lineCount < 1 || keyCount < 1)) {
    throw new Error("US024_LINES and US024_KEYS must be positive integers in smoke mode");
  }
  console.log(`US-024 benchmark ${official ? "official" : "smoke"}: ${lineCount} lines, ${keyCount} keystrokes`);
  let preview;
  let codemirror;
  let monaco;
  try {
    await runCommand(process.execPath, [path.join(webRoot, "node_modules", "vite", "bin", "vite.js"), "build"]);
    preview = startPreview();
    await waitForPreview(preview);
    codemirror = await measureSafely("codemirror");
    monaco = await measureSafely("monaco");
  } catch (error) {
    const message = error instanceof Error ? `${error.message}\n${error.stack ?? ""}` : String(error);
    codemirror = codemirror ?? failed({ name: "codemirror", version: "unknown", license: "unknown" }, message, {});
    monaco = monaco ?? failed({ name: "monaco-editor", version: "unknown", license: "unknown" }, message, {});
  } finally {
    if (preview) stopPreview(preview);
  }
  const dependencies = DIRECT_PACKAGES.map(readInstalled);
  const chromiumVersions = [...new Set([codemirror.browserVersion, monaco.browserVersion].filter(Boolean))];
  const decision = decide(codemirror, monaco);
  const evidence = {
    story: "US-024",
    measuredAt: new Date().toISOString(),
    methodology: {
      documentLines: official ? OFFICIAL_LINES : lineCount,
      keystrokes: official ? OFFICIAL_KEYS : keyCount,
      official,
      characterSequence: "lowercase a-z cycling",
      cursor: "end of document",
      latency:
        "keydown performance.now in the capture phase, until the message-channel task after the animation frame that follows the editor document change",
      percentile: "nearest-rank, index ceil(p/100*n)-1 on ascending samples",
      memoryPrimary: "CDP Performance.getMetrics JSHeapUsedSize after the last keystroke paint, without forced GC",
      decisionRule:
        "If either editor fails the 50,000-line, 1,000-character, positive-p95, CDP-heap checks, there is no winner. Otherwise the lower p95 wins. If the p95 values are equal, the lower JSHeapUsedSize after typing wins. If those are equal, there is no winner.",
      build: "vite build then vite preview",
      browser: "playwright chromium, headless",
      viewport: VIEWPORT,
      deviceScaleFactor: 1,
      launchArgs: LAUNCH_ARGS,
    },
    environment: {
      node: process.version,
      platform: process.platform,
      arch: process.arch,
      chromiumVersions,
      viewport: VIEWPORT,
      launchArgs: LAUNCH_ARGS,
      headless: true,
    },
    dependenciesCheckedOn: "2026-12-06",
    dependencies,
    editors: { codemirror, monaco },
    decision,
  };
  const json = `${JSON.stringify(evidence, null, 2)}\n`;
  const adr = buildAdr(evidence);
  if (!official) {
    const smokeDir = "/tmp/us024-smoke";
    mkdirSync(smokeDir, { recursive: true });
    writeFileSync(path.join(smokeDir, "benchmark.json"), json);
    writeFileSync(path.join(smokeDir, "ADR-013-editor.md"), adr);
    console.log(`smoke evidence written to ${smokeDir}; docs/evidence was not touched`);
  } else {
    const evidenceDir = path.join(repoRoot, "docs/evidence/us-024");
    mkdirSync(evidenceDir, { recursive: true });
    mkdirSync(path.join(repoRoot, "docs/adr"), { recursive: true });
    writeFileSync(path.join(evidenceDir, "benchmark.json"), json);
    writeFileSync(path.join(repoRoot, "docs/adr/ADR-013-editor.md"), adr);
    console.log("wrote docs/evidence/us-024/benchmark.json and docs/adr/ADR-013-editor.md");
  }
  console.log(decision.reason);
  if (codemirror.status !== "ok" || monaco.status !== "ok") process.exitCode = 1;
}

main().catch((error) => {
  console.error(error instanceof Error ? error.stack : error);
  process.exit(1);
});
