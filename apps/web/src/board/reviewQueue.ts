import { inLaneMs, intelOf, reasonLabel } from "./format";
import type { BoardResponse, Card, ConflictLevel, RejectedEvent } from "./types";

/** Tooltip and disabled label when no registered agent is another family. */
export const NO_OTHER_FAMILY = "no reviewer from another model family";

export interface QueueAgent {
  id: string;
  family: string;
}

/** One In-review card still waiting for a reviewer from another model family. */
export interface ReviewQueueRow {
  card: Card;
  rank: number;
  risk: ConflictLevel;
  waitMs: number;
  reviewer: QueueAgent | null;
  sameFamily: RejectedEvent[];
}

export function authorFamilyKey(family: Card["author_family"]): string {
  if (family == null) return "";
  if (typeof family === "string") return family;
  return family.other;
}

/**
 * First registered agent whose family differs from the author.
 * Registration order is the daemon's order. An empty author family matches
 * any registered agent, the same rule as `other_family` in jarvisd.
 */
export function otherFamilyReviewer(author: Card["author_family"], agents: QueueAgent[]): QueueAgent | null {
  const key = authorFamilyKey(author);
  return agents.find((agent) => agent.family !== key) ?? null;
}

export function isSameFamilyReason(reason: unknown): boolean {
  return reasonLabel(reason) === "SameFamilyReview";
}

function riskOrder(level: ConflictLevel): number {
  if (level === "risk") return 0;
  if (level === "unknown") return 1;
  return 2;
}

/**
 * In-review cards whose cross-family review is still unrecorded.
 * Order: conflict risk, then gate failures, then longest wait, then card id.
 * A recorded cross-family review is already a verdict, so it stays off the queue.
 */
export function reviewQueue(board: BoardResponse, agents: QueueAgent[], nowMs: number): ReviewQueueRow[] {
  const waiting = board.lanes
    .filter((column) => column.lane === "review")
    .flatMap((column) => column.cards)
    .filter((card) => intelOf(card).review.cross_family_review !== "recorded");

  const ranked = waiting
    .map((card) => {
      const intel = intelOf(card);
      return {
        card,
        rank: 0,
        risk: intel.conflict.level,
        waitMs: inLaneMs(card, nowMs),
        reviewer: otherFamilyReviewer(card.author_family, agents),
        sameFamily: board.rejected.filter((row) => row.card_id === card.id && isSameFamilyReason(row.reason)),
      };
    })
    .sort((left, right) => {
      const byRisk = riskOrder(left.risk) - riskOrder(right.risk);
      if (byRisk !== 0) return byRisk;
      const byFailures = right.card.gate_failures - left.card.gate_failures;
      if (byFailures !== 0) return byFailures;
      const byWait = right.waitMs - left.waitMs;
      if (byWait !== 0) return byWait;
      if (left.card.id < right.card.id) return -1;
      if (left.card.id > right.card.id) return 1;
      return 0;
    });

  return ranked.map((row, index) => ({ ...row, rank: index + 1 }));
}
