import assert from "node:assert/strict";
import {
  EVENT_ONLY_DRAG_REFUSAL,
  MERGED_DRAG_REFUSAL,
  SPEC_DRAG_NOTICE,
  TERMINAL_DRAG_REFUSAL,
  dropHint,
  laneDrag,
  laneDragNotice,
  motionCardMs,
  proposeLane,
} from "../src/board/laneDrag.ts";

assert.deepEqual(laneDrag("specced", "ready"), { outcome: "command", action: "ready" });
assert.deepEqual(laneDrag("ideas", "dropped"), { outcome: "command", action: "drop" });
assert.deepEqual(laneDrag("ready", "dropped"), { outcome: "command", action: "drop" });
assert.deepEqual(laneDrag("specced", "specced"), { outcome: "stay" });
assert.deepEqual(laneDrag("ideas", "specced"), { outcome: "needs_spec" });
assert.equal(laneDragNotice(laneDrag("ideas", "specced")), SPEC_DRAG_NOTICE);
assert.equal(dropHint(laneDrag("ideas", "specced")), "spec");

const merged = laneDrag("specced", "merged");
assert.equal(merged.outcome, "refuse");
if (merged.outcome === "refuse") assert.equal(merged.message, MERGED_DRAG_REFUSAL);
assert.equal(laneDrag("ready", "merged").outcome, "refuse");
assert.equal(laneDrag("working", "review").outcome, "refuse");
if (laneDrag("working", "qa").outcome === "refuse") {
  assert.equal(laneDrag("working", "qa").message, EVENT_ONLY_DRAG_REFUSAL);
}
assert.equal(laneDrag("learned", "dropped").outcome, "refuse");
if (laneDrag("dropped", "ideas").outcome === "refuse") {
  assert.equal(laneDrag("dropped", "ideas").message, TERMINAL_DRAG_REFUSAL);
}

assert.equal(proposeLane(["ideas", "specced", "ready"], "specced", null, 1), "ready");
assert.equal(
  proposeLane(["ideas", "specced", "ready", "working"], "specced", "ready", 1),
  "working",
);
assert.equal(motionCardMs("180ms"), 180);
assert.equal(motionCardMs("0ms"), 0);
assert.equal(motionCardMs(""), 0);

console.log("lane drag rules ok");
