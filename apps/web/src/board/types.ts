export interface LaneVisit {
  lane: string;
  entered_ms: number;
  left_ms: number | null;
}

export interface Eta {
  p50_ms: number;
  p80_ms: number;
  samples: number;
}

export type Evidence = "recorded" | "failed" | "not_recorded";
export type ConflictLevel = "unknown" | "clear" | "risk";

export interface PathOverlap {
  card_id: string;
  paths: string[];
}

export interface MergeIntel {
  conflict: {
    level: ConflictLevel;
    overlaps: PathOverlap[];
  };
  review: {
    agent_finished: Evidence;
    gates: Evidence;
    cross_family_review: Evidence;
    qa: Evidence;
    ci: Evidence;
  };
}

export interface ScreenshotRef {
  artifact_id: string;
  name: string;
  media_type: string;
  bytes: number;
  sha256: string;
  source: string;
}

export interface Card {
  id: string;
  title: string;
  lane: string;
  agent_id: string | null;
  branch: string | null;
  author_family: string | { other: string } | null;
  needs_input: string | null;
  blocked: string | null;
  ci_passed: boolean | null;
  pr: string | null;
  gate_failures: number;
  gates_note?: string | null;
  factory_machine?: string | null;
  factory_state?: string | null;
  factory_lane?: string | null;
  gates?: GateRow[];
  screenshots?: ScreenshotRef[];
  history: LaneVisit[];
  eta: Eta | null;
  merge_intel?: MergeIntel;
}

export interface GateRow {
  id: string;
  source: string;
  advisory: boolean;
  passed: boolean | null;
  evidence: string | null;
}

export interface LaneColumn {
  lane: string;
  cards: Card[];
}

export interface RejectedEvent {
  event_id: string;
  ts_ms: number;
  card_id: string;
  event_type: string;
  reason: unknown;
}

export interface BoardResponse {
  project_id: string;
  lanes: LaneColumn[];
  rejected: RejectedEvent[];
  factory_status?: string;
  factory_tickets?: Array<{ id: string; version: string; status: string }>;
}
