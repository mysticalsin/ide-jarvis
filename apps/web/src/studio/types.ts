export interface LoopBudgets {
  max_iterations: number;
  max_tokens: number;
}

export interface HarnessFile {
  id: string;
  version: string;
  instructions: string;
  model_routing: string;
  context_policy: string;
  memory_policy: string;
  skills: string[];
  tools: string[];
  permissions: string[];
  loop_budgets: LoopBudgets;
  stop_conditions: string[];
}

export interface TaskMatchRules {
  task_types: string[];
  keywords: string[];
  path_patterns: string[];
  lanes: string[];
  sizes: string[];
  priority: number;
  enabled: boolean;
}

export type HarnessAccent = "blue" | "amber" | "emerald" | "violet" | "rose" | "cyan";

export interface HarnessProfile {
  id: string;
  name: string;
  tagline: string;
  accent: string;
  file: HarnessFile;
  task_match: TaskMatchRules;
  builtin: boolean;
  updated_at_ms: number;
}

export interface CatalogSnapshot {
  project: string;
  auto_select_enabled: boolean;
  default_harness_id: string;
  profiles: HarnessProfile[];
  card_pins: Record<string, string>;
  supported_task_types: string[];
}

export interface TaskSelectionRequest {
  title: string;
  description?: string;
  task_type?: string | null;
  lane?: string | null;
  size?: string | null;
  touched_paths?: string[];
  card_id?: string | null;
  override_harness_id?: string | null;
}

export interface MatchedSignals {
  task_types: string[];
  keywords: string[];
  paths: string[];
  lanes: string[];
  sizes: string[];
}

export interface RankedCandidate {
  id: string;
  name: string;
  version: string;
  accent: string;
  score: number;
  confidence: number;
  enabled: boolean;
  reasons: string[];
}

export interface TaskSelectionResult {
  selected: HarnessProfile;
  selection_mode: "auto" | "manual_override" | "fallback" | string;
  confidence: number;
  score: number;
  reasons: string[];
  matched_signals: MatchedSignals;
  candidates: RankedCandidate[];
  pinned_on_card: boolean;
  rollout_version: string | null;
}

export interface VersionRecord {
  path: string;
  file: HarnessFile;
}

export interface EvalCase {
  id: string;
  title: string;
  mandatory: boolean;
  input: string;
}

export interface ReplayReport {
  candidate: string;
  baseline: string;
  candidate_passed: number;
  baseline_passed: number;
  case_count: number;
  candidate_cost: number;
  baseline_cost: number;
  candidate_tokens: number;
  baseline_tokens: number;
  candidate_duration_ms: number;
  baseline_duration_ms: number;
  model_calls: number;
  source: string;
  passed: boolean;
}

export interface RolloutView {
  candidate: string;
  baseline: string;
  share_percent: number;
  live_fleet_metrics: string;
  live_agents_connected: boolean;
}

export interface Approval {
  action: string;
  version: string;
  by: string;
  evidence: string;
  deployed_to_live_agents: boolean;
  effect: string;
}

export interface Snapshot {
  production: string | null;
  versions: VersionRecord[];
  eval_set: { frozen: boolean; agents_can_edit: boolean; cases: EvalCase[] };
  offers: { id: string }[];
  replay: ReplayReport | null;
  rollout: RolloutView | null;
  approvals: Approval[];
  mock_live_fleet_metrics: string;
  mock_promotion_deploy: string;
  promotion_effect: string;
  deployed_to_live_agents: boolean;
}

export interface FieldChange {
  field: string;
  before: string;
  after: string;
}

export interface DiffReport {
  from: string;
  to: string;
  changes: FieldChange[];
}

export async function selectHarnessForTask(
  project: string,
  req: TaskSelectionRequest,
  signal?: AbortSignal,
): Promise<TaskSelectionResult | null> {
  try {
    const response = await fetch(
      `/v1/projects/${encodeURIComponent(project)}/harness/select`,
      {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(req),
        signal,
      },
    );
    if (!response.ok) return null;
    return (await response.json()) as TaskSelectionResult;
  } catch {
    return null;
  }
}

export async function fetchHarnessCatalog(
  project: string,
  signal?: AbortSignal,
): Promise<CatalogSnapshot | null> {
  try {
    const response = await fetch(
      `/v1/projects/${encodeURIComponent(project)}/harness/profiles`,
      { signal, cache: "no-store" },
    );
    if (!response.ok) return null;
    return (await response.json()) as CatalogSnapshot;
  } catch {
    return null;
  }
}

export function formatTokenBudget(tokens: number): string {
  if (tokens >= 1_000_000) return `${(tokens / 1_000_000).toFixed(1)}M`;
  if (tokens >= 1_000) return `${Math.round(tokens / 1_000)}k`;
  return String(tokens);
}

export function safetyPosture(permissions: string[]): {
  label: string;
  tone: "pass" | "accent" | "wait";
} {
  const lower = permissions.map((p) => p.toLowerCase());
  if (lower.includes("read-only") && !lower.includes("workspace-write")) {
    return { label: "Read-Only", tone: "pass" };
  }
  if (lower.includes("no-network-exfil") || lower.includes("redact-secrets")) {
    return { label: "Hardened", tone: "pass" };
  }
  if (lower.includes("ask-before-shell")) {
    return { label: "Gated Shell", tone: "accent" };
  }
  if (lower.includes("workspace-write")) {
    return { label: "Workspace-Scoped", tone: "accent" };
  }
  return { label: "Custom Policy", tone: "wait" };
}
