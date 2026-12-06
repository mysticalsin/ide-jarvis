import { cardOverlap, cardPathText, coversPath, projectCodeLog } from "./fold.ts";
import type { ProjectResult } from "./fold.ts";
import { FIXTURE_JSONL } from "./fixture.ts";

let failed = 0;

function take(result: ProjectResult): Extract<ProjectResult, { ok: true }> {
  if (!result.ok) throw new Error(result.error);
  return result;
}

function refusal(result: ProjectResult): string {
  return result.ok ? "" : result.error;
}

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`ok ${name}`);
}

function event(card: string, seq: number, kind: Record<string, unknown>, id = `${card}-${seq}`): string {
  return JSON.stringify({
    id,
    seq,
    ts_ms: seq,
    org_id: "amaris",
    project_id: "jarvis",
    card_id: card,
    kind,
  });
}

const conflict = {
  label: "MOCK",
  path: "src/auth/login.rs",
  base: "fn login() {}\n",
  ours: "fn login() { audit(); }\n",
  theirs: "fn login() { trace(); }\n",
};

check(
  "conflict fixture is labeled MOCK",
  conflict.label === "MOCK" && FIXTURE_JSONL.includes(`"path":"${conflict.path}"`) && FIXTURE_JSONL.includes('"label":"MOCK"'),
);

const projected = projectCodeLog(FIXTURE_JSONL);
const again = projectCodeLog(FIXTURE_JSONL);
check("fixture log folds", projected.ok && projected.events.length === 13);
if (projected.ok && again.ok) {
  const login = projected.projection.cards.find((card) => card.id === "c-login");
  const session = projected.projection.cards.find((card) => card.id === "c-session");
  const audit = projected.projection.cards.find((card) => card.id === "c-audit");
  const billing = projected.projection.cards.find((card) => card.id === "c-billing");
  check(
    "FR-8.1 the picture replays from the event log and does not read a graph",
    projected.lines.join("\n") === again.lines.join("\n") &&
      !FIXTURE_JSONL.includes('"edges"') &&
      projected.projection.rejected.length === 0,
  );
  check(
    "FR-8.1 overlap above the threshold warns and names the shared paths",
    cardOverlap(session!) === "warning" &&
      session?.warned === true &&
      session.overlaps[0]?.shared_paths.join(",") === "src/auth/login.rs" &&
      session.overlaps[0]?.overlap_per_ten_thousand === 5000 &&
      projected.lines.some((line) =>
        line.startsWith(
          "MOCK overlap warning: c-session shares src/auth/login.rs with c-login (5000/10000, threshold 0/10000)",
        ),
      ),
  );
  check(
    "FR-8.1 overlap at the threshold does not warn",
    cardOverlap(login!) === "clear" &&
      login?.warned === false &&
      cardOverlap(billing!) === "clear" &&
      billing?.warned === false &&
      projected.lines.every((line) => !line.includes("c-billing shares")),
  );
  check(
    "FR-8.2 a second card that needs a claimed path is sequenced after the holder",
    audit?.sequenced_after.join(" ") === "c-login" &&
      audit.hold.paths.length === 0 &&
      audit.sequenced_paths.join(" ") === "src/auth/login.rs" &&
      projected.lines.some((line) => line === "MOCK claim sequenced: c-audit after c-login for src/auth/login.rs"),
  );
  check(
    "FR-8.2 a disjoint card claims immediately",
    billing?.hold.paths.join(" ") === "src/billing/invoice.rs" &&
      billing.sequenced_after.length === 0 &&
      billing.waiting_holders.length === 0 &&
      projected.lines.some((line) => line === "MOCK file claim: c-billing holds src/billing/invoice.rs"),
  );
  check(
    "FR-8.6 conflict assign-back shows the base and both diffs and the working return lane",
    login?.conflicts.length === 1 &&
      login.conflicts[0]?.path === conflict.path &&
      login.conflicts[0]?.base === conflict.base &&
      login.conflicts[0]?.ours === conflict.ours &&
      login.conflicts[0]?.theirs === conflict.theirs &&
      login.conflicts[0]?.label === "MOCK" &&
      login.conflicts[0]?.return_lane === "working" &&
      projected.lines.some(
        (line) => line === "MOCK conflict assigned back to c-login on src/auth/login.rs; return lane working",
      ) &&
      projected.lines.every((line) => !line.toLowerCase().includes("resolved")),
  );
  check(
    "MOCK label stays on the fixture projection",
    projected.lines.every((line) => line.startsWith("MOCK ")) &&
      [login, session, audit, billing].every((card) => card?.graph_label === "MOCK"),
  );
}

const atThreshold = take(
  projectCodeLog(
    [
      event("c-a", 1, { type: "spec_touched_paths_recorded", spec_ref: "s", paths: ["src/a.rs"] }),
      event("c-a", 2, {
        type: "overlap_predicted",
        graph_label: "MOCK",
        expanded_paths: ["src/a.rs", "src/b.rs"],
        overlaps: [{ card_id: "c-b", shared_paths: ["src/a.rs"], overlap_per_ten_thousand: 5000 }],
        threshold_per_ten_thousand: 5000,
        warned: false,
      }),
    ].join("\n"),
  ),
);
check(
  "FR-8.1 overlap equal to the threshold stays an overlap",
  atThreshold.lines.length === 1 &&
    atThreshold.lines[0] === "MOCK overlap: c-a shares src/a.rs with c-b (5000/10000, threshold 5000/10000)" &&
    cardOverlap(atThreshold.projection.cards[0]!) === "clear",
);

