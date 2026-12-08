import { useCallback, useEffect, useState, type FormEvent } from "react";
import { fetchHarnessCatalog, type HarnessProfile } from "../studio/types";
import { StrandsBoxPanel } from "../vm/StrandsBoxPanel";
import { isMockRoster, MOCK_ROSTER, parseRoster, type Roster, type RosterSession } from "./model";

type Status = "loading" | "ready" | "unavailable";
type RuntimeKind =
  | "claude_code"
  | "codex"
  | "acp"
  | "open_code"
  | "gemini_cli"
  | "cursor_cli"
  | "generic_cli";
type WorkspaceType = "worktree" | "container" | "micro_vm" | "remote";
type PermissionPolicy = "deny" | "ask" | "allow";

interface HiredAgent {
  id: string;
  org_id: string;
  project_id: string;
  name: string;
  role: string;
  avatar: string;
  runtime: RuntimeKind;
  model: string;
  fallback_model: string;
  harness_version: string;
  skills: string[];
  mcp_tools: string[];
  workspace_type: WorkspaceType;
  permissions: {
    file_write_outside_workspace: PermissionPolicy;
    command: PermissionPolicy;
    network: PermissionPolicy;
    secret: PermissionPolicy;
  };
  budget: {
    per_task_usd_micros: number;
    per_day_usd_micros: number;
  };
  hired_at_ms: number;
}

interface AgentPreset {
  id: string;
  label: string;
  name: string;
  avatar: string;
  role: string;
  runtime: RuntimeKind;
  model: string;
  fallback_model: string;
  skills: string;
  mcp_tools: string;
  workspace_type: WorkspaceType;
  command: PermissionPolicy;
  network: PermissionPolicy;
  per_task_usd: string;
  per_day_usd: string;
}

const PRESETS: readonly AgentPreset[] = [
  {
    id: "frontend",
    label: "Frontend Builder",
    name: "Aria UI",
    avatar: "UI",
    role: "Build accessible React and CSS surfaces in isolated worktrees with Playwright visual checks.",
    runtime: "claude_code",
    model: "claude-sonnet-4-6",
    fallback_model: "gpt-5.4",
    skills: "react, css, playwright, accessibility",
    mcp_tools: "browser, filesystem",
    workspace_type: "worktree",
    command: "allow",
    network: "ask",
    per_task_usd: "4.00",
    per_day_usd: "40.00",
  },
  {
    id: "backend",
    label: "Backend Architect",
    name: "Rust Core",
    avatar: "RS",
    role: "Implement event-sourced Rust services, SQLite projections, and strict clippy-clean APIs.",
    runtime: "codex",
    model: "gpt-5.4",
    fallback_model: "claude-sonnet-4-6",
    skills: "rust, tokio, axum, sqlite",
    mcp_tools: "shell, git, cargo",
    workspace_type: "worktree",
    command: "allow",
    network: "deny",
    per_task_usd: "5.00",
    per_day_usd: "50.00",
  },
  {
    id: "reviewer",
    label: "Cross-Family Reviewer",
    name: "Cross Check",
    avatar: "RV",
    role: "Audit diffs from a distinct model family, verify gate evidence, and flag subtle regressions.",
    runtime: "gemini_cli",
    model: "gemini-2.5-pro",
    fallback_model: "gpt-5.4",
    skills: "code-review, security, testing",
    mcp_tools: "git, diff",
    workspace_type: "worktree",
    command: "ask",
    network: "deny",
    per_task_usd: "2.50",
    per_day_usd: "25.00",
  },
  {
    id: "qa",
    label: "QA Verifier",
    name: "Browser QA",
    avatar: "QA",
    role: "Exercise real user journeys end-to-end, capture failure traces, and refuse unverified passes.",
    runtime: "claude_code",
    model: "claude-sonnet-4-6",
    fallback_model: "gemini-2.5-pro",
    skills: "playwright, e2e, diagnostics",
    mcp_tools: "browser, shell",
    workspace_type: "container",
    command: "allow",
    network: "ask",
    per_task_usd: "3.00",
    per_day_usd: "30.00",
  },
];

