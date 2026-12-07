import { useCallback, useEffect, useState, type FormEvent } from "react";

interface FleetProjectRow {
  id: string;
  name: string;
  total_cards: number;
  active_cards: number;
  needs_you: number;
  merged_cards: number;
  merge_conflicts: number;
}

interface PendingApproval {
  project_id: string;
  card_id: string;
  title: string;
  agent_id: string | null;
  reason: string;
  branch: string | null;
}

interface FleetOverview {
  summary: {
    projects: number;
    total_cards: number;
    active_cards: number;
    merged_cards: number;
    pending_approvals: number;
    merge_conflicts: number;
    live_terminals: number;
    connected_llms: number;
    installed_clis: number;
    open_missions: number;
  };
  projects: FleetProjectRow[];
  pending_approvals: PendingApproval[];
  tokens: {
    total_tokens: number;
    total_calls: number;
    window_5h_tokens: number;
  };
  telemetry: {
    cpu_cores: number;
    load_1m: number;
    mem_used_pct: number;
    disk_used_pct: number;
  };
}

interface MissionTask {
  id: string;
  title: string;
  role: string;
  harness_id: string;
  harness_name: string;
  harness_accent: string;
  board_card_id: string | null;
  status: string;
}

interface AutopilotMission {
  id: string;
  project_id: string;
  goal: string;
  acceptance_criteria: string[];
  autonomy_level: string;
  status: string;
  decomposition_source: string;
  tasks: MissionTask[];
}

interface WorkspacePackage {
  name: string;
  kind: string;
  path: string;
  internal_deps: string[];
  dependents: string[];
  test_command: string;
}

interface ArchitectureResponse {
  workspace_root: string;
  package_count: number;
  edge_count: number;
  shared_modules: Array<{ name: string; dependents_count: number; dependents: string[] }>;
  packages: WorkspacePackage[];
  impact: {
    focus: string;
    direct_dependents: string[];
    transitive_affected: string[];
    blast_radius_count: number;
    recommended_tests: string[];
  } | null;
}