const waiting = take(
  projectCodeLog(
    [
      event("c-hold", 1, { type: "files_claimed", paths: ["src/auth/login.rs"], modules: [] }),
      event("c-next", 1, {
        type: "claim_waiting",
        holders: ["c-hold"],
        paths: ["src/auth/login.rs"],
        modules: [],
      }),
    ].join("\n"),
  ),
);
const waitingCard = waiting.projection.cards.find((card) => card.id === "c-next");
check(
  "FR-8.2 a second card that needs a claimed path waits and does not take it",
  waitingCard?.waiting_holders.join(" ") === "c-hold" &&
    waitingCard.hold.paths.length === 0 &&
    waiting.lines.some((line) => line === "MOCK claim waiting: c-next waits on c-hold for src/auth/login.rs"),
);

const unlabeled = take(
  projectCodeLog(
    [
      event("c-login", 1, { type: "spec_touched_paths_recorded", spec_ref: "s", paths: ["src/auth/login.rs"] }),
      event("c-login", 2, { type: "files_claimed", paths: ["src/auth/login.rs"], modules: [] }),
      event("c-login", 3, {
        type: "overlap_predicted",
        graph_label: "live",
        expanded_paths: ["src/auth/login.rs"],
        overlaps: [{ card_id: "c-other", shared_paths: ["src/auth/login.rs"], overlap_per_ten_thousand: 10000 }],
        threshold_per_ten_thousand: 0,
        warned: true,
      }),
      event(
        "c-login",
        4,
        {
          type: "conflict_assigned",
          path: "src/auth/login.rs",
          base: "b",
          ours: "o",
          theirs: "t",
          label: "resolved",
          return_lane: "working",
        },
        "forged",
      ),
    ].join("\n"),
  ),
);
check(
  "FR-8.6 a conflict without the MOCK label is rejected and not shown as assigned",
  unlabeled.projection.cards[0]?.overlaps.length === 0 &&
    unlabeled.projection.cards[0]?.conflicts.length === 0 &&
    unlabeled.projection.rejected.map((item) => item.reason.type).join(" ") === "mock_label_required mock_label_required" &&
    unlabeled.lines.every((line) => !line.includes("assigned back") && !line.includes("overlap warning")),
);

const badLane = take(
  projectCodeLog(
    [
      event("c-login", 1, { type: "files_claimed", paths: ["src/auth/login.rs"], modules: [] }),
      event("c-login", 2, {
        type: "conflict_assigned",
        path: "src/auth/login.rs",
        base: "b",
        ours: "o",
        theirs: "t",
        label: "MOCK",
        return_lane: "merged",
      }),
    ].join("\n"),
  ),
);
check(
  "FR-8.6 a return lane other than working is rejected",
  badLane.projection.rejected[0]?.reason.type === "return_lane" && badLane.projection.cards[0]?.conflicts.length === 0,
);

const moduleClaim = take(
  projectCodeLog([event("c-mod", 1, { type: "files_claimed", paths: [], modules: ["src/billing"] })].join("\n")),
);
check(
  "FR-8.2 a module claim covers paths inside the module",
  coversPath(moduleClaim.projection.cards[0]!.hold, "src/billing/invoice.rs") &&
    !coversPath(moduleClaim.projection.cards[0]!.hold, "src/billing2/invoice.rs"),
);

const empty = take(projectCodeLog(""));
const blank = take(projectCodeLog("\n"));
check("an empty log does not invent cards", empty.projection.cards.length === 0 && blank.projection.cards.length === 0);

const duplicate = projectCodeLog(
  [
    event("c-a", 1, { type: "files_claimed", paths: ["src/a.rs"], modules: [] }, "same"),
    event("c-a", 2, { type: "files_claimed", paths: ["src/b.rs"], modules: [] }, "same"),
  ].join("\n"),
);
check(
  "duplicate and out-of-order events are refused",
  refusal(duplicate).startsWith("line 2: duplicate event id same"),
);

const forged = projectCodeLog(
  `${event("c-a", 1, { type: "files_claimed", paths: ["src/a.rs"], modules: [] }).slice(0, -1)},"extra":true}`,
);
check("a forged field is refused", refusal(forged).includes("event fields do not match"));

const broken = projectCodeLog("{");
check("a malformed line is reported with its number", refusal(broken).startsWith("line 1:"));

if (projected.ok) {
  const audit = projected.projection.cards.find((card) => card.id === "c-audit");
  check("path search keeps the sequenced card", audit !== undefined && cardPathText(audit).includes("src/auth/login.rs"));
}

if (failed > 0) {
  throw new Error(`${failed} codegraph acceptance checks failed`);
}
console.log("codegraph acceptance checks finished");
