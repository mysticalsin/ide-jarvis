import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { percentileNearestRank, selfCheckPercentile } from "./stats.mjs";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(webRoot, "../..");
const evidencePath = path.join(repoRoot, "docs/evidence/us-024/benchmark.json");
const adrPath = path.join(repoRoot, "docs/adr/ADR-013-editor.md");
const citation = "docs/evidence/us-024/benchmark.json";

function fail(message) {
  console.error(message);
  process.exit(1);
}

selfCheckPercentile();

let raw;
try {
  raw = readFileSync(evidencePath, "utf8");
} catch {
  fail(`missing ${citation}`);
}

let evidence;
try {
  evidence = JSON.parse(raw);
} catch (error) {
  fail(`benchmark.json is not valid JSON: ${error instanceof Error ? error.message : String(error)}`);
}

let adr;
try {
  adr = readFileSync(adrPath, "utf8");
} catch {
  fail("missing docs/adr/ADR-013-editor.md");
}

if (!adr.includes(citation)) {
  fail(`ADR does not cite ${citation}`);
}

const editors = evidence.editors;
if (!editors?.codemirror || !editors?.monaco) {
  fail("benchmark.json must record both codemirror and monaco");
}

const choice = evidence.decision?.winner === "codemirror"
  ? "CodeMirror 6"
  : evidence.decision?.winner === "monaco"
    ? "Monaco"
    : evidence.decision?.winner == null
      ? "none"
      : fail(`unknown decision winner: ${evidence.decision?.winner}`);

if (!adr.includes(`**Choice.** ${choice}`)) {
  fail(`ADR choice line does not match benchmark.json (${choice})`);
}

for (const id of ["codemirror", "monaco"]) {
  const editor = editors[id];
  if (editor.status === "ok") {
    if (editor.lineCount !== 50000) fail(`${id} lineCount is not 50000`);
    if (editor.charactersInserted !== 1000) fail(`${id} did not insert 1000 characters`);
    if (editor.insertedAtEnd !== true) fail(`${id} did not insert at the end of the document`);
    if (!Array.isArray(editor.samplesMs) || editor.samplesMs.length !== 1000) {
      fail(`${id} does not have 1000 latency samples`);
    }
    const sorted = [...editor.samplesMs].sort((a, b) => a - b);
    const p95 = percentileNearestRank(sorted, 95);
    if (p95 !== editor.latencyMs?.p95) fail(`${id} p95 does not match its samples`);
    if (typeof editor.memory?.cdpJsHeapUsedBytesAfterTyping !== "number") {
      fail(`${id} is missing cdpJsHeapUsedBytesAfterTyping`);
    }
    const p95Token = JSON.stringify(editor.latencyMs.p95);
    const heapToken = JSON.stringify(editor.memory.cdpJsHeapUsedBytesAfterTyping);
    if (!adr.includes(p95Token)) fail(`ADR is missing ${id} p95 ${p95Token}`);
    if (!adr.includes(heapToken)) fail(`ADR is missing ${id} heap ${heapToken}`);
  } else if (editor.status === "failed") {
    if (typeof editor.error !== "string" || editor.error.length === 0) {
      fail(`${id} failure is missing an error string`);
    }
    const firstLine = editor.error.split("\n")[0];
    if (!adr.includes(firstLine)) fail(`ADR is missing the ${id} failure: ${firstLine}`);
    if (choice !== "none") fail("ADR names a winner even though a measurement failed");
  } else {
    fail(`${id} status must be ok or failed`);
  }
}

if (choice === "none" && !adr.includes("No winner")) {
  fail('ADR must say "No winner" when decision.winner is null');
}

console.log(`US-024 evidence ok (${citation}, choice ${choice}).`);
