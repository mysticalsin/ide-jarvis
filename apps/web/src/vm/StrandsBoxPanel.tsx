import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import { showToast } from "../chrome/Toast";
import { tokenizeLine } from "../code/CodeSyntax";

export interface BoxStatusResponse {
  available: boolean;
  binary_path: string | null;
  version: string | null;
  helpers_ok: boolean;
  missing_helpers: string[];
  overridden_by_env: boolean;
  detail: string;
  repo_cloned: boolean;
  repo_path: string | null;
  install_hint: string;
}

export interface BoxSecretRef {
  name: string;
  destinations: string[];
  env_var: string;
}

export interface BoxAssertionResult {
  id: string;
  label: string;
  passed: boolean;
  detail: string;
}

export interface BoxDecisionRecord {
  time_ns: string;
  kind: string;
  action: string;
  verdict: string;
  resource: string;
  path: string;
  host: string;
  rule: string;
  reason: string;
}

export interface BoxLastTestSummary {
  mode: string;
  passed: boolean;
  exit_code: number;
  duration_ms: number;
  ran_at_ms: number;
  assertions_passed: number;
  assertions_total: number;
}

export interface BoxConfigView {
  id: string;
  project_id: string;
  name: string;
  role: string;
  source_agent_id?: string | null;
  agent_command: string[];
  test_command: string;
  egress_mode: "offline" | "allowlist" | "bridge";
  allowed_hosts: string[];
  secrets: BoxSecretRef[];
  extra_read_paths: string[];
  forbid_env_reads: boolean;
  forbid_deletes: boolean;
  workspace_root: string;
  box_dir: string;
  created_at_ms: number;
  updated_at_ms: number;
  last_test?: BoxLastTestSummary | null;
  toml_preview: string;
  policy_preview: string;
}

export interface BoxTestResponse {
  passed: boolean;
  mode: string;
  command?: string;
  backend_version: string | null;
  exit_code: number;
  duration_ms: number;
  assertions: BoxAssertionResult[];
  stdout: string;
  stderr: string;
  decisions: BoxDecisionRecord[];
}

interface BoxPreset {
  id: string;
  label: string;
  name: string;
  role: string;
  agentCommand: string;
  testCommand: string;
  egressMode: "offline" | "allowlist" | "bridge";
  allowedHosts: string;
  secretEnvVar: string;
  forbidEnvReads: boolean;
  forbidDeletes: boolean;
}

const BOX_PRESETS: readonly BoxPreset[] = [
  {
    id: "workspace-runner",
    label: "Workspace Test Runner",
    name: "Workspace Runner",
    role: "Run workspace build and test checks in zero-secret offline containment.",
    agentCommand: "/bin/sh -i",
    testCommand: "echo STRANDS_BOX_OK && pwd",
    egressMode: "offline",
    allowedHosts: "",
    secretEnvVar: "",
    forbidEnvReads: true,
    forbidDeletes: true,
  },
  {
    id: "claude-box",
    label: "Claude Code in Box",
    name: "Claude Boxed",
    role: "Run Claude Code under Dogwood policy with proxy-injected API credentials.",
    agentCommand: "claude --dangerously-skip-permissions",
    testCommand: "echo CLAUDE_BOX_READY && pwd",
    egressMode: "allowlist",
    allowedHosts: "api.anthropic.com",
    secretEnvVar: "ANTHROPIC_API_KEY",
    forbidEnvReads: true,
    forbidDeletes: true,
  },
  {
    id: "codex-box",
    label: "Codex in Box",
    name: "Codex Boxed",
    role: "Isolate OpenAI Codex agent runs behind outbound host allowlists.",
    agentCommand: "codex",
    testCommand: "echo CODEX_BOX_READY && pwd",
    egressMode: "allowlist",
    allowedHosts: "api.openai.com",
    secretEnvVar: "OPENAI_API_KEY",
    forbidEnvReads: true,
    forbidDeletes: true,
  },
  {
    id: "offline-auditor",
    label: "Strict Offline Auditor",
    name: "Offline Auditor",
    role: "Read and verify diffs in an air-gapped box that forbids deletes and .env access.",
    agentCommand: "/bin/sh -i",
    testCommand: "ls -la",
    egressMode: "offline",
    allowedHosts: "",
    secretEnvVar: "",
    forbidEnvReads: true,
    forbidDeletes: true,
  },
];

