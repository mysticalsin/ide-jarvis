import type { BoardResponse, Card, Evidence, MergeIntel } from "./types";

/** Same labels `jarvisctl board` prints. */
export const LANE_LABEL: Record<string, string> = {
  ideas: "Ideas",
  specced: "Specced",
  ready: "Ready",
  working: "Working",
  needs_you: "Needs you",
  review: "In review",
  qa: "QA",
  ready_to_merge: "Ready to merge",
  merged: "Merged",
  shipped: "Shipped",
  learned: "Learned",
  dropped: "Dropped",
};

const ETA_LANES = new Set(["working", "review", "qa"]);

/** Same duration text as `jarvisctl`: `35m`, `60s`, `16.2h`. */
export function formatMs(ms: number): string {
  const seconds = Math.trunc(ms / 1000);
  if (seconds < 90) return `${seconds}s`;
  if (seconds < 5400) return `${Math.trunc(seconds / 60)}m`;
  return `${(seconds / 3600).toFixed(1)}h`;
}

export function inLaneMs(card: Card, nowMs: number): number {
  const visit = card.history[card.history.length - 1];
  return visit ? nowMs - visit.entered_ms : 0;
}

const WALL_CLOCK_FLOOR_MS = 1_000_000_000_000;

/** Epoch-safe elapsed time for UI badges; ignores logical-clock fixtures vs Date.now(). */
export function inLaneUiMs(card: Card, nowMs: number): number | null {
  const visit = card.history[card.history.length - 1];
  if (!visit || visit.entered_ms <= 0) return null;
  if (nowMs >= WALL_CLOCK_FLOOR_MS && visit.entered_ms < WALL_CLOCK_FLOOR_MS) return null;
  return Math.max(0, nowMs - visit.entered_ms);
}

/** Human-calm duration for UI badges, matching formatMs under 48h and hiding bogus multi-year ages. */
export function formatUiMs(ms: number | null): string {
  if (ms == null || !Number.isFinite(ms) || ms < 0) return "";
  const seconds = Math.trunc(ms / 1000);
  if (seconds < 172_800) return formatMs(ms);
  if (seconds < 86_400 * 365) return `${Math.floor(seconds / 86_400)}d`;
  return "";
}

export function familyLabel(family: Card["author_family"]): string {
  if (family == null) return "—";
  if (typeof family === "string") return family;
  return family.other;
}

export function reasonLabel(reason: unknown): string {
  if (typeof reason === "string") return reason;
  if (reason && typeof reason === "object" && !Array.isArray(reason)) {
    const keys = Object.keys(reason as Record<string, unknown>);
    if (keys.length === 1) return keys[0] ?? JSON.stringify(reason);
  }
  return JSON.stringify(reason);
}

export function lastMessage(card: Card, streamed: string | undefined): string {
  return card.needs_input ?? streamed ?? "—";
}

/** Silence in the log. Never a pass. */
export function notRecordedIntel(): MergeIntel {
  const missing: Evidence = "not_recorded";
  return {
    conflict: { level: "unknown", overlaps: [] },
    review: {
      agent_finished: missing,
      gates: missing,
      cross_family_review: missing,
      qa: missing,
      ci: missing,
    },
  };
}

export function intelOf(card: Card): MergeIntel {
  return card.merge_intel ?? notRecordedIntel();
}

export function evidenceWord(state: string): string {
  if (state === "recorded") return "recorded";
  if (state === "failed") return "failed";
  return "not recorded";
}

export function conflictText(conflict: MergeIntel["conflict"]): string {
  if (conflict.level !== "risk") return conflict.level;
  const parts = conflict.overlaps.map((overlap) => `${overlap.card_id} ${overlap.paths.join(",")}`);
  return `risk ${parts.join("; ")}`;
}

/** Same line `jarvisctl` prints for one card. */
export function formatIntelLine(id: string, intel: MergeIntel): string {
  const review = intel.review;
  return `  ${pad(id, 14)} conflict ${conflictText(intel.conflict)} | agent ${evidenceWord(review.agent_finished)} | gates ${evidenceWord(review.gates)} | review ${evidenceWord(review.cross_family_review)} | qa ${evidenceWord(review.qa)} | ci ${evidenceWord(review.ci)}`;
}

/** Lines that match `jarvisctl board`, including the trailing newline. */
export function formatBoardLines(board: BoardResponse, nowMs: number): string {
  const lines: string[] = [];
  for (const column of board.lanes) {
    const label = LANE_LABEL[column.lane] ?? column.lane;
    lines.push(`${label} (${column.cards.length})`);
    for (const card of column.cards) {
      lines.push(cardLine(column.lane, card, nowMs));
    }
  }
  lines.push("");
  lines.push("Merge intelligence");
  const cards = board.lanes.flatMap((column) => column.cards);
  cards.sort((left, right) => (left.id < right.id ? -1 : left.id > right.id ? 1 : 0));
  for (const card of cards) {
    lines.push(formatIntelLine(card.id, intelOf(card)));
  }
  if (board.rejected.length > 0) {
    lines.push("");
    lines.push(`Rejected events (${board.rejected.length}):`);
    for (const rejected of board.rejected) {
      lines.push(`  ${rejected.event_id}: ${debugReason(rejected.reason)}`);
    }
  }
  return `${lines.join("\n")}\n`;
}

function cardLine(lane: string, card: Card, nowMs: number): string {
  const agent = card.agent_id ?? "-";
  let line = `  ${pad(card.id, 14)} ${pad(agent, 10)} in lane ${formatMs(inLaneMs(card, nowMs))}`;
  if (card.needs_input) line += ` | waiting on you: ${card.needs_input}`;
  if (card.blocked) line += ` | BLOCKED: ${card.blocked}`;
  if (card.gate_failures > 0) line += ` | gate failures ${card.gate_failures}`;
  if (card.eta) {
    line += ` | ETA p50 ${formatMs(card.eta.p50_ms)} p80 ${formatMs(card.eta.p80_ms)} (n=${card.eta.samples})`;
  } else if (ETA_LANES.has(lane)) {
    line += " | ETA: not enough history";
  }
  return line;
}

function pad(value: string, width: number): string {
  return value.length >= width ? value : value + " ".repeat(width - value.length);
}

function debugReason(reason: unknown): string {
  if (typeof reason === "string") return reason;
  if (reason && typeof reason === "object" && !Array.isArray(reason)) {
    const entries = Object.entries(reason as Record<string, unknown>);
    if (entries.length === 1) {
      const [name, inner] = entries[0];
      if (inner == null) return name;
      if (typeof inner === "object" && !Array.isArray(inner)) {
        const fields = Object.entries(inner)
          .map(([key, value]) => `${key}: ${debugField(value)}`)
          .join(", ");
        return fields.length > 0 ? `${name} { ${fields} }` : name;
      }
    }
  }
  return JSON.stringify(reason);
}

function debugField(value: unknown): string {
  if (typeof value === "string") return JSON.stringify(value);
  return String(value);
}
