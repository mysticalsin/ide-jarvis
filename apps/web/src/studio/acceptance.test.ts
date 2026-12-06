import { CANONICAL_FIXTURE, UNLABELED_SAMPLE } from "./fixture.ts";
import { COMPARISON_CAPTION, FIXTURE_NOTE, LIVE_METRICS, MOCK_LABEL, presentStudioDocument } from "./metrics.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

const fixture = presentStudioDocument(CANONICAL_FIXTURE);
const supplied = presentStudioDocument(UNLABELED_SAMPLE);
const leaked = ["92", "94", "1.20", "12000", "40s", "50%", "%", "+2"];

check(
  "Studio live metrics show MOCK on every comparison cell",
  fixture.banner === FIXTURE_NOTE &&
    fixture.caption === COMPARISON_CAPTION &&
    fixture.rows.length === LIVE_METRICS.length &&
    fixture.rows.every(
      (row, index) =>
        row.id === LIVE_METRICS[index]?.id &&
        row.name.startsWith(`${MOCK_LABEL} `) &&
        row.label === MOCK_LABEL &&
        row.current === MOCK_LABEL &&
        row.candidate === MOCK_LABEL &&
        row.delta === MOCK_LABEL &&
        row.line.startsWith(`${MOCK_LABEL} `),
    ),
);

check(
  "a supplied measurement is not shown as an unlabeled live metric",
  supplied.text === fixture.text &&
    leaked.every((token) => !supplied.text.includes(token) && !JSON.stringify(supplied.rows).includes(token)),
);

check(
  "every visible Studio live metric line starts with MOCK and has no digit",
  fixture.text.split("\n").every((line) => line.startsWith(MOCK_LABEL) && !/\d/.test(line)),
);

let refused = false;
try {
  presentStudioDocument(["92%"]);
} catch (error) {
  refused = error instanceof Error && error.message.includes("object");
}
check("a reading that is not a document is refused", refused);

let refusedList = false;
try {
  presentStudioDocument({ metrics: "92%" });
} catch (error) {
  refusedList = error instanceof Error && error.message.includes("list");
}
check("a reading list that is not a list is refused", refusedList);

if (failed > 0) {
  throw new Error(`${failed} studio acceptance checks failed`);
}
