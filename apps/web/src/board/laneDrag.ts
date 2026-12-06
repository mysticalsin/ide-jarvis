/** Operator drag rules for the fleet board.
 *
 * A drop does not move a card. It either posts a command the board already
 * accepts, or it refuses. Merged, and every other earned lane, still change
 * only when an event says so.
 */

export const MERGED_DRAG_REFUSAL = "Nobody drags a card into Merged.";
export const TERMINAL_DRAG_REFUSAL = "Learned and Dropped reject later events.";
export const EVENT_ONLY_DRAG_REFUSAL = "That lane changes only when an event says so.";
export const SPEC_DRAG_NOTICE =
  "Approve the spec on the card. A drag does not emit spec_approved.";

export type LaneDrag =
  | { outcome: "stay" }
  | { outcome: "command"; action: "ready" | "drop" }
  | { outcome: "needs_spec" }
  | { outcome: "refuse"; message: string };

const TERMINAL = new Set(["learned", "dropped"]);

export function laneDrag(fromLane: string, toLane: string): LaneDrag {
  if (fromLane === toLane) return { outcome: "stay" };
  if (TERMINAL.has(fromLane)) {
    return { outcome: "refuse", message: TERMINAL_DRAG_REFUSAL };
  }
  if (toLane === "merged") {
    return { outcome: "refuse", message: MERGED_DRAG_REFUSAL };
  }
  if (toLane === "dropped") return { outcome: "command", action: "drop" };
  if (fromLane === "specced" && toLane === "ready") return { outcome: "command", action: "ready" };
  if (fromLane === "ideas" && toLane === "specced") return { outcome: "needs_spec" };
  return { outcome: "refuse", message: EVENT_ONLY_DRAG_REFUSAL };
}

export function laneDragNotice(decision: LaneDrag): string | null {
  if (decision.outcome === "needs_spec") return SPEC_DRAG_NOTICE;
  if (decision.outcome === "refuse") return decision.message;
  return null;
}

export function dropHint(decision: LaneDrag): "allow" | "refuse" | "spec" | null {
  switch (decision.outcome) {
    case "command":
      return "allow";
    case "needs_spec":
      return "spec";
    case "refuse":
      return "refuse";
    case "stay":
      return null;
  }
}

/** Next lane in board order. `proposed` is the lane already highlighted. */
export function proposeLane(
  lanes: readonly string[],
  fromLane: string,
  proposed: string | null,
  direction: 1 | -1,
): string {
  if (lanes.length === 0) return fromLane;
  const origin = proposed != null && lanes.includes(proposed) ? proposed : fromLane;
  const index = lanes.indexOf(origin);
  const start = index < 0 ? 0 : index;
  return lanes[(start + direction + lanes.length) % lanes.length] ?? fromLane;
}

/** Parse the `--motion-card` token. Empty or invalid input is 0. */
export function motionCardMs(raw: string): number {
  const text = raw.trim();
  if (text.length === 0) return 0;
  const value = Number.parseFloat(text);
  if (!Number.isFinite(value) || value < 0) return 0;
  if (text.endsWith("ms")) return value;
  if (text.endsWith("s")) return value * 1000;
  return value;
}