function splitShellArgs(raw: string): string[] {
  const parts = raw
    .trim()
    .split(/\s+/)
    .filter((s) => s.length > 0);
  return parts.length > 0 ? parts : ["/bin/sh", "-i"];
}

function HighlightedCodeBlock({
  code,
  lang,
  dataAttr,
}: {
  code: string;
  lang: string;
  dataAttr: "toml" | "policy";
}) {
  const lines = useMemo(() => code.split("\n"), [code]);
  return (
    <pre
      className="sbox-code mono"
      {...(dataAttr === "toml"
        ? { "data-box-toml-preview": "" }
        : { "data-box-policy-preview": "" })}
    >
      {lines.map((line, idx) => {
        const spans = tokenizeLine(line, lang);
        return (
          <div key={idx} className="sbox-code-line">
            {spans.length === 0
              ? "\u00a0"
              : spans.map((sp, sidx) =>
                  sp.cls ? (
                    <span key={sidx} className={sp.cls}>
                      {sp.text}
                    </span>
                  ) : (
                    <span key={sidx}>{sp.text}</span>
                  ),
                )}
          </div>
        );
      })}
    </pre>
  );
}

export function StrandsBoxPanel({
  project,
  activeRoot,
  onOpenTerminal,
  compact = false,
  refreshToken = 0,
}: {
  project: string;
  activeRoot?: string;
  onOpenTerminal?: (terminalId: string) => void;
  compact?: boolean;
  refreshToken?: number;
}) {
  const [status, setStatus] = useState<BoxStatusResponse | null>(null);
  const [configs, setConfigs] = useState<BoxConfigView[]>([]);
  const [selectedId, setSelectedId] = useState<string>("");
  const [previewTab, setPreviewTab] = useState<"toml" | "policy" | "output">("toml");

  // Builder form state
  const [name, setName] = useState(BOX_PRESETS[0].name);
  const [role, setRole] = useState(BOX_PRESETS[0].role);
  const [agentCmd, setAgentCmd] = useState(BOX_PRESETS[0].agentCommand);
  const [testCmd, setTestCmd] = useState(BOX_PRESETS[0].testCommand);
  const [egressMode, setEgressMode] = useState<"offline" | "allowlist" | "bridge">(
    BOX_PRESETS[0].egressMode,
  );
  const [allowedHosts, setAllowedHosts] = useState(BOX_PRESETS[0].allowedHosts);
  const [secretEnvVar, setSecretEnvVar] = useState(BOX_PRESETS[0].secretEnvVar);
  const [forbidEnvReads, setForbidEnvReads] = useState(true);
  const [forbidDeletes, setForbidDeletes] = useState(true);

  const [runInput, setRunInput] = useState("");
  const [testResult, setTestResult] = useState<BoxTestResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const syncFormFromProfile = useCallback((cfg: BoxConfigView) => {
    setName(cfg.name);
    setRole(cfg.role);
    setAgentCmd(cfg.agent_command.join(" "));
    setTestCmd(cfg.test_command);
    setRunInput(cfg.test_command);
    setEgressMode(cfg.egress_mode);
    setAllowedHosts(cfg.allowed_hosts.join(", "));
    setSecretEnvVar(cfg.secrets[0]?.env_var ?? "");
    setForbidEnvReads(cfg.forbid_env_reads);
    setForbidDeletes(cfg.forbid_deletes);
  }, []);

  const refresh = useCallback(async () => {
    try {
      const [statusRes, cfgRes] = await Promise.all([
        fetch("/v1/box/status", { cache: "no-store" }),
        fetch(`/v1/projects/${encodeURIComponent(project)}/box/configs`, {
          cache: "no-store",
        }),
      ]);
      if (statusRes.ok) {
        setStatus((await statusRes.json()) as BoxStatusResponse);
      }
      if (cfgRes.ok) {
        const body = (await cfgRes.json()) as { configs?: BoxConfigView[] };
        const list = body.configs ?? [];
        setConfigs(list);
        setSelectedId((prev) => {
          if (prev && list.some((c) => c.id === prev)) return prev;
          return list[0]?.id ?? "";
        });
      }
    } catch {
      setError("Failed to contact jarvisd Strands Box service");
    }
  }, [project]);

  useEffect(() => {
    void refresh();
  }, [refresh, refreshToken]);

  const selected = useMemo(
    () => configs.find((c) => c.id === selectedId) ?? configs[0] ?? null,
    [configs, selectedId],
  );

  useEffect(() => {
    if (selected) {
      setRunInput(selected.test_command);
    }
  }, [selected?.id]);

  const applyPreset = (preset: BoxPreset) => {
    setName(preset.name);
    setRole(preset.role);
    setAgentCmd(preset.agentCommand);
    setTestCmd(preset.testCommand);
    setEgressMode(preset.egressMode);
    setAllowedHosts(preset.allowedHosts);
    setSecretEnvVar(preset.secretEnvVar);
    setForbidEnvReads(preset.forbidEnvReads);
    setForbidDeletes(preset.forbidDeletes);
    setError(null);
  };

  const handleSave = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) {
      setError("Profile name is required");
      return;
    }
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const hosts = allowedHosts
        .split(",")
        .map((h) => h.trim())
        .filter((h) => h.length > 0);
      const secrets: BoxSecretRef[] =
        secretEnvVar.trim() && hosts.length > 0
          ? [
              {
                name: "model",
                destinations: hosts,
                env_var: secretEnvVar.trim(),
              },
            ]
          : [];
      const res = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/box/configs`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            name: name.trim(),
            role: role.trim(),
            agent_command: splitShellArgs(agentCmd),
            test_command: testCmd.trim() || "echo STRANDS_BOX_OK && pwd",
            egress_mode: egressMode,
            allowed_hosts: hosts,
            secrets,
            forbid_env_reads: forbidEnvReads,
            forbid_deletes: forbidDeletes,
            root: activeRoot || undefined,
          }),
        },
      );
      const payload = (await res.json()) as {
        config?: BoxConfigView;
        error?: string;
      };
      if (!res.ok || !payload.config) {
        throw new Error(payload.error ?? `Save failed (${res.status})`);
      }
      await refresh();
      setSelectedId(payload.config.id);
      setRunInput(payload.config.test_command);
      setNotice(`Saved Strands Box profile "${payload.config.name}"`);
      showToast({
        message: `Saved Box profile: ${payload.config.name}`,
        tone: "success",
        kind: "strands-box-save",
      });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async (id: string) => {
    setBusy(true);
    setError(null);
    try {
      const res = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/box/configs/${encodeURIComponent(id)}`,
        { method: "DELETE" },
      );
      if (!res.ok) {
        const body = (await res.json()) as { error?: string };
        throw new Error(body.error ?? `Delete failed (${res.status})`);
      }
      if (selectedId === id) {
        setSelectedId("");
        setTestResult(null);
      }
      await refresh();
      setNotice(`Removed Box profile "${id}"`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const runTest = async (mode: "containment" | "command") => {
    if (!selected) return;
    setTesting(true);
    setError(null);
    setNotice(null);
    setPreviewTab("output");
    try {
      const cmd =
        mode === "command"
          ? (runInput.trim() || selected.test_command).trim()
          : undefined;
      const res = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/box/configs/${encodeURIComponent(selected.id)}/test`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            mode,
            command: cmd,
            root: activeRoot || undefined,
          }),
        },
      );
      const payload = (await res.json()) as BoxTestResponse & { error?: string };
      if (!res.ok) {
        throw new Error(payload.error ?? `Test failed (${res.status})`);
      }
      setTestResult(payload);
      await refresh();
      setNotice(
        payload.passed
          ? `${mode === "containment" ? "Containment verified" : "Test passed"} (${payload.duration_ms}ms)`
          : `${mode === "containment" ? "Containment check failed" : "Command exited non-zero"} (exit ${payload.exit_code})`,
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setTesting(false);
    }
  };

  const handleOpenShell = async () => {
    if (!selected || !onOpenTerminal) return;
    setBusy(true);
    setError(null);
    try {
      const res = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/box/configs/${encodeURIComponent(selected.id)}/terminal`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            root: activeRoot || undefined,
            cols: 110,
            rows: 28,
          }),
        },
      );
      const payload = (await res.json()) as {
        terminal_id?: string;
        error?: string;
      };
      if (!res.ok || !payload.terminal_id) {
        throw new Error(payload.error ?? `Terminal failed (${res.status})`);
      }
      onOpenTerminal(payload.terminal_id);
      setNotice(`Launched Strands Box shell (${payload.terminal_id})`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className={`sbox-panel ${compact ? "is-compact" : ""}`}
      data-strands-box-panel={project}
    >
      {/* Status Banner */}
      <div className="sbox-status-bar" data-box-status-bar="">
        <div className="sbox-status-main">
          <span
            className={`vm-dot ${status?.available ? "is-on" : ""}`}
            aria-hidden="true"
          />
          <strong>Strands Box · Build &amp; Containment Studio</strong>
          {status?.available ? (
            <span className="mx-pill is-pass" data-box-engine-state="ready">
              {status.version ?? "Ready"}
            </span>
          ) : (
            <span className="mx-pill is-fail" data-box-engine-state="unavailable">
              Not Installed
            </span>
          )}
          {status?.repo_cloned ? (
            <span className="mx-pill mono" title={status.repo_path ?? undefined}>
              strands-agents/box cloned
            </span>
          ) : null}
        </div>
        <span className="muted mono sbox-status-detail">
          {status?.available
            ? status.binary_path ?? status.detail
            : status?.install_hint ?? "Checking runtime…"}
        </span>
      </div>

      {error ? (
        <p className="mx-err" role="alert" data-box-error="">
          {error}
        </p>
      ) : null}
      {notice ? (
        <p className="mx-ok" data-box-notice="">
          {notice}
        </p>
      ) : null}

      {/* Preset Bar */}
      <div className="sbox-presets" aria-label="Strands Box presets">
        {BOX_PRESETS.map((p) => (
          <button
            key={p.id}
            type="button"
            className="mx-btn"
            data-box-preset={p.id}
            onClick={() => applyPreset(p)}
          >
            {p.label}
          </button>
        ))}
      </div>

      <div className="sbox-grid">
        {/* Left Column: Builder + Saved Profiles */}
        <div className="sbox-left">
          <form
            className="sbox-form"
            data-box-builder=""
            onSubmit={(e) => void handleSave(e)}
          >
            <div className="mx-section-label">Configure Boxed Agent / Runner</div>
            <div className="sbox-form-row">
              <label>
                Profile Name
                <input
                  type="text"
                  data-box-name=""
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="Workspace Runner"
                />
              </label>
              <label>
                Egress Mode
                <div className="mx-seg">
                  {(["offline", "allowlist", "bridge"] as const).map((m) => (
                    <button
                      key={m}
                      type="button"
                      className={egressMode === m ? "is-active" : ""}
                      data-box-egress={m}
                      onClick={() => setEgressMode(m)}
                    >
                      {m === "offline"
                        ? "Offline"
                        : m === "allowlist"
                          ? "Allowlist"
                          : "Bridge"}
                    </button>
                  ))}
                </div>
              </label>
            </div>

            <label>
              Role / Purpose
              <input
                type="text"
                data-box-role=""
                value={role}
                onChange={(e) => setRole(e.target.value)}
                placeholder="What this boxed agent builds or tests…"
              />
            </label>

            <div className="sbox-form-row">
              <label>
                Agent Command
                <input
                  type="text"
                  className="mono"
                  data-box-cmd=""
                  value={agentCmd}
                  onChange={(e) => setAgentCmd(e.target.value)}
                  placeholder="claude --dangerously-skip-permissions"
                />
              </label>
              <label>
                Default Test Command
                <input
                  type="text"
                  className="mono"
                  data-box-test-cmd=""
                  value={testCmd}
                  onChange={(e) => setTestCmd(e.target.value)}
                  placeholder="cargo test or pytest"
                />
              </label>
            </div>

            <div className="sbox-form-row">
              <label>
                Allowed Hosts (CSV)
                <input
                  type="text"
                  className="mono"
                  data-box-hosts=""
                  value={allowedHosts}
                  onChange={(e) => setAllowedHosts(e.target.value)}
                  placeholder="api.anthropic.com, api.openai.com"
                />
              </label>
              <label>
                Proxy Secret Ref (Env Name Only)
                <input
                  type="text"
                  className="mono"
                  data-box-secret-env=""
                  value={secretEnvVar}
                  onChange={(e) => setSecretEnvVar(e.target.value)}
                  placeholder="ANTHROPIC_API_KEY"
                />
              </label>
            </div>

            <div className="sbox-checks">
              <label className="sbox-check">
                <input
                  type="checkbox"
                  data-box-forbid-env=""
                  checked={forbidEnvReads}
                  onChange={(e) => setForbidEnvReads(e.target.checked)}
                />
                <span>Forbid .env &amp; key reads</span>
              </label>
              <label className="sbox-check">
                <input
                  type="checkbox"
                  data-box-forbid-deletes=""
                  checked={forbidDeletes}
                  onChange={(e) => setForbidDeletes(e.target.checked)}
                />
                <span>Forbid file deletes</span>
              </label>
              <button
                type="submit"
                className="mx-btn-accent"
                data-box-save=""
                disabled={busy || !name.trim()}
              >
                {busy ? "Saving…" : "Save Box Profile"}
              </button>
            </div>
          </form>

          {/* Saved Box Profiles List */}
          <div className="sbox-profiles">
            <div className="mx-section-label">
              Saved Box Profiles ({configs.length})
            </div>
            {configs.length === 0 ? (
              <p className="muted vm-empty-hint" data-box-empty="">
                Save a profile or click “Wrap in Strands Box” on a hired agent to generate{" "}
                <code>box.toml</code> and Dogwood policy.
              </p>
            ) : (
              <ul className="sbox-profile-list">
                {configs.map((cfg) => (
                  <li
                    key={cfg.id}
                    className={`sbox-profile-item ${selected?.id === cfg.id ? "is-selected" : ""}`}
                    data-box-profile={cfg.id}
                  >
                    <button
                      type="button"
                      className="sbox-profile-select"
                      data-box-select={cfg.id}
                      onClick={() => {
                        setSelectedId(cfg.id);
                        syncFormFromProfile(cfg);
                      }}
                    >
                      <div className="sbox-profile-top">
                        <strong>{cfg.name}</strong>
                        <span className="mx-pill mono">{cfg.egress_mode}</span>
                        {cfg.last_test ? (
                          <span
                            className={`mx-pill ${cfg.last_test.passed ? "is-pass" : "is-fail"}`}
                          >
                            {cfg.last_test.passed ? "Verified" : "Failed"}
                          </span>
                        ) : null}
                      </div>
                      <span className="muted mono sbox-profile-cmd">
                        {cfg.agent_command.join(" ")}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="mx-btn sbox-del-btn"
                      data-box-delete={cfg.id}
                      disabled={busy}
                      onClick={() => void handleDelete(cfg.id)}
                    >
                      ×
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </div>

        {/* Right Column: Workbench (Test Runner, Policy Preview & Telemetry) */}
        <div className="sbox-right">
          {!selected ? (
            <div className="sbox-empty-workbench">
              <p className="muted">
                Save or select a Strands Box profile on the left to inspect its generated{" "}
                <code>box.toml</code>, Dogwood <code>policy.dw</code>, and run isolation checks.
              </p>
            </div>
          ) : (
            <>
              <div className="sbox-action-bar">
                <button
                  type="button"
                  className="mx-btn-accent"
                  data-box-run-containment=""
                  disabled={testing || !status?.available}
                  onClick={() => void runTest("containment")}
                >
                  {testing ? "Testing…" : "Run Containment Test"}
                </button>
                <div className="sbox-run-cmd-group">
                  <input
                    type="text"
                    className="mono"
                    data-box-run-input=""
                    value={runInput}
                    onChange={(e) => setRunInput(e.target.value)}
                    placeholder={selected.test_command}
                  />
                  <button
                    type="button"
                    className="mx-btn"
                    data-box-run-command=""
                    disabled={testing || !status?.available}
                    onClick={() => void runTest("command")}
                  >
                    Run Test Command
                  </button>
                </div>
                {onOpenTerminal ? (
                  <button
                    type="button"
                    className="mx-btn"
                    data-box-open-shell=""
                    disabled={busy || !status?.available}
                    onClick={() => void handleOpenShell()}
                  >
                    Launch Boxed Shell
                  </button>
                ) : null}
              </div>

              <div className="sbox-preview-tabs">
                <button
                  type="button"
                  className={previewTab === "toml" ? "is-active" : ""}
                  data-box-preview-tab="toml"
                  onClick={() => setPreviewTab("toml")}
                >
                  box.toml
                </button>
                <button
                  type="button"
                  className={previewTab === "policy" ? "is-active" : ""}
                  data-box-preview-tab="policy"
                  onClick={() => setPreviewTab("policy")}
                >
                  Dogwood policy.dw
                </button>
                <button
                  type="button"
                  className={previewTab === "output" ? "is-active" : ""}
                  data-box-preview-tab="output"
                  onClick={() => setPreviewTab("output")}
                >
                  Test Output &amp; Decisions
                </button>
              </div>

              {previewTab === "toml" ? (
                <HighlightedCodeBlock
                  code={selected.toml_preview}
                  lang="toml"
                  dataAttr="toml"
                />
              ) : null}

              {previewTab === "policy" ? (
                <HighlightedCodeBlock
                  code={selected.policy_preview}
                  lang="rust"
                  dataAttr="policy"
                />
              ) : null}

              {previewTab === "output" ? (
                <div
                  className="sbox-output-wrap"
                  data-box-test-output=""
                  data-box-testing={testing ? "yes" : "no"}
                >
                  {!testResult ? (
                    <p className="muted vm-empty-hint">
                      Click “Run Containment Test” or “Run Test Command” to execute inside{" "}
                      <code>strands-box</code> and inspect live Dogwood policy decisions.
                    </p>
                  ) : (
                    <>
                      <div className="vm-exec-meta mono">
                        <span
                          className={testResult.passed ? "is-pass" : "is-fail"}
                          data-box-test-verdict={testResult.passed ? "pass" : "fail"}
                          data-box-test-mode={testResult.mode}
                        >
                          {testResult.passed ? "PASS" : "FAIL"}
                        </span>
                        <span>mode: {testResult.mode}</span>
                        <span>exit {testResult.exit_code}</span>
                        <span>{testResult.duration_ms}ms</span>
                        {testResult.backend_version ? (
                          <span>{testResult.backend_version}</span>
                        ) : null}
                      </div>

                      <div className="sbox-assertions">
                        {testResult.assertions.map((a) => (
                          <div
                            key={a.id}
                            className={`sbox-assertion ${a.passed ? "is-pass" : "is-fail"}`}
                            data-box-assertion={a.id}
                            data-assertion-passed={a.passed ? "yes" : "no"}
                          >
                            <div className="sbox-assertion-head">
                              <span className="sbox-assertion-title">
                                <span
                                  className={`sbox-assertion-check ${a.passed ? "is-pass" : "is-fail"}`}
                                  aria-hidden="true"
                                >
                                  {a.passed ? (
                                    <svg viewBox="0 0 16 16" width="11" height="11" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
                                      <path d="m3.5 8.2 3 3 6-6.4" />
                                    </svg>
                                  ) : (
                                    <svg viewBox="0 0 16 16" width="11" height="11" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round">
                                      <path d="m4.5 4.5 7 7M11.5 4.5l-7 7" />
                                    </svg>
                                  )}
                                </span>
                                <strong>{a.label}</strong>
                              </span>
                              <span className={`mx-pill ${a.passed ? "is-pass" : "is-fail"}`}>
                                {a.passed ? "PASS" : "FAIL"}
                              </span>
                            </div>
                            <span className="muted">{a.detail}</span>
                          </div>
                        ))}
                      </div>

                      <pre className="sbox-stdout mono" data-box-test-stdout="">
                        {testResult.stdout || testResult.stderr || "(no output)"}
                      </pre>

                      {testResult.decisions.length > 0 ? (
                        <div className="sbox-decisions">
                          <div className="mx-section-label">
                            Box Telemetry &amp; Dogwood Decisions ({testResult.decisions.length})
                          </div>
                          <ul className="sbox-decision-list">
                            {testResult.decisions.slice(-12).map((d, idx) => (
                              <li key={idx} className="sbox-decision-row mono">
                                <span
                                  className={`mx-pill ${d.verdict === "deny" ? "is-fail" : "is-pass"}`}
                                >
                                  {d.verdict}
                                </span>
                                <span>{d.action}</span>
                                <span className="muted">{d.rule}</span>
                                <span className="sbox-decision-target">
                                  {d.path || d.host || d.resource}
                                </span>
                              </li>
                            ))}
                          </ul>
                        </div>
                      ) : null}
                    </>
                  )}
                </div>
              ) : null}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