export function FleetPage({ search }: { search: string }) {
  const defaultProject = new URLSearchParams(search).get("project") || "jarvis";
  const [tab, setTab] = useState<"overview" | "autopilot" | "architecture">("overview");
  const [overview, setOverview] = useState<FleetOverview | null>(null);
  const [missions, setMissions] = useState<AutopilotMission[]>([]);
  const [arch, setArch] = useState<ArchitectureResponse | null>(null);
  const [focusPkg, setFocusPkg] = useState<string>("jarvis-events");
  const [ready, setReady] = useState(false);

  // Autopilot form
  const [missionProject, setMissionProject] = useState(defaultProject);
  const [missionGoal, setMissionGoal] = useState("");
  const [missionCriteria, setMissionCriteria] = useState("");
  const [missionAutonomy, setMissionAutonomy] = useState("supervised");
  const [useLlm, setUseLlm] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [banner, setBanner] = useState<string | null>(null);
  const [copiedCmd, setCopiedCmd] = useState<string | null>(null);

  const loadAll = useCallback(async () => {
    try {
      const [ovRes, mRes] = await Promise.all([
        fetch("/v1/fleet/overview", { cache: "no-store" }),
        fetch("/v1/fleet/missions", { cache: "no-store" }),
      ]);
      if (ovRes.ok) setOverview((await ovRes.json()) as FleetOverview);
      if (mRes.ok) {
        const body = (await mRes.json()) as { missions?: AutopilotMission[] };
        setMissions(body.missions ?? []);
      }
    } finally {
      setReady(true);
    }
  }, []);

  const loadArch = useCallback(async (focus: string) => {
    const q = focus ? `?focus=${encodeURIComponent(focus)}` : "";
    const res = await fetch(`/v1/fleet/architecture${q}`, { cache: "no-store" });
    if (res.ok) setArch((await res.json()) as ArchitectureResponse);
  }, []);

  useEffect(() => {
    void loadAll();
    void loadArch(focusPkg);
  }, [loadAll, loadArch, focusPkg]);

  const handleResolveApproval = async (project: string, cardId: string, decision: "approve" | "reject") => {
    const res = await fetch(
      `/v1/fleet/approvals/${encodeURIComponent(project)}/${encodeURIComponent(cardId)}`,
      {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ decision }),
      },
    );
    if (res.ok) {
      setBanner(`${decision === "approve" ? "Approved" : "Rejected"} ${cardId}`);
      window.setTimeout(() => setBanner(null), 3000);
      await loadAll();
    }
  };

  const handleCreateMission = async (e: FormEvent) => {
    e.preventDefault();
    if (!missionGoal.trim() || submitting) return;
    setSubmitting(true);
    try {
      const criteria = missionCriteria
        .split("\n")
        .map((s) => s.trim())
        .filter(Boolean);
      const res = await fetch("/v1/fleet/missions", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project_id: missionProject.trim() || "jarvis",
          goal: missionGoal.trim(),
          acceptance_criteria: criteria,
          autonomy_level: missionAutonomy,
          use_llm: useLlm,
        }),
      });
      if (res.ok) {
        setMissionGoal("");
        setMissionCriteria("");
        setBanner("Mission planned with auto-selected Task Harnesses");
        window.setTimeout(() => setBanner(null), 3000);
        await loadAll();
      }
    } finally {
      setSubmitting(false);
    }
  };

  const handleMissionState = async (id: string, status?: string, autonomy_level?: string) => {
    const res = await fetch(`/v1/fleet/missions/${encodeURIComponent(id)}/state`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ status, autonomy_level }),
    });
    if (res.ok) await loadAll();
  };

  const handleDispatchMission = async (id: string) => {
    const res = await fetch(`/v1/fleet/missions/${encodeURIComponent(id)}/dispatch`, {
      method: "POST",
    });
    if (res.ok) {
      const body = (await res.json()) as { dispatched_cards?: string[] };
      setBanner(`Dispatched ${body.dispatched_cards?.length ?? 0} real cards onto Board`);
      window.setTimeout(() => setBanner(null), 3500);
      await loadAll();
    }
  };

  const copyCommand = (cmd: string) => {
    void navigator.clipboard?.writeText(cmd);
    setCopiedCmd(cmd);
    window.setTimeout(() => {
      setCopiedCmd((curr) => (curr === cmd ? null : curr));
    }, 1500);
  };

  const jumpToApprovals = () => {
    setTab("overview");
    window.setTimeout(() => {
      document.querySelector("[data-fleet-approvals]")?.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }, 30);
  };

  const formatKind = (kind: string): string => {
    if (kind === "rust_crate") return "crate";
    if (kind === "web_app" || kind === "node_app") return "web app";
    if (kind === "python_pkg") return "python";
    return kind.replace(/_/g, " ");
  };

  const formatAutonomy = (level: string): string => level.replace(/_/g, " ");

  const s = overview?.summary;

  return (
    <main className="fleet-page" data-surface="fleet" data-ready={ready ? "yes" : "no"}>
      <header className="fleet-topbar topbar" data-topbar="">
        <div className="fleet-title-group">
          <h1>Fleet</h1>
          <div className="fleet-tabs" role="tablist" aria-label="Fleet sections">
            <button
              type="button"
              role="tab"
              aria-selected={tab === "overview"}
              className={tab === "overview" ? "is-active" : ""}
              data-fleet-tab="overview"
              onClick={() => setTab("overview")}
            >
              Overview
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "autopilot"}
              className={tab === "autopilot" ? "is-active" : ""}
              data-fleet-tab="autopilot"
              onClick={() => setTab("autopilot")}
            >
              Autopilot ({missions.length})
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "architecture"}
              className={tab === "architecture" ? "is-active" : ""}
              data-fleet-tab="architecture"
              onClick={() => setTab("architecture")}
            >
              Architecture ({arch?.package_count ?? 0})
            </button>
          </div>
        </div>
        <div className="fleet-topbar-telemetry mono muted">
          <span>load {overview?.telemetry.load_1m.toFixed(2) ?? "0.00"}</span>
          <span>·</span>
          <span>RAM {overview?.telemetry.mem_used_pct ?? 0}%</span>
          <span>·</span>
          <span>{(overview?.tokens.total_tokens ?? 0).toLocaleString()} tok</span>
        </div>
      </header>

      <div className="fleet-body">
        {banner ? (
          <div className="fleet-banner" data-fleet-banner="">
            {banner}
          </div>
        ) : null}

        {/* Measured KPI Strip */}
        <section className="fleet-kpi-bar" aria-label="Global fleet telemetry">
          <div className="fleet-kpi">
            <span className="muted">Projects</span>
            <strong className="mono">{s?.projects ?? 0}</strong>
          </div>
          <div className="fleet-kpi">
            <span className="muted">Active Cards</span>
            <strong className="mono">{s?.active_cards ?? 0}</strong>
          </div>
          <button
            type="button"
            className={`fleet-kpi fleet-kpi-btn ${(s?.pending_approvals ?? 0) > 0 ? "is-warn" : ""}`}
            onClick={jumpToApprovals}
            title="Jump to Human Approval Queue"
          >
            <span className="muted">Pending Approvals</span>
            <strong className="mono">{s?.pending_approvals ?? 0}</strong>
          </button>
          <div className="fleet-kpi">
            <span className="muted">Live Terminals</span>
            <strong className="mono">{s?.live_terminals ?? 0}</strong>
          </div>
          <div className="fleet-kpi">
            <span className="muted">Open Missions</span>
            <strong className="mono">{s?.open_missions ?? 0}</strong>
          </div>
        </section>

        {tab === "overview" ? (
          <div className="fleet-grid">
            <section className="fleet-section" data-fleet-projects="">
              <div className="fleet-section-head">
                <h2>Projects</h2>
                <span className="mono muted">{overview?.projects.length ?? 0} registered</span>
              </div>
              <table className="mx-table">
                <thead>
                  <tr>
                    <th>Project</th>
                    <th>Active</th>
                    <th>Needs You</th>
                    <th>Merged</th>
                    <th>Overlaps</th>
                    <th>Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {(overview?.projects ?? []).map((p) => (
                    <tr key={p.id} data-fleet-project={p.id}>
                      <td>
                        <strong>{p.name}</strong> <span className="mono muted">{p.id}</span>
                      </td>
                      <td className="mono">{p.active_cards}</td>
                      <td className="mono">{p.needs_you}</td>
                      <td className="mono">{p.merged_cards}</td>
                      <td className="mono">{p.merge_conflicts}</td>
                      <td className="fleet-row-actions">
                        <a className="mx-btn" href={`/code?project=${encodeURIComponent(p.id)}`}>
                          Code
                        </a>
                        <a className="mx-btn" href={`/board?project=${encodeURIComponent(p.id)}`}>
                          Board
                        </a>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </section>

            <section className="fleet-section" data-fleet-approvals="">
              <div className="fleet-section-head">
                <h2>Human Approval Queue</h2>
                <span className="muted">Cards waiting on operator decision</span>
              </div>
              {!overview || overview.pending_approvals.length === 0 ? (
                <p className="muted mx-note">All clear — no cards are waiting for human approval.</p>
              ) : (
                <div className="fleet-approval-list">
                  {overview.pending_approvals.map((a) => (
                    <div
                      key={`${a.project_id}:${a.card_id}`}
                      className="fleet-approval-row"
                      data-fleet-approval={a.card_id}
                    >
                      <div>
                        <div className="fleet-approval-title">
                          <span className="mx-pill is-wait">{a.project_id}</span>
                          <strong>{a.title}</strong>
                        </div>
                        <p className="muted">{a.reason}</p>
                      </div>
                      <div className="fleet-row-actions">
                        <button
                          type="button"
                          className="mx-btn-pass"
                          data-fleet-approve={a.card_id}
                          onClick={() => void handleResolveApproval(a.project_id, a.card_id, "approve")}
                        >
                          Approve &amp; Resume
                        </button>
                        <button
                          type="button"
                          className="mx-btn"
                          onClick={() => void handleResolveApproval(a.project_id, a.card_id, "reject")}
                        >
                          Drop
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </section>
          </div>
        ) : null}

        {tab === "autopilot" ? (
          <div className="fleet-autopilot-layout">
            <form className="fleet-mission-form" onSubmit={(e) => void handleCreateMission(e)}>
              <h2>Launch Factory Autopilot Mission</h2>
              <p className="muted">
                Decompose an engineering goal into harness-matched subtasks and dispatch cards onto the target board.
              </p>
              <div className="mx-form-row">
                <label>
                  Target Project
                  <input
                    type="text"
                    data-mission-project=""
                    value={missionProject}
                    onChange={(e) => setMissionProject(e.target.value)}
                  />
                </label>
                <label>
                  Autonomy Level
                  <select
                    data-mission-autonomy=""
                    value={missionAutonomy}
                    onChange={(e) => setMissionAutonomy(e.target.value)}
                  >
                    <option value="manual">Manual — human triggers every stage</option>
                    <option value="assisted">Assisted — AI plans, human approves</option>
                    <option value="supervised">Supervised — autonomous with approval gates</option>
                    <option value="policy_autonomous">Policy-Autonomous — bounded auto-execution</option>
                  </select>
                </label>
              </div>
              <label>
                Mission Goal
                <input
                  type="text"
                  data-mission-goal=""
                  value={missionGoal}
                  onChange={(e) => setMissionGoal(e.target.value)}
                  placeholder="e.g. Implement OAuth2 PKCE login with Playwright regression suite"
                />
              </label>
              <label>
                Acceptance Criteria (one per line)
                <textarea
                  rows={3}
                  data-mission-criteria=""
                  value={missionCriteria}
                  onChange={(e) => setMissionCriteria(e.target.value)}
                  placeholder="PKCE verifier checked server-side&#10;Playwright login flow passes in CI"
                />
              </label>
              <div className="fleet-form-foot">
                <label className="mx-check">
                  <input
                    type="checkbox"
                    checked={useLlm}
                    onChange={(e) => setUseLlm(e.target.checked)}
                  />
                  Use connected LLM for decomposition (falls back to deterministic plan)
                </label>
                <button
                  type="submit"
                  className="mx-btn-accent"
                  data-mission-create=""
                  disabled={submitting || !missionGoal.trim()}
                >
                  {submitting ? "Planning…" : "Plan Mission"}
                </button>
              </div>
            </form>

            <section className="fleet-missions-list" data-fleet-missions="">
              <h2>Active &amp; Planned Missions</h2>
              {missions.length === 0 ? (
                <p className="muted mx-note">No autopilot missions yet. Plan your first mission above.</p>
              ) : (
                missions.map((m) => {
                  const undispatched = m.tasks.some((t) => !t.board_card_id);
                  return (
                    <article key={m.id} className="fleet-mission-row" data-mission-id={m.id}>
                      <header className="fleet-mission-head">
                        <div className="fleet-mission-title">
                          <h3>{m.goal}</h3>
                          <div className="fleet-mission-meta">
                            <span className="mono muted">{m.project_id}</span>
                            <span className="muted">·</span>
                            <span
                              className={`mx-pill ${m.status === "running" ? "is-pass" : m.status === "paused" ? "is-wait" : ""}`}
                              data-mission-status={m.status}
                            >
                              {m.status}
                            </span>
                            <span className="muted">{formatAutonomy(m.autonomy_level)}</span>
                            <span className="muted">·</span>
                            <span className="muted mono">{m.decomposition_source}</span>
                          </div>
                        </div>
                        <div className="fleet-row-actions">
                          {undispatched ? (
                            <button
                              type="button"
                              className="mx-btn-pass"
                              data-mission-dispatch={m.id}
                              onClick={() => void handleDispatchMission(m.id)}
                            >
                              Dispatch to Board
                            </button>
                          ) : (
                            <a className="mx-btn" href={`/board?project=${encodeURIComponent(m.project_id)}`}>
                              View on Board →
                            </a>
                          )}
                          {m.status !== "paused" && m.status !== "cancelled" ? (
                            <button
                              type="button"
                              className="mx-btn"
                              data-mission-pause={m.id}
                              onClick={() => void handleMissionState(m.id, "paused")}
                            >
                              Pause
                            </button>
                          ) : null}
                          {m.status === "paused" ? (
                            <button
                              type="button"
                              className="mx-btn-accent"
                              data-mission-resume={m.id}
                              onClick={() => void handleMissionState(m.id, "running")}
                            >
                              Resume
                            </button>
                          ) : null}
                        </div>
                      </header>
                      <ul className="fleet-subtasks">
                        {m.tasks.map((t) => (
                          <li key={t.id}>
                            <span className="mx-pill">{t.role}</span>
                            <span>{t.title}</span>
                            <span className="mx-pill is-accent">{t.harness_name}</span>
                            {t.board_card_id ? (
                              <span className="mono muted" data-mission-card={t.board_card_id}>
                                #{t.board_card_id}
                              </span>
                            ) : null}
                          </li>
                        ))}
                      </ul>
                    </article>
                  );
                })
              )}
            </section>
          </div>
        ) : null}

        {tab === "architecture" ? (
          <div className="fleet-arch-layout" data-fleet-arch="">
            <section className="fleet-section">
              <div className="fleet-section-head">
                <h2>Workspace Dependency Map</h2>
                <span className="mono muted">
                  {arch?.package_count ?? 0} packages · {arch?.edge_count ?? 0} internal edges
                </span>
              </div>
              <div className="mx-chip-row">
                {(arch?.shared_modules ?? []).map((sm) => (
                  <button
                    key={sm.name}
                    type="button"
                    className={`mx-btn ${focusPkg === sm.name ? "is-active-chip" : ""}`}
                    data-arch-hotspot={sm.name}
                    onClick={() => setFocusPkg(sm.name)}
                  >
                    {sm.name} <span className="muted mono">({sm.dependents_count})</span>
                  </button>
                ))}
              </div>
              <table className="mx-table">
                <thead>
                  <tr>
                    <th>Package</th>
                    <th>Kind</th>
                    <th>Path</th>
                    <th>Depends On</th>
                    <th>Used By</th>
                  </tr>
                </thead>
                <tbody>
                  {(arch?.packages ?? []).map((pkg) => {
                    const isFocused = pkg.name === focusPkg;
                    const isImpacted = arch?.impact?.transitive_affected.includes(pkg.name) ?? false;
                    return (
                      <tr
                        key={pkg.name}
                        className={isFocused ? "is-focused" : isImpacted ? "is-impacted" : ""}
                        data-arch-pkg={pkg.name}
                        onClick={() => setFocusPkg(pkg.name)}
                      >
                        <td className="mono fleet-pkg-name">
                          <strong>{pkg.name}</strong>
                        </td>
                        <td className="muted fleet-pkg-kind">{formatKind(pkg.kind)}</td>
                        <td className="mono muted">{pkg.path}</td>
                        <td className="mono">{pkg.internal_deps.join(", ") || "—"}</td>
                        <td className="mono">{pkg.dependents.length}</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </section>

            <aside className="fleet-section fleet-impact-panel" data-arch-impact="">
              <h2>Change-Impact Blast Radius</h2>
              {arch?.impact ? (
                <>
                  <p>
                    Changing <code className="mono">{arch.impact.focus}</code> transitively impacts{" "}
                    <strong>{arch.impact.blast_radius_count}</strong> workspace packages:
                  </p>
                  <div className="mx-chip-row">
                    {arch.impact.transitive_affected.map((name) => (
                      <button
                        key={name}
                        type="button"
                        className="fleet-impact-chip mono"
                        data-arch-affected={name}
                        title={`Inspect blast radius of ${name}`}
                        onClick={() => setFocusPkg(name)}
                      >
                        {name}
                      </button>
                    ))}
                    {arch.impact.transitive_affected.length === 0 ? (
                      <span className="muted">Leaf package — zero downstream dependents.</span>
                    ) : null}
                  </div>
                  <div className="mx-section-label">Recommended Regression Gate Commands</div>
                  <div className="fleet-cmd-list">
                    {arch.impact.recommended_tests.slice(0, 8).map((cmd) => (
                      <div key={cmd} className="fleet-cmd-row">
                        <code className="mono mx-recipe-cmd">{cmd}</code>
                        <button
                          type="button"
                          className="fleet-cmd-copy"
                          onClick={() => copyCommand(cmd)}
                        >
                          {copiedCmd === cmd ? "Copied" : "Copy"}
                        </button>
                      </div>
                    ))}
                  </div>
                </>
              ) : (
                <p className="muted">Click any package row to compute its exact transitive blast radius.</p>
              )}
            </aside>
          </div>
        ) : null}
      </div>
    </main>
  );
}
