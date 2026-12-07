export interface WorkspaceEntry {
  id: string;
  label: string;
  branch: string;
  path: string;
  is_main: boolean;
  exists: boolean;
  dirty_count: number;
  card_id: string | null;
  card_title: string | null;
  lane: string | null;
  agent_id: string | null;
}

export interface AgentTouch {
  card_id: string;
  title: string;
  agent_id: string | null;
  lane: string;
}

export interface TreeEntry {
  path: string;
  name: string;
  is_dir: boolean;
  size: number;
  git_status: string | null;
  active_agents: AgentTouch[];
}

export interface OpenFileTab {
  path: string;
  name: string;
  language: string;
  content: string;
  savedContent: string;
  lineCount: number;
  gitStatus: string | null;
  gitDiff: string;
}

export interface ChangedFile {
  path: string;
  status: string;
  additions: number;
  deletions: number;
}

export interface GitSummary {
  root: string;
  branch: string;
  ahead: number;
  behind: number;
  changed_files: ChangedFile[];
  diff: string;
}

export interface HarnessBadgeInfo {
  id: string;
  name: string;
  accent: string;
  mode: string;
  confidence: number;
  reasons: string[];
}

export interface InlineEditProposal {
  path: string;
  selection_start_line: number;
  selection_end_line: number;
  original_block: string;
  proposed_block: string;
  full_proposed_content: string;
  provider_name: string;
  model: string;
  latency_ms: number;
  scrubbed_secrets: number;
  harness: HarnessBadgeInfo | null;
}

export interface ProposedEdit {
  path: string;
  summary: string;
  content: string;
}

export type PermissionMode = "plan" | "ask" | "auto_edit" | "full_auto";
export type ThreadStatus = "active" | "settled";
export type WorkspaceMode = "local" | "worktree";

export interface FileCheckpoint {
  path: string;
  existed: boolean;
  previous_content: string | null;
  step?: number;
}

export interface AgentToolTrace {
  step: number;
  tool: string;
  args_summary: string;
  ok: boolean;
  summary: string;
  output_preview: string;
  duration_ms: number;
  vm_isolated?: boolean;
  vm_backend?: string | null;
  diff_preview?: string | null;
}

export interface SearchHit {
  path: string;
  line: number;
  column: number;
  text: string;
  match_text: string;
}

export interface WorkspaceSymbol {
  name: string;
  kind: string;
  path: string;
  line: number;
  signature: string;
  doc: string | null;
}

export interface ThreadTurn {
  id: string;
  role: "user" | "assistant" | string;
  content: string;
  ts_ms: number;
  attached_files: string[];
  include_diff: boolean;
  harness_id: string | null;
  harness_name: string | null;
  harness_accent: string | null;
  harness_mode: string | null;
  provider_name: string | null;
  model: string | null;
  handoff_from_model?: string | null;
  permission_mode?: PermissionMode | string | null;
  auto_applied?: boolean;
  turn_diff?: string | null;
  checkpoint_files?: FileCheckpoint[];
  latency_ms: number | null;
  scrubbed_secrets: number;
  edits: ProposedEdit[];
  tool_calls?: AgentToolTrace[];
}

export interface CodeThread {
  id: string;
  project: string;
  title: string;
  card_id: string | null;
  workspace_root: string | null;
  workspace_mode?: WorkspaceMode | string;
  branch?: string | null;
  permission_mode?: PermissionMode | string;
  pinned?: boolean;
  status?: ThreadStatus | string;
  created_at_ms: number;
  updated_at_ms: number;
  messages: ThreadTurn[];
}

export interface LlmModelChoice {
  provider_id: string;
  provider_name: string;
  model: string;
  is_default: boolean;
}

export interface SymbolReference {
  path: string;
  line: number;
  column: number;
  text: string;
}

export interface RenameEdit {
  path: string;
  line: number;
  column: number;
  new_text: string;
}

export interface RenameResult {
  ok: boolean;
  applied: boolean;
  symbol: string;
  new_name: string;
  files_changed: number;
  total_edits: number;
  edits: RenameEdit[];
  engine: string;
}

export function countDiffStats(diff: string | null | undefined): {
  additions: number;
  deletions: number;
} {
  if (!diff) return { additions: 0, deletions: 0 };
  let additions = 0;
  let deletions = 0;
  for (const line of diff.split("\n")) {
    if (line.startsWith("+") && !line.startsWith("+++")) additions += 1;
    else if (line.startsWith("-") && !line.startsWith("---")) deletions += 1;
  }
  return { additions, deletions };
}

export function fileAccentColor(name: string): string {
  const ext = name.includes(".") ? name.split(".").pop()?.toLowerCase() ?? "" : "";
  if (ext === "rs") return "#f97316";
  if (ext === "ts" || ext === "tsx") return "#38bdf8";
  if (ext === "js" || ext === "mjs" || ext === "jsx") return "#facc15";
  if (ext === "css" || ext === "scss") return "#c084fc";
  if (ext === "json" || ext === "toml" || ext === "yml" || ext === "yaml") return "#34d399";
  if (ext === "md") return "#94a3b8";
  if (ext === "sh" || ext === "py") return "#10b981";
  return "#64748b";
}
