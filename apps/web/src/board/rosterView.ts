/** View over the fleet roster. The roster itself is a projection of the board and the registry. */

export type RosterRisk = "pass" | "fail" | "wait" | "idle";

export interface RosterAgent {
  id: string;
  family: string;
  lane: string;
  risk: RosterRisk;
}

export type RosterSort = "name" | "family" | "lane" | "risk";

export interface RosterQuery {
  text: string;
  family: string;
  lane: string;
  risk: "" | RosterRisk;
  sort: RosterSort;
}

export const EMPTY_ROSTER_QUERY: RosterQuery = {
  text: "",
  family: "",
  lane: "",
  risk: "",
  sort: "name",
};

const LANE_ORDER = [
  "needs_you",
  "working",
  "review",
  "qa",
  "ready_to_merge",
  "ready",
  "specced",
  "ideas",
  "merged",
  "shipped",
  "learned",
  "dropped",
  "idle",
] as const;

const RISK_ORDER: readonly RosterRisk[] = ["fail", "wait", "idle", "pass"];

function rank(order: readonly string[], value: string): number {
  const index = order.indexOf(value);
  return index === -1 ? order.length : index;
}

export function laneRank(lane: string): number {
  return rank(LANE_ORDER, lane);
}

export function rosterFilterActive(query: RosterQuery): boolean {
  return query.text.trim() !== "" || query.family !== "" || query.lane !== "" || query.risk !== "";
}

/** Fail beats wait, wait beats idle, idle beats a clear card. An agent with no card is idle. */
export function worstRisk(risks: readonly RosterRisk[]): RosterRisk {
  if (risks.length === 0) return "idle";
  return risks.reduce((worst, risk) => (rank(RISK_ORDER, risk) < rank(RISK_ORDER, worst) ? risk : worst));
}

/** Filter, then sort. The input array is left unchanged. Ties break by agent id. */
export function viewRoster(roster: readonly RosterAgent[], query: RosterQuery): RosterAgent[] {
  const text = query.text.trim().toLowerCase();
  const filtered = roster.filter((agent) => {
    if (text && !agent.id.toLowerCase().includes(text)) return false;
    if (query.family && agent.family !== query.family) return false;
    if (query.lane && agent.lane !== query.lane) return false;
    if (query.risk && agent.risk !== query.risk) return false;
    return true;
  });
  const sort = query.sort;
  return filtered.slice().sort((a, b) => {
    let delta = 0;
    if (sort === "family") delta = a.family.localeCompare(b.family);
    else if (sort === "lane") delta = laneRank(a.lane) - laneRank(b.lane);
    else if (sort === "risk") delta = rank(RISK_ORDER, a.risk) - rank(RISK_ORDER, b.risk);
    if (delta !== 0) return delta;
    return a.id.localeCompare(b.id);
  });
}
