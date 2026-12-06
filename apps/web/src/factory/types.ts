import type { MergeIntel } from "../board/types";

export interface StageCard {
  id: string;
  title: string;
  agent_id: string | null;
  author_family: string | { other: string } | null;
  branch: string | null;
  state: StageState;
  elapsed_ms: number;
  gate_failures: number;
  blocked: string | null;
  needs_input: string | null;
  merge_intel?: MergeIntel;
}

export type StageState = "idle" | "running" | "waiting" | "passed" | "failed" | "skipped";

export interface StageNode {
  id: string;
  label: string;
  role: string;
  state: StageState;
  elapsed_ms: number;
  cards: StageCard[];
}

export interface CanvasEdge {
  from: string;
  to: string;
  kind: "forward" | "wait" | "resume" | "return";
}

export interface FactoryResponse {
  project_id: string;
  factory_status?: string;
  template: string;
  source: string;
  stages: StageNode[];
  edges: CanvasEdge[];
}
