/**
 * Types and helpers for the Calm Studio Workspace (Home, Inbox, My Tasks, Activity,
 * and Project Multi-View navigation). All data comes from live `jarvisd` event projections.
 */

export interface StudioSummary {
  active_projects: number;
  projects_needing_attention: number;
  open_tasks: number;
  running_agents: number;
  working_tasks: number;
  live_terminals: number;
  completed_tasks: number;
  needs_you: number;
  ready_to_merge: number;
  blocked_or_failed: number;
  inbox_count: number;
  connected_llms: number;
}

export interface StudioProjectRow {
  id: string;
  name: string;
  status: "needs_attention" | "in_progress" | "ready_to_ship" | "planning" | "idle";
  progress_pct: number;
  total_cards: number;
  active_cards: number;
  needs_you: number;
  working: number;
  review: number;
  qa: number;
  ready_to_merge: number;
  completed_cards: number;
  merge_conflicts: number;
  agents: string[];
  last_activity_ms: number | null;
  lanes: Record<string, number>;
}

export interface StudioTaskItem {
  project_id: string;
  project_name: string;
  card_id: string;
  title: string;
  lane: string;
  lane_label: string;
  agent_id: string | null;
  author_family: string | { other: string } | null;
  branch: string | null;
  needs_input: string | null;
  blocked: string | null;
  ci_passed: boolean | null;
  pr: string | null;
  gate_failures: number;
  size: string | null;
  entered_ms: number;
  updated_ms: number;
  touched_paths: string[];
  completed: boolean;
}

export interface StudioInboxItem {
  kind: "needs_you" | "attention" | "ready_to_merge" | "review_qa";
  project_id: string;
  project_name: string;
  card_id: string;
  title: string;
  lane: string;
  agent_id: string | null;
  branch: string | null;
  reason: string;
  ci_passed: boolean | null;
  pr: string | null;
  entered_ms: number;
}

export interface StudioActivityItem {
  id: string;
  seq: number;
  ts_ms: number;
  project_id: string;
  project_name: string;
  card_id: string;
  card_title: string;
  agent_id: string | null;
  event_type: string;
  category: "lifecycle" | "agent" | "review" | "gate" | "merge";
  tone: "accent" | "pass" | "wait" | "fail" | "muted";
  summary: string;
}

export interface StudioWorkspacePayload {
  generated_at_ms: number;
  summary: StudioSummary;
  projects: StudioProjectRow[];
  tasks: StudioTaskItem[];
  inbox: StudioInboxItem[];
  activity: StudioActivityItem[];
}

export async function fetchStudioWorkspace(
  options?: { project?: string; limit?: number; signal?: AbortSignal },
): Promise<StudioWorkspacePayload | null> {
  const params = new URLSearchParams();
  if (options?.project) params.set("project", options.project);
  if (options?.limit) params.set("limit", String(options.limit));
  const qs = params.toString();
  const url = qs ? `/v1/studio/workspace?${qs}` : "/v1/studio/workspace";
  try {
    const res = await fetch(url, { cache: "no-store", signal: options?.signal });
    if (!res.ok) return null;
    return (await res.json()) as StudioWorkspacePayload;
  } catch {
    return null;
  }
}

export function notifyStudioRefresh() {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent("jarvis-studio-refresh"));
  }
}

const PROJECT_TONES = ["blue", "emerald", "amber", "rose", "cyan", "slate"] as const;
export type ProjectTone = (typeof PROJECT_TONES)[number];

export function projectTone(projectId: string): ProjectTone {
  let hash = 0;
  for (let i = 0; i < projectId.length; i += 1) {
    hash = (hash * 31 + projectId.charCodeAt(i)) | 0;
  }
  return PROJECT_TONES[Math.abs(hash) % PROJECT_TONES.length];
}

export function initialsOf(raw: string | null | undefined): string {
  if (!raw) return "JR";
  const parts = raw
    .trim()
    .split(/[\s_-]+/)
    .filter(Boolean);
  if (parts.length === 0) return "JR";
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return `${parts[0][0]}${parts[1][0]}`.toUpperCase();
}

export function projectStatusMeta(status: StudioProjectRow["status"]): {
  label: string;
  tone: "fail" | "accent" | "pass" | "muted";
} {
  switch (status) {
    case "needs_attention":
      return { label: "Needs Attention", tone: "fail" };
    case "ready_to_ship":
      return { label: "Ready to Ship", tone: "pass" };
    case "in_progress":
      return { label: "In Progress", tone: "accent" };
    case "planning":
      return { label: "Planning", tone: "muted" };
    default:
      return { label: "Idle", tone: "muted" };
  }
}

export function taskPriorityBars(lane: string, blocked: string | null, gateFailures: number): {
  level: 1 | 2 | 3 | 4;
  urgent: boolean;
  label: string;
} {
  if (blocked || gateFailures > 0) return { level: 4, urgent: true, label: "Blocked / gate failed" };
  if (lane === "needs_you") return { level: 4, urgent: true, label: "Needs your input" };
  if (lane === "ready_to_merge") return { level: 3, urgent: false, label: "Ready to merge" };
  if (lane === "working" || lane === "review" || lane === "qa") {
    return { level: 3, urgent: false, label: "Active" };
  }
  if (lane === "ready" || lane === "specced") return { level: 2, urgent: false, label: "Queued" };
  return { level: 1, urgent: false, label: "Backlog" };
}

export function formatRelativeTime(tsMs: number, nowMs = Date.now()): string {
  if (!Number.isFinite(tsMs) || tsMs <= 0) return "—";
  if (tsMs < 1_000_000_000_000) return `t=${tsMs}`;
  const diffSec = Math.max(0, Math.floor((nowMs - tsMs) / 1000));
  if (diffSec < 60) return "just now";
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr}h ago`;
  const diffDays = Math.floor(diffHr / 24);
  if (diffDays < 7) return `${diffDays}d ago`;
  try {
    return new Date(tsMs).toLocaleDateString(undefined, { month: "short", day: "numeric" });
  } catch {
    return `${diffDays}d ago`;
  }
}

export function timeGreeting(date = new Date()): string {
  const hour = date.getHours();
  if (hour < 12) return "Good morning";
  if (hour < 18) return "Good afternoon";
  return "Good evening";
}

export function formattedToday(date = new Date()): string {
  try {
    return date.toLocaleDateString(undefined, {
      weekday: "long",
      month: "long",
      day: "numeric",
    });
  } catch {
    return "Today";
  }
}

const PINNED_STORAGE_KEY = "jarvis.studio.pinned.v1";

export function readPinnedKeys(): Set<string> {
  try {
    const raw = window.localStorage.getItem(PINNED_STORAGE_KEY);
    if (!raw) return new Set();
    const parsed = JSON.parse(raw) as unknown;
    return Array.isArray(parsed)
      ? new Set(parsed.filter((v): v is string => typeof v === "string"))
      : new Set();
  } catch {
    return new Set();
  }
}

export function togglePinnedKey(key: string): Set<string> {
  const next = readPinnedKeys();
  if (next.has(key)) next.delete(key);
  else next.add(key);
  try {
    window.localStorage.setItem(PINNED_STORAGE_KEY, JSON.stringify([...next]));
  } catch {
    // Ignore storage quota / private mode failures.
  }
  return next;
}

export function taskPinKey(projectId: string, cardId: string): string {
  return `${projectId}:${cardId}`;
}

export function slugifyId(raw: string, fallback: string): string {
  const slug = raw
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 48);
  return slug || fallback;
}
