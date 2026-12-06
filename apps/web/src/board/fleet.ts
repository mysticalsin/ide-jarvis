import { familyLabel, inLaneMs } from "./format";
import { worstRisk, type RosterRisk } from "./rosterView";
import type { BoardResponse, Card } from "./types";

export type CardTone = "pass" | "fail" | "wait" | "idle";

export interface FleetAgent {
  id: string;
  family: string;
  lane: string;
  risk: RosterRisk;
}

const ACTIVE_LANES = ["needs_you", "working", "review", "qa", "ready_to_merge"] as const;

/** Green is a one-key decision, amber needs a judgment, red is blocked or failing. */
export function cardTone(lane: string, card: Card): CardTone {
  if (card.blocked || card.gate_failures > 0) return "fail";
  if (lane === "needs_you" || card.needs_input) return "wait";
  if ((lane === "ready_to_merge" && card.ci_passed === true) || lane === "merged" || lane === "shipped") {
    return "pass";
  }
  return "idle";
}

export function laneCount(board: BoardResponse, lane: string): number {
  return board.lanes.find((column) => column.lane === lane)?.cards.length ?? 0;
}

export function longestWaitMs(cards: Card[], nowMs: number): number | null {
  if (cards.length === 0) return null;
  return cards.reduce((max, card) => Math.max(max, inLaneMs(card, nowMs)), 0);
}

function agentLane(board: BoardResponse, id: string): string {
  for (const lane of ACTIVE_LANES) {
    const column = board.lanes.find((item) => item.lane === lane);
    if (column?.cards.some((card) => card.agent_id === id)) return lane;
  }
  for (const column of board.lanes) {
    if (column.cards.some((card) => card.agent_id === id)) return column.lane;
  }
  return "idle";
}

function agentRisk(board: BoardResponse, id: string): RosterRisk {
  const risks: RosterRisk[] = [];
  for (const column of board.lanes) {
    for (const card of column.cards) {
      if (card.agent_id === id) risks.push(cardTone(column.lane, card));
    }
  }
  return worstRisk(risks);
}

/** Every agent on a card, plus registered agents that are not on the board yet. */
export function fleetRoster(
  board: BoardResponse,
  registered: ReadonlyArray<{ id: string; family: string }>,
): FleetAgent[] {
  const families = new Map<string, string>();
  for (const column of board.lanes) {
    for (const card of column.cards) {
      if (!card.agent_id || families.has(card.agent_id)) continue;
      families.set(card.agent_id, familyLabel(card.author_family));
    }
  }
  for (const agent of registered) {
    if (!families.has(agent.id)) families.set(agent.id, agent.family);
  }
  return [...families.entries()]
    .map(([id, family]) => ({ id, family, lane: agentLane(board, id), risk: agentRisk(board, id) }))
    .sort((a, b) => a.id.localeCompare(b.id));
}
