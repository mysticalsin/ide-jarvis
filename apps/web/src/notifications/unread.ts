/** Browser-local read cursor. The event log does not store these ids. */

export interface NotificationItem {
  id: string;
  card_id: string;
  project_id: string;
  ts_ms: number;
  seq: number;
  event_type: string;
  title: string;
  detail: string;
  tone: "action" | "fail" | "info";
  agent_id?: string;
}

export interface SeenStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

/** Sample rows for `?mock=1`. They are not events. */
export const MOCK_NOTIFICATIONS: NotificationItem[] = [
  {
    id: "mock-needs-you",
    card_id: "mock-card",
    project_id: "mock",
    ts_ms: 2,
    seq: 2,
    event_type: "agent_needs_input",
    title: "Needs you",
    detail: "MOCK permission prompt that is not an event",
    tone: "action",
  },
  {
    id: "mock-gate",
    card_id: "mock-card",
    project_id: "mock",
    ts_ms: 1,
    seq: 1,
    event_type: "gate_result",
    title: "Gate failed",
    detail: "MOCK gate that is not an event",
    tone: "fail",
  },
];

export function seenKey(project: string): string {
  return `jarvis.notifications.seen.${project}`;
}

/** Ids in `ids` that are missing from `seen`. */
export function unreadCount(ids: readonly string[], seen: ReadonlySet<string>): number {
  let count = 0;
  for (const id of ids) {
    if (!seen.has(id)) count += 1;
  }
  return count;
}

export function loadSeen(project: string, storage: SeenStorage): Set<string> {
  const raw = storage.getItem(seenKey(project));
  if (!raw) return new Set();
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((id): id is string => typeof id === "string"));
  } catch {
    return new Set();
  }
}

export function saveSeen(project: string, seen: ReadonlySet<string>, storage: SeenStorage): void {
  storage.setItem(seenKey(project), JSON.stringify([...seen]));
}
