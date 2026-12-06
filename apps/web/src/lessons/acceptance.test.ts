import { effectStub, logLine } from "./effect.ts";
import { mockCounts, mockLesson, mockLog } from "./fixture.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

const measured = effectStub(
  mockLesson.id,
  mockCounts.beforeObservations,
  mockCounts.beforeFailures,
  mockCounts.afterObservations,
  mockCounts.afterFailures,
);
check(
  "before and after effect stub subtracts the in-prompt failure rate from the baseline",
  measured.stub === true &&
    measured.label === "MOCK" &&
    measured.before_failure_millis === 800 &&
    measured.after_failure_millis === 200 &&
    measured.delta_millis === 600,
);
const partial = effectStub("import-gap", 0, 0, 5, 1);
check(
  "effect stub has no delta until both sides have a sample",
  partial.delta_millis === null && partial.label === "MOCK" && partial.stub === true,
);
check(
  "lesson log keeps the recorded line and does not fold it into a later sample",
  mockLog[0]?.seq === 1 &&
    logLine(mockLog[0]).includes("recorded import-gap missing import") &&
    mockLog[1]?.seq === 2 &&
    logLine(mockLog[1]).startsWith("baseline") &&
    mockLog[2] !== undefined &&
    logLine(mockLog[2]).startsWith("in prompt"),
);

if (failed > 0) {
  throw new Error(`${failed} lesson acceptance checks failed`);
}
