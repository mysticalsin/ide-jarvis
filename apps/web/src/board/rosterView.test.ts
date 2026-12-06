import {
  EMPTY_ROSTER_QUERY,
  viewRoster,
  worstRisk,
  type RosterAgent,
  type RosterQuery,
  type RosterRisk,
  type RosterSort,
} from "./rosterView.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

function query(partial: Partial<RosterQuery>): RosterQuery {
  return { ...EMPTY_ROSTER_QUERY, ...partial };
}

const FAMILIES = ["anthropic", "open_ai", "google"] as const;
const LANES = ["needs_you", "working", "review", "idle"] as const;
const RISKS: readonly RosterRisk[] = ["fail", "wait", "idle", "pass"];

function waveAgent(index: number): RosterAgent {
  const n = index + 1;
  return {
    id: `agent-${String(n).padStart(3, "0")}`,
    family: FAMILIES[index % FAMILIES.length] ?? "anthropic",
    lane: LANES[index % LANES.length] ?? "idle",
    risk: RISKS[index % RISKS.length] ?? "idle",
  };
}

const hundred: RosterAgent[] = Array.from({ length: 100 }, (_, index) => waveAgent(index));

function ids(agents: readonly RosterAgent[]): string[] {
  return agents.map((agent) => agent.id);
}

function sameSet(left: readonly string[], right: readonly string[]): boolean {
  if (left.length !== right.length) return false;
  const a = [...left].sort();
  const b = [...right].sort();
  return a.every((id, index) => id === b[index]);
}

function noDupes(agents: readonly RosterAgent[]): boolean {
  return new Set(ids(agents)).size === agents.length;
}

function orderedBy(agents: readonly RosterAgent[], sort: RosterSort): boolean {
  for (let index = 1; index < agents.length; index += 1) {
    const prev = agents[index - 1];
    const next = agents[index];
    if (!prev || !next) return false;
    let delta = 0;
    if (sort === "family") delta = prev.family.localeCompare(next.family);
    else if (sort === "lane") {
      const lanes = ["needs_you", "working", "review", "qa", "ready_to_merge", "ready", "idle"];
      const rank = (lane: string) => {
        const found = lanes.indexOf(lane);
        return found === -1 ? lanes.length : found;
      };
      delta = rank(prev.lane) - rank(next.lane);
    } else if (sort === "risk") {
      const risks = ["fail", "wait", "idle", "pass"];
      delta = risks.indexOf(prev.risk) - risks.indexOf(next.risk);
    }
    if (delta > 0) return false;
    if (delta === 0 && prev.id.localeCompare(next.id) > 0) return false;
    if (sort === "name" && prev.id.localeCompare(next.id) > 0) return false;
  }
  return true;
}

const byName = viewRoster(hundred, query({ text: "AgEnT-010" }));
check(
  "roster filter by agent id keeps case-insensitive substring matches",
  byName.length === 1 && byName[0]?.id === "agent-010",
);

const byFamily = viewRoster(hundred, query({ family: "open_ai" }));
check(
  "roster filter by model family keeps that family only",
  byFamily.length === 33 && byFamily.every((agent) => agent.family === "open_ai"),
);

const byLane = viewRoster(hundred, query({ lane: "needs_you" }));
check(
  "roster filter by lane keeps agents in that lane",
  byLane.length === 25 && byLane.every((agent) => agent.lane === "needs_you"),
);

const byRisk = viewRoster(hundred, query({ risk: "fail" }));
check(
  "roster filter by risk keeps agents at that risk",
  byRisk.length === 25 && byRisk.every((agent) => agent.risk === "fail"),
);

const nameOrder = viewRoster([...hundred].reverse(), query({ sort: "name" }));
const familyOrder = viewRoster([...hundred].reverse(), query({ sort: "family" }));
const laneOrder = viewRoster([...hundred].reverse(), query({ sort: "lane" }));
const riskOrder = viewRoster([...hundred].reverse(), query({ sort: "risk" }));
check(
  "roster sort by name, model, lane, and risk is a stable order with name ties",
  nameOrder.length === 100 &&
    orderedBy(nameOrder, "name") &&
    orderedBy(familyOrder, "family") &&
    orderedBy(laneOrder, "lane") &&
    orderedBy(riskOrder, "risk") &&
    sameSet(ids(nameOrder), ids(hundred)),
);

const before = ids(hundred).join(",");
const narrowed = viewRoster(hundred, query({ family: "google", sort: "risk" }));
const complement = hundred.filter((agent) => agent.family !== "google");
check(
  "a roster of 100 agents filters and sorts without dropping or duplicating ids",
  noDupes(narrowed) &&
    narrowed.length + complement.length === 100 &&
    narrowed.every((agent) => agent.family === "google") &&
    orderedBy(narrowed, "risk") &&
    sameSet(ids(narrowed).concat(ids(complement)), ids(hundred)) &&
    ids(hundred).join(",") === before,
);

const open = viewRoster(hundred, EMPTY_ROSTER_QUERY);
check(
  "an empty filter returns every agent",
  open.length === 100 && sameSet(ids(open), ids(hundred)) && orderedBy(open, "name"),
);

check(
  "the worst risk on an agent is fail, then wait, then idle, then clear",
  worstRisk([]) === "idle" &&
    worstRisk(["pass", "idle"]) === "idle" &&
    worstRisk(["pass", "wait"]) === "wait" &&
    worstRisk(["pass", "wait", "fail"]) === "fail",
);

const combined = viewRoster(hundred, query({ text: "agent-0", family: "anthropic", lane: "working", risk: "wait" }));
check(
  "combined roster filters keep only agents that match every field",
  combined.length === 8 &&
    combined.every(
      (agent) =>
        agent.id.includes("agent-0") &&
        agent.family === "anthropic" &&
        agent.lane === "working" &&
        agent.risk === "wait",
    ),
);

if (failed > 0) {
  throw new Error(`${failed} roster criterion failed`);
}
