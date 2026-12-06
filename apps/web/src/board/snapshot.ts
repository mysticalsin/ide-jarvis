import { LANE_LABEL } from "./format";

/** Same schema `jarvis-board` writes on an event-log snapshot. */
export const SNAPSHOT_SCHEMA = "jarvis.board.snapshot/v1";

/** Source string on a snapshot rebuilt from the event log. */
export const LIVE_SNAPSHOT_SOURCE = "event-log";

const LANE_ORDER = [
  "ideas",
  "specced",
  "ready",
  "working",
  "needs_you",
  "review",
  "qa",
  "ready_to_merge",
  "merged",
  "shipped",
  "learned",
  "dropped",
] as const;

export interface SnapshotFile {
  schema: string;
  label?: string;
  source: string;
  project_id: string;
  now_ms: number;
  lanes: Array<{ lane: string; label: string; cards: Array<{ id: string; title: string }> }>;
  rejected: unknown[];
}

/** Fixture document. It is not a projection of the event log. */
export function mockBoardSnapshot(): SnapshotFile {
  return {
    schema: SNAPSHOT_SCHEMA,
    label: "MOCK",
    source: "fixture",
    project_id: "fixture",
    now_ms: 0,
    lanes: LANE_ORDER.map((lane) => ({
      lane,
      label: LANE_LABEL[lane] ?? lane,
      cards: lane === "ideas" ? [{ id: "mock-card", title: "MOCK card" }] : [],
    })),
    rejected: [],
  };
}

/** A live export has the event-log schema and is not labelled MOCK. */
export function isLiveSnapshot(body: unknown): body is SnapshotFile {
  if (body == null || typeof body !== "object") return false;
  const record = body as Record<string, unknown>;
  return (
    record.schema === SNAPSHOT_SCHEMA &&
    record.source === LIVE_SNAPSHOT_SOURCE &&
    record.label !== "MOCK"
  );
}

export function downloadJson(filename: string, body: unknown): void {
  const blob = new Blob([`${JSON.stringify(body, null, 2)}\n`], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  URL.revokeObjectURL(url);
}
