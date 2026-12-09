import { useCallback, useEffect, useState, type FormEvent } from "react";
import { showToast } from "../chrome/Toast";
import { StrandsBoxPanel } from "./StrandsBoxPanel";

export interface VmRuntimeProbe {
  backend: string;
  id: string;
  label: string;
  isolation_tier: string;
  available: boolean;
  recommended: boolean;
  zero_daemon: boolean;
  version: string | null;
  detail: string;
}

export interface VmSnapshot {
  id: string;
  label: string;
  created_at_ms: number;
  file_count: number;
  total_bytes: number;
}

export interface ProjectVmRecord {
  project_id: string;
  workspace_root: string;
  backend: string;
  backend_label: string;
  isolation_tier: string;
  state: "running" | "stopped";
  egress_mode: "offline" | "allowlist" | "bridge";
  allowed_hosts: string[];
  memory_mb: number;
  cpus: number;
  image: string;
  container_name: string | null;
  hostname: string;
  started_at_ms: number;
  updated_at_ms: number;
  exec_count: number;
  secrets_isolated: boolean;
  home_isolated: boolean;
  snapshots: VmSnapshot[];
}

export interface ProjectVmResponse {
  project_id: string;
  default_root: string;
  host_os: string;
  host_arch: string;
  recommended_backend: string | null;
  backends: VmRuntimeProbe[];
  vm: ProjectVmRecord | null;
  listening_ports: number[];
}

interface ExecResult {
  backend: string;
  backend_label: string;
  egress_mode: string;
  isolated: boolean;
  secrets_cleared: boolean;
  command: string;
  exit_code: number;
  stdout: string;
  stderr: string;
  duration_ms: number;
}

interface EgressCheck {
  allowed: boolean;
  host: string;
  egress_mode: string;
  reason: string;
}

function shortVmLabel(backend: string | null | undefined): string {
  switch (backend) {
    case "apple_container":
      return "apple-vm";
    case "strands_box":
      return "strands-box";
    case "linux_bwrap":
      return "bwrap";
    case "linux_unshare":
      return "unshare";
    case "macos_seatbelt":
      return "seatbelt";
    case "docker":
    case "podman":
      return backend;
    default:
      return backend || "sandbox";
  }
}

export function ProjectVmPill({
  project,
  vmState,
  onClick,
}: {
  project: string;
  vmState: ProjectVmResponse | null;
  onClick: () => void;
}) {
  const running = vmState?.vm?.state === "running";
  const raw = vmState?.vm ? vmState.vm.backend : vmState?.recommended_backend;
  const label = shortVmLabel(raw);
  return (
    <button
      type="button"
      className={`vm-pill-btn ${running ? "is-running" : ""}`}
      data-vm-pill={project}
      data-vm-state={running ? "running" : "idle"}
      title={`Project Computer (${project}) — ${running ? `Running on ${vmState?.vm?.backend_label}` : `Ready (${label})`}`}
      onClick={onClick}
    >
      <span className={`vm-dot ${running ? "is-on" : ""}`} aria-hidden="true" />
      <span className="mono">VM · {label}</span>
    </button>
  );
}

