/** Events from the overlap log. Field names match `jarvis-codegraph` JSON. */

export interface SpecTouchedPaths {
  type: "spec_touched_paths_recorded";
  spec_ref: string;
  paths: string[];
}

export interface OverlapPeer {
  card_id: string;
  shared_paths: string[];
  overlap_per_ten_thousand: number;
}

export interface OverlapPredicted {
  type: "overlap_predicted";
  graph_label: string;
  expanded_paths: string[];
  overlaps: OverlapPeer[];
  threshold_per_ten_thousand: number;
  warned: boolean;
}

export interface FilesClaimed {
  type: "files_claimed";
  paths: string[];
  modules: string[];
}

export interface ClaimWaiting {
  type: "claim_waiting";
  holders: string[];
  paths: string[];
  modules: string[];
}

export interface ClaimSequenced {
  type: "claim_sequenced";
  after: string[];
  paths: string[];
  modules: string[];
}

export interface ClaimReleased {
  type: "claim_released";
  paths: string[];
  modules: string[];
}

export interface CardClosed {
  type: "card_closed";
  reason: string;
}

export interface ConflictAssigned {
  type: "conflict_assigned";
  path: string;
  base: string;
  ours: string;
  theirs: string;
  label: string;
  return_lane: string;
}

export type CodeKind =
  | SpecTouchedPaths
  | OverlapPredicted
  | FilesClaimed
  | ClaimWaiting
  | ClaimSequenced
  | ClaimReleased
  | CardClosed
  | ConflictAssigned;

export interface CodeEvent {
  id: string;
  seq: number;
  ts_ms: number;
  org_id: string;
  project_id: string;
  card_id: string;
  kind: CodeKind;
}

export interface Hold {
  paths: string[];
  modules: string[];
}

export interface AssignedConflict {
  path: string;
  base: string;
  ours: string;
  theirs: string;
  label: string;
  return_lane: string;
}

export interface CardState {
  id: string;
  spec_ref: string | null;
  touched: string[];
  expanded: string[];
  hold: Hold;
  waiting_holders: string[];
  waiting_paths: string[];
  waiting_modules: string[];
  sequenced_after: string[];
  sequenced_paths: string[];
  sequenced_modules: string[];
  closed: boolean;
  threshold_per_ten_thousand: number | null;
  overlaps: OverlapPeer[];
  warned: boolean;
  graph_label: string | null;
  conflicts: AssignedConflict[];
}

export type ProjectRejection =
  | { type: "already_recorded" }
  | { type: "empty_claim" }
  | { type: "claim_held"; path: string; holder: string }
  | { type: "release_without_claim"; path: string }
  | { type: "wait_without_holder"; holder: string }
  | { type: "unknown_card" }
  | { type: "mock_label_required" }
  | { type: "return_lane" }
  | { type: "conflict_owner_mismatch"; path: string };

export interface OverlapProjection {
  cards: CardState[];
  sequence_order: string[];
  rejected: Array<{ id: string; reason: ProjectRejection }>;
}

export type CardOverlap = "warning" | "clear" | "not_recorded";