const RUNTIMES: ReadonlyArray<{ value: RuntimeKind; label: string }> = [
  { value: "claude_code", label: "Claude Code" },
  { value: "codex", label: "Codex" },
  { value: "gemini_cli", label: "Gemini CLI" },
  { value: "acp", label: "ACP Agent" },
  { value: "open_code", label: "OpenCode" },
  { value: "cursor_cli", label: "Cursor CLI" },
  { value: "generic_cli", label: "Generic CLI" },
];

const WORKSPACES: ReadonlyArray<{ value: WorkspaceType; label: string }> = [
  { value: "worktree", label: "Git worktree" },
  { value: "container", label: "Container" },
  { value: "micro_vm", label: "MicroVM" },
  { value: "remote", label: "Remote host" },
];

const POLICIES: readonly PermissionPolicy[] = ["deny", "ask", "allow"];

function projectFromSearch(search: string): string {
  return new URLSearchParams(search).get("project") || "jarvis";
}

function splitCsv(raw: string): string[] {
  return raw
    .split(",")
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

function usdToMicros(raw: string): number {
  const num = Number.parseFloat(raw);
  if (!Number.isFinite(num) || num < 0) return 0;
  return Math.round(num * 1_000_000);
}

function formatUsd(micros: number): string {
  return `$${(micros / 1_000_000).toFixed(2)}`;
}

export function RosterPage({ search }: { search: string }) {
  const params = new URLSearchParams(search);
  const fixture = params.get("fixture") === "mock";
  const project = projectFromSearch(search);
  const [status, setStatus] = useState<Status>(fixture ? "ready" : "loading");
  const [roster, setRoster] = useState<Roster | null>(fixture ? MOCK_ROSTER : null);
  const [hired, setHired] = useState<HiredAgent[]>([]);
  const [connectedModels, setConnectedModels] = useState<Array<{ model: string; provider_name: string }>>([]);
  const [boxRefresh, setBoxRefresh] = useState(0);

  const loadHired = useCallback(async () => {
    if (fixture) return;
    try {
      const [hiredRes, modelsRes] = await Promise.all([
        fetch(`/v1/registry/agents?org_id=amaris&project_id=${encodeURIComponent(project)}`, {
          cache: "no-store",
        }),
        fetch("/v1/llm/models", { cache: "no-store" }),
      ]);
      if (hiredRes.ok) {
        const body = (await hiredRes.json()) as { agents?: HiredAgent[] };
        setHired(body.agents ?? []);
      }
      if (modelsRes.ok) {
        const body = (await modelsRes.json()) as {
          models?: Array<{ model: string; provider_name: string }>;
        };
        setConnectedModels(body.models ?? []);
      }
    } catch {
      // Hired list stays empty if daemon is offline.
    }
  }, [fixture, project]);

  const load = useCallback(async () => {
    if (fixture) {
      setRoster(MOCK_ROSTER);
      setStatus("ready");
      return;
    }
    try {
      const response = await fetch("/v1/roster", { cache: "no-store" });
      if (!response.ok) {
        setRoster(null);
        setHired([]);
        setStatus("unavailable");
        return;
      }
      const parsed = parseRoster(await response.json());
      if (!parsed) {
        setRoster(null);
        setHired([]);
        setStatus("unavailable");
        return;
      }
      setRoster(parsed);
      setStatus("ready");
      void loadHired();
    } catch {
      setRoster(null);
      setHired([]);
      setStatus("unavailable");
    }
  }, [fixture, loadHired]);

  useEffect(() => {
    void load();
    if (fixture) return;
    const timer = window.setInterval(() => void load(), 2000);
    return () => window.clearInterval(timer);
  }, [fixture, load]);

  const faked = roster !== null && isMockRoster(roster);

  return (
    <main
      className="agent-roster"
      data-page="agent-roster"
      data-status={status}
      data-source={roster?.source ?? ""}
      data-project={project}
    >
      <header className="agent-roster-bar">
        <div>
          <h1>Agent roster</h1>
          <p className="muted">
            Registered runtimes, live PTY sessions, and custom agents hired for{" "}
            <span className="mono">{project}</span>.
          </p>
        </div>
        <div className="agent-roster-actions">
          <a className="btn-link" href={`/models?project=${encodeURIComponent(project)}`}>
            Connect LLMs
          </a>
          <a className="btn-link" href={`/studio?project=${encodeURIComponent(project)}`}>
            Harness Studio
          </a>
          <a className="btn-link" href={`/factory?project=${encodeURIComponent(project)}`}>
            Open Factory Canvas
          </a>
          <button type="button" data-action="refresh" onClick={() => void load()}>
            Refresh
          </button>
        </div>
      </header>
      {faked ? (
        <p className="agent-roster-mock" data-mock="yes">
          MOCK
        </p>
      ) : null}
      {status === "loading" ? <p className="status">Loading roster…</p> : null}
      {status === "unavailable" ? (
        <p className="registry-error" data-roster-error="">
          Roster unavailable. jarvisd did not answer, so this page lists no agents.
        </p>
      ) : null}
      {status === "ready" && roster ? (
        <>
          <RosterLists roster={roster} />
          {!fixture ? (
            <>
              <AgentBuilderStudio
                project={project}
                hired={hired}
                connectedModels={connectedModels}
                onHired={() => void loadHired()}
                onBoxWrapped={() => setBoxRefresh((n) => n + 1)}
              />
              <section
                className="settings-section strands-box-section"
                data-section="strands-box"
                aria-label="Strands Box agent sandbox studio"
              >
                <StrandsBoxPanel project={project} refreshToken={boxRefresh} />
              </section>
            </>
          ) : null}
        </>
      ) : null}
    </main>
  );
}

function AgentBuilderStudio({
  project,
  hired,
  connectedModels,
  onHired,
  onBoxWrapped,
}: {
  project: string;
  hired: HiredAgent[];
  connectedModels: Array<{ model: string; provider_name: string }>;
  onHired: () => void;
  onBoxWrapped: () => void;
}) {
  const [name, setName] = useState("");
  const [avatar, setAvatar] = useState("AG");
  const [role, setRole] = useState("");
  const [runtime, setRuntime] = useState<RuntimeKind>("claude_code");
  const [model, setModel] = useState("claude-sonnet-4-6");
  const [fallbackModel, setFallbackModel] = useState("gpt-5.4");
  const [harnessVersion, setHarnessVersion] = useState("v1.0.0");
  const [skills, setSkills] = useState("edit, test");
  const [mcpTools, setMcpTools] = useState("shell, git");
  const [workspaceType, setWorkspaceType] = useState<WorkspaceType>("worktree");
  const [permWrite, setPermWrite] = useState<PermissionPolicy>("deny");
  const [permCmd, setPermCmd] = useState<PermissionPolicy>("allow");
  const [permNet, setPermNet] = useState<PermissionPolicy>("ask");
  const [permSecret, setPermSecret] = useState<PermissionPolicy>("deny");
  const [perTaskUsd, setPerTaskUsd] = useState("4.00");
  const [perDayUsd, setPerDayUsd] = useState("40.00");
  const [submitting, setSubmitting] = useState(false);
  const [hireError, setHireError] = useState<string | null>(null);
  const [hireSuccess, setHireSuccess] = useState<string | null>(null);
  const [wrappingBoxId, setWrappingBoxId] = useState<string | null>(null);
  const [harnessProfiles, setHarnessProfiles] = useState<HarnessProfile[]>([]);

  useEffect(() => {
    const controller = new AbortController();
    void fetchHarnessCatalog(project, controller.signal).then((cat) => {
      if (cat) setHarnessProfiles(cat.profiles);
    });
    return () => controller.abort();
  }, [project]);

  function applyPreset(preset: AgentPreset) {
    setName(preset.name);
    setAvatar(preset.avatar);
    setRole(preset.role);
    setRuntime(preset.runtime);
    setModel(preset.model);
    setFallbackModel(preset.fallback_model);
    setSkills(preset.skills);
    setMcpTools(preset.mcp_tools);
    setWorkspaceType(preset.workspace_type);
    setPermCmd(preset.command);
    setPermNet(preset.network);
    setPerTaskUsd(preset.per_task_usd);
    setPerDayUsd(preset.per_day_usd);
    setHireError(null);
    setHireSuccess(null);
  }

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    setSubmitting(true);
    setHireError(null);
    setHireSuccess(null);
    try {
      const response = await fetch("/v1/registry/agents", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          org_id: "amaris",
          project_id: project,
          name: name.trim(),
          role: role.trim(),
          avatar: avatar.trim() || "AG",
          runtime,
          model: model.trim(),
          fallback_model: fallbackModel.trim(),
          harness_version: harnessVersion.trim() || "v1.0.0",
          skills: splitCsv(skills),
          mcp_tools: splitCsv(mcpTools),
          workspace_type: workspaceType,
          permissions: {
            file_write_outside_workspace: permWrite,
            command: permCmd,
            network: permNet,
            secret: permSecret,
          },
          budget: {
            per_task_usd_micros: usdToMicros(perTaskUsd),
            per_day_usd_micros: usdToMicros(perDayUsd),
          },
        }),
      });
      const body = (await response.json().catch(() => ({}))) as { error?: string; id?: string; name?: string };
      if (!response.ok) {
        setHireError(body.error ?? `hire failed (${response.status})`);
        return;
      }
      setHireSuccess(`Built agent "${body.name ?? name}" (${body.id ?? "saved"}) — ready to drag in Factory Studio.`);
      setName("");
      setRole("");
      onHired();
    } catch (err) {
      setHireError(err instanceof Error ? err.message : "could not reach jarvisd");
    } finally {
      setSubmitting(false);
    }
  }

  async function wrapInStrandsBox(agent: HiredAgent) {
    setWrappingBoxId(agent.id);
    setHireError(null);
    try {
      const res = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/box/from-agent/${encodeURIComponent(agent.id)}`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({}),
        },
      );
      const body = (await res.json().catch(() => ({}))) as {
        config?: { name?: string };
        error?: string;
      };
      if (!res.ok) {
        setHireError(body.error ?? `Strands Box wrap failed (${res.status})`);
        return;
      }
      setHireSuccess(
        `Generated Strands Box profile "${body.config?.name ?? agent.name}" below in Strands Box Studio.`,
      );
      onBoxWrapped();
    } catch (err) {
      setHireError(err instanceof Error ? err.message : "could not reach jarvisd");
    } finally {
      setWrappingBoxId(null);
    }
  }

  return (
    <section
      id="builder"
      className="builder-studio"
      data-section="agent-builder"
      aria-label="Build and hire custom agents"
    >
      <div className="builder-column">
        <div className="builder-head">
          <div>
            <h2>Build custom agent</h2>
            <p className="muted">
              Define a specialized agent persisted in the append-only registry. Custom agents automatically appear in the Factory Workflow Studio dock.
            </p>
          </div>
        </div>

        <div className="builder-presets" role="group" aria-label="Agent role presets">
          {PRESETS.map((preset) => (
            <button
              key={preset.id}
              type="button"
              className="preset-chip"
              data-agent-preset={preset.id}
              onClick={() => applyPreset(preset)}
            >
              {preset.label}
            </button>
          ))}
        </div>

        <form className="builder-form" data-hire-form="" onSubmit={(event) => void onSubmit(event)}>
          <div className="builder-grid-name">
            <label>
              Agent name
              <input
                required
                data-hire-name=""
                placeholder="e.g. Release Guard"
                value={name}
                onChange={(event) => setName(event.target.value)}
              />
            </label>
            <label>
              Avatar badge
              <input
                required
                data-hire-avatar=""
                maxLength={6}
                placeholder="RG"
                value={avatar}
                onChange={(event) => setAvatar(event.target.value)}
              />
            </label>
          </div>

          <label>
            Role prompt &amp; responsibility
            <textarea
              required
              rows={2}
              data-hire-role=""
              placeholder="Describe what this agent owns, its verification bar, and stop conditions…"
              value={role}
              onChange={(event) => setRole(event.target.value)}
            />
          </label>

          <div className="builder-grid-3">
            <label>
              Runtime adapter
              <select
                data-hire-runtime=""
                value={runtime}
                onChange={(event) => setRuntime(event.target.value as RuntimeKind)}
              >
                {RUNTIMES.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Primary model
              <input
                required
                list="jarvis-connected-models"
                data-hire-model=""
                value={model}
                onChange={(event) => setModel(event.target.value)}
              />
            </label>
            <label>
              Fallback model
              <input
                required
                list="jarvis-connected-models"
                data-hire-fallback=""
                value={fallbackModel}
                onChange={(event) => setFallbackModel(event.target.value)}
              />
            </label>
          </div>
          <datalist id="jarvis-connected-models" data-connected-models-list="">
            {connectedModels.map((entry, idx) => (
              <option key={`${entry.provider_name}:${entry.model}:${idx}`} value={entry.model}>
                {entry.provider_name}
              </option>
            ))}
          </datalist>

          <div className="builder-grid-2">
            <label>
              Skills (comma-separated)
              <input
                data-hire-skills=""
                value={skills}
                onChange={(event) => setSkills(event.target.value)}
              />
            </label>
            <label>
              MCP tools (comma-separated)
              <input
                data-hire-tools=""
                value={mcpTools}
                onChange={(event) => setMcpTools(event.target.value)}
              />
            </label>
          </div>

          <div className="builder-grid-4">
            <label>
              Workspace
              <select
                data-hire-workspace=""
                value={workspaceType}
                onChange={(event) => setWorkspaceType(event.target.value as WorkspaceType)}
              >
                {WORKSPACES.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Harness ver.
              <input
                required
                list="jarvis-harness-profiles"
                data-hire-harness=""
                value={harnessVersion}
                onChange={(event) => setHarnessVersion(event.target.value)}
              />
              <datalist id="jarvis-harness-profiles">
                <option value="auto" label="Automatic task-based harness routing" />
                {harnessProfiles.map((profile) => (
                  <option
                    key={profile.id}
                    value={`${profile.id}@${profile.file.version}`}
                    label={`${profile.name} (${profile.task_match.task_types.join(", ") || "general"})`}
                  />
                ))}
              </datalist>
            </label>
            <label>
              Per-task ($)
              <input
                type="number"
                step="0.5"
                min="0"
                data-hire-budget-task=""
                value={perTaskUsd}
                onChange={(event) => setPerTaskUsd(event.target.value)}
              />
            </label>
            <label>
              Per-day ($)
              <input
                type="number"
                step="1"
                min="0"
                data-hire-budget-day=""
                value={perDayUsd}
                onChange={(event) => setPerDayUsd(event.target.value)}
              />
            </label>
          </div>

          <fieldset className="builder-perms">
            <legend>Permission boundaries</legend>
            <div className="builder-grid-4">
              <label>
                Ext. writes
                <select
                  data-hire-perm-write=""
                  value={permWrite}
                  onChange={(event) => setPermWrite(event.target.value as PermissionPolicy)}
                >
                  {POLICIES.map((p) => (
                    <option key={p} value={p}>
                      {p}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Commands
                <select
                  data-hire-perm-command=""
                  value={permCmd}
                  onChange={(event) => setPermCmd(event.target.value as PermissionPolicy)}
                >
                  {POLICIES.map((p) => (
                    <option key={p} value={p}>
                      {p}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Network
                <select
                  data-hire-perm-network=""
                  value={permNet}
                  onChange={(event) => setPermNet(event.target.value as PermissionPolicy)}
                >
                  {POLICIES.map((p) => (
                    <option key={p} value={p}>
                      {p}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Secrets
                <select
                  data-hire-perm-secret=""
                  value={permSecret}
                  onChange={(event) => setPermSecret(event.target.value as PermissionPolicy)}
                >
                  {POLICIES.map((p) => (
                    <option key={p} value={p}>
                      {p}
                    </option>
                  ))}
                </select>
              </label>
            </div>
          </fieldset>

          <div className="builder-submit-row">
            <button type="submit" className="btn-accent" data-hire-submit="" disabled={submitting}>
              {submitting ? "Hiring…" : "Build & hire agent"}
            </button>
            {hireSuccess ? (
              <p className="builder-ok" data-hire-success="">
                {hireSuccess}
              </p>
            ) : null}
            {hireError ? (
              <p className="builder-err" data-hire-error="">
                {hireError}
              </p>
            ) : null}
          </div>
        </form>
      </div>

      <div className="builder-roster-col" data-hired-agents="">
        <div className="builder-head">
          <h2>Custom hired agents ({hired.length})</h2>
          <a className="btn-ghost-xs" href={`/factory?project=${encodeURIComponent(project)}`}>
            Drag in Factory →
          </a>
        </div>
        {hired.length === 0 ? (
          <p className="settings-empty" data-empty-hired="">
            No custom agents hired for {project} yet. Pick a preset or fill out the builder to add one to your fleet and Factory dock.
          </p>
        ) : (
          <div className="hired-cards">
            {hired.map((agent) => (
              <article key={agent.id} className="hired-card" data-hired-agent={agent.id}>
                <header className="hired-card-head">
                  <span className="hired-avatar">{agent.avatar}</span>
                  <div className="hired-title-wrap">
                    <h3>{agent.name}</h3>
                    <span className="mono hired-meta">
                      {RUNTIMES.find((r) => r.value === agent.runtime)?.label ?? agent.runtime} · {agent.model} → {agent.fallback_model}
                    </span>
                  </div>
                  <span className="badge badge-pass">
                    {WORKSPACES.find((w) => w.value === agent.workspace_type)?.label ?? agent.workspace_type}
                  </span>
                </header>
                <p className="hired-role">{agent.role}</p>
                <div className="hired-chips">
                  {agent.skills.map((skill) => (
                    <span key={skill} className="chip">
                      {skill}
                    </span>
                  ))}
                  {agent.mcp_tools.map((tool) => (
                    <span key={tool} className="chip chip-tool">
                      mcp:{tool}
                    </span>
                  ))}
                </div>
                <footer className="hired-card-foot">
                  <span className="mono muted">
                    {formatUsd(agent.budget.per_task_usd_micros)}/task · {formatUsd(agent.budget.per_day_usd_micros)}/day · {agent.harness_version}
                  </span>
                  <div className="hired-card-actions">
                    <button
                      type="button"
                      className="hired-box-btn"
                      data-wrap-strands-box={agent.id}
                      disabled={wrappingBoxId === agent.id}
                      onClick={() => void wrapInStrandsBox(agent)}
                    >
                      {wrappingBoxId === agent.id ? "Wrapping…" : "Wrap in Strands Box"}
                    </button>
                    <a
                      className="hired-factory-link"
                      href={`/factory?project=${encodeURIComponent(project)}`}
                    >
                      Use in Factory →
                    </a>
                  </div>
                </footer>
              </article>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}

function formatAgentFamily(family: string): string {
  switch (family) {
    case "open_ai":
      return "OpenAI";
    case "anthropic":
      return "Anthropic";
    case "google":
      return "Google";
    case "local":
      return "Local";
    default:
      return family;
  }
}

function RosterLists({ roster }: { roster: Roster }) {
  return (
    <div className="roster-live-grid">
      <section className="settings-section" data-section="agents" aria-label="Registered agents">
        <h2>Registered agents</h2>
        {roster.agents.length === 0 ? <p className="settings-empty">No registered agents.</p> : null}
        {roster.agents.map((agent) => (
          <article
            key={agent.id}
            className="settings-row"
            data-agent-id={agent.id}
            data-family={agent.family}
            data-active={agent.active ? "true" : "false"}
          >
            <div>
              <h3>{agent.id}</h3>
              <p className="mono muted">{formatAgentFamily(agent.family)}</p>
            </div>
            <span className={agent.active ? "badge badge-pass" : "badge"}>
              {agent.active ? "Active" : "No session"}
            </span>
          </article>
        ))}
      </section>
      <section className="settings-section" data-section="sessions" aria-label="Sessions">
        <h2>Sessions</h2>
        {roster.sessions.length === 0 ? (
          <p className="settings-empty" data-empty-sessions="">
            No sessions.
          </p>
        ) : null}
        {roster.sessions.map((session) => (
          <SessionRow key={session.terminal_id} session={session} />
        ))}
      </section>
    </div>
  );
}

function sessionLabel(session: RosterSession): string {
  if (session.needs_input) return "Needs input";
  if (session.running) return "Running";
  return "Exited";
}

function sessionBadgeClass(session: RosterSession): string {
  if (session.needs_input) return "badge badge-wait";
  if (session.running) return "badge badge-pass";
  return "badge";
}

function SessionRow({ session }: { session: RosterSession }) {
  return (
    <article
      className="settings-row"
      data-terminal-id={session.terminal_id}
      data-agent-id={session.agent_id ?? ""}
      data-card-id={session.card_id ?? ""}
      data-project-id={session.project_id ?? ""}
      data-owner={session.owner}
      data-running={session.running ? "true" : "false"}
      data-needs-input={session.needs_input ? "true" : "false"}
    >
      <div>
        <h3 className="mono">{session.terminal_id}</h3>
        <p className="mono">
          {session.agent_id ?? "unbound"} · {session.card_id ?? "no card"} · {session.owner}
        </p>
      </div>
      <span className={sessionBadgeClass(session)}>
        {sessionLabel(session)}
      </span>
    </article>
  );
}