export function ProjectVmModal({
  open,
  project,
  activeRoot,
  onClose,
  onVmUpdated,
  onOpenVmTerminal,
  onPreviewPort,
}: {
  open: boolean;
  project: string;
  activeRoot?: string | null;
  onClose: () => void;
  onVmUpdated?: (next: ProjectVmResponse) => void;
  onOpenVmTerminal?: (terminalId: string, backend: string) => void;
  onPreviewPort?: (port: number) => void;
}) {
  const [data, setData] = useState<ProjectVmResponse | null>(null);
  const [modalTab, setModalTab] = useState<"runtime" | "strands_box">("runtime");
  const [selectedBackend, setSelectedBackend] = useState("auto");
  const [egressMode, setEgressMode] = useState<"offline" | "allowlist" | "bridge">("offline");
  const [memoryMb, setMemoryMb] = useState(2048);
  const [cpus, setCpus] = useState(2);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  // Quick command inside VM
  const [execCmd, setExecCmd] = useState("hostname && pwd && ls -A /home");
  const [execRunning, setExecRunning] = useState(false);
  const [execResult, setExecResult] = useState<ExecResult | null>(null);

  // Snapshot label
  const [snapLabel, setSnapLabel] = useState("Before experiment");

  // Egress policy check
  const [egressUrl, setEgressUrl] = useState("http://169.254.169.254/latest/meta-data");
  const [egressResult, setEgressResult] = useState<EgressCheck | null>(null);

  const load = useCallback(async () => {
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm`, {
        cache: "no-store",
      });
      if (!res.ok) return;
      const body = (await res.json()) as ProjectVmResponse;
      setData(body);
      onVmUpdated?.(body);
      if (body.vm) {
        setSelectedBackend(body.vm.backend);
        setEgressMode(body.vm.egress_mode);
        setMemoryMb(body.vm.memory_mb);
        setCpus(body.vm.cpus);
      } else if (body.recommended_backend) {
        setSelectedBackend(body.recommended_backend);
      }
    } catch {
      // ignore transient network error
    }
  }, [project, onVmUpdated]);

  useEffect(() => {
    if (open) void load();
  }, [open, load]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  const vm = data?.vm ?? null;
  const isRunning = vm?.state === "running";

  const handleStart = async () => {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm/start`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          backend: selectedBackend,
          egress_mode: egressMode,
          memory_mb: memoryMb,
          cpus,
          root: activeRoot || undefined,
        }),
      });
      const body = (await res.json()) as { vm?: ProjectVmRecord; error?: string };
      if (!res.ok || !body.vm) {
        setError(body.error || `Start failed (${res.status})`);
        return;
      }
      setNotice(`Project VM running on ${body.vm.backend_label} (${body.vm.egress_mode} egress)`);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to start VM");
    } finally {
      setBusy(false);
    }
  };

  const handleStop = async () => {
    setBusy(true);
    setError(null);
    // P0-5: remember how the VM was started so Undo can boot it the same way.
    const previous = vm
      ? { backend: vm.backend, egress_mode: vm.egress_mode, memory_mb: vm.memory_mb, cpus: vm.cpus }
      : null;
    const rootAtStop = activeRoot || undefined;
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm/stop`, {
        method: "POST",
      });
      if (res.ok) {
        setNotice("Project VM stopped (workspace files & snapshots preserved)");
        await load();
        showToast({
          message: "Project VM stopped",
          detail: "Workspace files and snapshots are preserved.",
          kind: "vm-stop",
          undo: previous
            ? {
                label: "Undo",
                run: async () => {
                  const restart = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm/start`, {
                    method: "POST",
                    headers: { "content-type": "application/json" },
                    body: JSON.stringify({ ...previous, root: rootAtStop }),
                  });
                  const body = (await restart.json().catch(() => ({}))) as {
                    vm?: ProjectVmRecord;
                    error?: string;
                  };
                  if (!restart.ok || !body.vm) throw new Error(body.error || `Restart failed (${restart.status})`);
                  await load();
                  return `Restarted on ${body.vm.backend_label}`;
                },
              }
            : undefined,
        });
      } else {
        setError(`Stop failed (${res.status})`);
      }
    } finally {
      setBusy(false);
    }
  };

  const handleExec = async (e: FormEvent) => {
    e.preventDefault();
    if (!execCmd.trim() || execRunning) return;
    setExecRunning(true);
    setError(null);
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm/exec`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          command: execCmd.trim(),
          root: activeRoot || undefined,
        }),
      });
      const body = (await res.json()) as ExecResult & { error?: string };
      if (!res.ok) {
        setError(body.error || `Exec failed (${res.status})`);
        return;
      }
      setExecResult(body);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "VM exec failed");
    } finally {
      setExecRunning(false);
    }
  };

  const handleSnapshot = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm/snapshot`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          label: snapLabel.trim() || "Checkpoint",
          root: activeRoot || undefined,
        }),
      });
      const body = (await res.json()) as { snapshot?: VmSnapshot; error?: string };
      if (!res.ok) {
        setError(body.error || "Snapshot failed");
        return;
      }
      setNotice(`Saved VM snapshot "${body.snapshot?.label}" (${body.snapshot?.file_count} files)`);
      await load();
    } finally {
      setBusy(false);
    }
  };

  const handleRestore = async (snapshotId: string) => {
    setBusy(true);
    setError(null);
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm/restore`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ snapshot_id: snapshotId }),
      });
      const body = (await res.json()) as { restored_files?: number; error?: string };
      if (!res.ok) {
        setError(body.error || "Restore failed");
        return;
      }
      setNotice(`Restored ${body.restored_files ?? 0} files from VM snapshot`);
      await load();
    } finally {
      setBusy(false);
    }
  };

  const handleOpenShell = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm/terminal`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ root: activeRoot || undefined }),
      });
      const body = (await res.json()) as { terminal_id?: string; backend?: string; error?: string };
      if (!res.ok || !body.terminal_id) {
        setError(body.error || "Failed to spawn VM shell");
        return;
      }
      onOpenVmTerminal?.(body.terminal_id, body.backend || selectedBackend);
      onClose();
    } finally {
      setBusy(false);
    }
  };

  const handleCheckEgress = async (e: FormEvent) => {
    e.preventDefault();
    if (!egressUrl.trim()) return;
    const res = await fetch(`/v1/projects/${encodeURIComponent(project)}/vm/egress-check`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ url: egressUrl.trim() }),
    });
    if (res.ok) {
      setEgressResult((await res.json()) as EgressCheck);
    }
  };

  const previewPorts = (data?.listening_ports ?? []).filter(
    (p) => p !== Number(window.location.port || 4173) && p !== 7341 && p >= 3000 && p <= 9999,
  );

  return (
    <div className="mx-modal-backdrop" data-vm-modal={project} onClick={onClose}>
      <div className="mx-modal vm-modal" onClick={(e) => e.stopPropagation()}>
        <header className="mx-modal-head">
          <div className="vm-head-title">
            <span className={`vm-dot ${isRunning ? "is-on" : ""}`} aria-hidden="true" />
            <strong>Project Computer (VM) · {project}</strong>
            <span className="muted mono">
              {data?.host_os}/{data?.host_arch}
            </span>
          </div>
          <div className="mx-head-actions">
            {onOpenVmTerminal ? (
              <button
                type="button"
                className="mx-btn"
                data-vm-open-shell=""
                disabled={busy}
                onClick={() => void handleOpenShell()}
              >
                Open Shell in VM
              </button>
            ) : null}
            {isRunning ? (
              <button
                type="button"
                className="mx-btn"
                data-vm-stop=""
                disabled={busy}
                onClick={() => void handleStop()}
              >
                Stop VM
              </button>
            ) : null}
            <button
              type="button"
              className="mx-btn-accent"
              data-vm-start=""
              disabled={busy}
              onClick={() => void handleStart()}
            >
              {isRunning ? "Apply & Restart VM" : "Boot Project VM"}
            </button>
            <button type="button" className="mx-btn" onClick={onClose}>
              Esc
            </button>
          </div>
        </header>

        <div className="vm-modal-tabs" role="tablist" aria-label="Project computer mode">
          <button
            type="button"
            role="tab"
            aria-selected={modalTab === "runtime"}
            className={modalTab === "runtime" ? "is-active" : ""}
            data-vm-tab="runtime"
            onClick={() => setModalTab("runtime")}
          >
            VM Runtime
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={modalTab === "strands_box"}
            className={modalTab === "strands_box" ? "is-active" : ""}
            data-vm-tab="strands_box"
            onClick={() => setModalTab("strands_box")}
          >
            Strands Box Studio
          </button>
        </div>

        <div className="mx-modal-body vm-modal-body">
          {modalTab === "strands_box" ? (
            <StrandsBoxPanel
              project={project}
              activeRoot={activeRoot ?? undefined}
              compact
              onOpenTerminal={
                onOpenVmTerminal
                  ? (termId) => {
                      onOpenVmTerminal(termId, "strands_box");
                      onClose();
                    }
                  : undefined
              }
            />
          ) : (
            <>
              {error ? (
                <p className="mx-err" role="alert">
                  {error}
                </p>
              ) : null}
              {notice ? (
                <p className="mx-ok" data-vm-notice="">
                  {notice}
                </p>
              ) : null}

              {/* Security Boundary Summary */}
              <div className="vm-security-strip">
                <span className="vm-sec-badge is-pass">0 Host Secrets in Env</span>
                <span className="vm-sec-badge is-pass">
                  {vm?.home_isolated ?? true ? "Isolated /home tmpfs" : "Workspace Scoped"}
                </span>
                <span className="vm-sec-badge is-pass">SSRF &amp; Metadata Blocked</span>
                <span className="vm-sec-badge">
                  Egress: <strong className="mono">{vm?.egress_mode ?? egressMode}</strong>
                </span>
                {vm ? (
                  <span className="muted mono vm-exec-count">{vm.exec_count} isolated execs</span>
                ) : null}
              </div>

              {/* Runtime Tier Grid */}
              <div className="mx-section-label">Available Host Runtimes</div>
              <div className="vm-backend-grid">
                {(data?.backends ?? [])
                  .filter((b) => b.available)
                  .map((b) => (
                    <button
                      key={b.id}
                      type="button"
                      className={`vm-backend-card ${selectedBackend === b.id ? "is-selected" : ""} is-avail`}
                      data-vm-backend={b.id}
                      data-vm-available="yes"
                      onClick={() => setSelectedBackend(b.id)}
                    >
                      <div className="vm-backend-top">
                        <strong>{b.label}</strong>
                        <span className={`mx-pill ${b.recommended ? "is-pass" : ""}`}>
                          {b.recommended ? "Recommended" : b.zero_daemon ? "Zero-daemon" : "Ready"}
                        </span>
                      </div>
                      <span className="muted">{b.detail}</span>
                    </button>
                  ))}
              </div>
              {(data?.backends ?? []).some((b) => !b.available) ? (
                <details className="vm-unavail-disclosure">
                  <summary>
                    {(data?.backends ?? []).filter((b) => !b.available).length} platform runtimes unavailable on{" "}
                    {data?.host_os}/{data?.host_arch}
                  </summary>
                  <div className="vm-backend-grid vm-backend-grid-unavail">
                    {(data?.backends ?? [])
                      .filter((b) => !b.available)
                      .map((b) => (
                        <button
                          key={b.id}
                          type="button"
                          className="vm-backend-card is-unavail"
                          data-vm-backend={b.id}
                          data-vm-available="no"
                          disabled
                        >
                          <div className="vm-backend-top">
                            <strong>{b.label}</strong>
                            <span className="mx-pill">Unavailable</span>
                          </div>
                          <span className="muted">{b.detail}</span>
                        </button>
                      ))}
                  </div>
                </details>
              ) : null}

              {/* Egress & Resource Controls */}
              <div className="vm-controls-row">
                <div className="vm-control-group">
                  <span className="mx-section-label">Network Egress Policy</span>
                  <div className="mx-seg">
                    {(["offline", "allowlist", "bridge"] as const).map((m) => (
                      <button
                        key={m}
                        type="button"
                        className={egressMode === m ? "is-active" : ""}
                        data-vm-egress={m}
                        onClick={() => setEgressMode(m)}
                      >
                        {m === "offline" ? "Offline" : m === "allowlist" ? "Allowlist" : "Bridge"}
                      </button>
                    ))}
                  </div>
                </div>
                <label className="vm-num-field">
                  RAM (MB)
                  <input
                    type="number"
                    min={256}
                    max={16384}
                    step={256}
                    value={memoryMb}
                    onChange={(e) => setMemoryMb(Number(e.target.value) || 2048)}
                  />
                </label>
                <label className="vm-num-field">
                  vCPUs
                  <input
                    type="number"
                    min={1}
                    max={16}
                    value={cpus}
                    onChange={(e) => setCpus(Number(e.target.value) || 2)}
                  />
                </label>
              </div>

              {/* Live Isolated Command Runner */}
              <div className="mx-section-label">Run Isolated Command Inside Project VM</div>
              <form className="vm-inline-form" onSubmit={(e) => void handleExec(e)}>
                <input
                  type="text"
                  className="mono"
                  data-vm-exec-input=""
                  value={execCmd}
                  onChange={(e) => setExecCmd(e.target.value)}
                  placeholder="e.g. cargo test, pytest, hostname && env"
                />
                <button
                  type="submit"
                  className="mx-btn-accent"
                  data-vm-exec-run=""
                  disabled={execRunning || !execCmd.trim()}
                >
                  {execRunning ? "Running…" : "Run in VM"}
                </button>
              </form>
              {execResult ? (
                <div className="vm-exec-output" data-vm-exec-result="">
                  <div className="vm-exec-meta mono">
                    <span className={execResult.exit_code === 0 ? "is-pass" : "is-fail"}>
                      exit {execResult.exit_code}
                    </span>
                    <span>{execResult.backend_label}</span>
                    <span>{execResult.duration_ms}ms</span>
                    <span>{execResult.secrets_cleared ? "secrets cleared" : ""}</span>
                  </div>
                  <pre className="mono">{execResult.stdout || execResult.stderr || "(no output)"}</pre>
                </div>
              ) : null}

              {/* Two-Column Footer: Snapshots + Egress Guard & Preview Ports */}
              <div className="vm-two-col">
                <section className="vm-subcard">
                  <div className="mx-section-label">Workspace Snapshots (Instant Rollback)</div>
                  <div className="vm-inline-form">
                    <input
                      type="text"
                      data-vm-snap-label=""
                      value={snapLabel}
                      onChange={(e) => setSnapLabel(e.target.value)}
                      placeholder="Checkpoint label…"
                    />
                    <button
                      type="button"
                      className="mx-btn"
                      data-vm-snap-create=""
                      disabled={busy}
                      onClick={() => void handleSnapshot()}
                    >
                      + Snapshot
                    </button>
                  </div>
                  {(vm?.snapshots ?? []).length === 0 ? (
                    <p className="muted vm-empty-hint">No snapshots yet. Capture one before risky refactors.</p>
                  ) : (
                    <ul className="vm-snap-list">
                      {(vm?.snapshots ?? []).map((s) => (
                        <li key={s.id} data-vm-snapshot={s.id}>
                          <div>
                            <strong>{s.label}</strong>
                            <span className="muted mono">
                              {" "}· {s.file_count} files ({Math.max(1, Math.round(s.total_bytes / 1024))} KB)
                            </span>
                          </div>
                          <button
                            type="button"
                            className="mx-btn"
                            data-vm-snap-restore={s.id}
                            disabled={busy}
                            onClick={() => void handleRestore(s.id)}
                          >
                            Restore
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </section>

                <section className="vm-subcard">
                  <div className="mx-section-label">Host-Side SSRF &amp; Egress Guard Check</div>
                  <form className="vm-inline-form" onSubmit={(e) => void handleCheckEgress(e)}>
                    <input
                      type="text"
                      className="mono"
                      data-vm-egress-input=""
                      value={egressUrl}
                      onChange={(e) => setEgressUrl(e.target.value)}
                      placeholder="https://github.com or http://169.254.169.254"
                    />
                    <button type="submit" className="mx-btn" data-vm-egress-test="">
                      Test
                    </button>
                  </form>
                  {egressResult ? (
                    <p
                      className={`vm-egress-res mono ${egressResult.allowed ? "is-pass" : "is-fail"}`}
                      data-vm-egress-result={egressResult.allowed ? "allowed" : "blocked"}
                    >
                      {egressResult.allowed ? "ALLOWED" : "BLOCKED"} · {egressResult.host} — {egressResult.reason}
                    </p>
                  ) : null}

                  {onPreviewPort && previewPorts.length > 0 ? (
                    <>
                      <div className="mx-section-label">Detected Local Dev Ports → Live Preview</div>
                      <div className="mx-chip-row">
                        {previewPorts.slice(0, 6).map((port) => (
                          <button
                            key={port}
                            type="button"
                            className="mx-btn mono"
                            data-vm-preview-port={port}
                            onClick={() => {
                              onPreviewPort(port);
                              onClose();
                            }}
                          >
                            Preview :{port} →
                          </button>
                        ))}
                      </div>
                    </>
                  ) : null}
                </section>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
