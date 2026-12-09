import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import { navigateSpa } from "../chrome/Shell";
import { StudioTaskDrawer, taskToDrawerTarget, type DrawerTarget } from "./StudioTaskDrawer";
import { StudioTopbar } from "./StudioTopbar";
import { ActionGlyph, avatarColorClass, KpiGlyph, ProjectGlyph } from "./StudioIcons";
import {
  fetchStudioWorkspace,
  formattedToday,
  formatRelativeTime,
  initialsOf,
  notifyStudioRefresh,
  projectStatusMeta,
  projectTone,
  readPinnedKeys,
  slugifyId,
  taskPinKey,
  taskPriorityBars,
  timeGreeting,
  togglePinnedKey,
  type StudioInboxItem,
  type StudioTaskItem,
  type StudioWorkspacePayload,
} from "./types";

type HomeTaskTab = "needs_you" | "active" | "backlog" | "completed";

const BACKLOG_LANES = new Set(["ideas", "specced", "ready"]);
const ACTIVE_LANES = new Set(["working", "needs_you", "review", "qa", "ready_to_merge"]);
const COMPLETED_LANES = new Set(["merged", "shipped", "learned"]);

function StatusRing({ lane, blocked }: { lane: string; blocked: string | null }) {
  const tone = blocked
    ? "fail"
    : lane === "needs_you" || lane === "qa"
      ? "wait"
      : lane === "working" || lane === "review"
        ? "accent"
        : lane === "ready_to_merge" || COMPLETED_LANES.has(lane)
          ? "pass"
          : "muted";
  const filled = COMPLETED_LANES.has(lane);
  const partial = lane === "working" || lane === "needs_you" || lane === "review" || lane === "qa";
  return (
    <span
      className={`studio-ring studio-ring-${tone} ${filled ? "is-filled" : partial ? "is-partial" : ""}`}
      aria-hidden="true"
    />
  );
}

function PriorityBars({
  lane,
  blocked,
  gateFailures,
}: {
  lane: string;
  blocked: string | null;
  gateFailures: number;
}) {
  const meta = taskPriorityBars(lane, blocked, gateFailures);
  if (meta.urgent) {
    return (
      <span className="studio-urgent-badge" title={meta.label} aria-label={meta.label}>
        !
      </span>
    );
  }
  return (
    <span className="studio-bars" title={meta.label} aria-label={meta.label}>
      <span className={meta.level >= 1 ? "is-on" : ""} />
      <span className={meta.level >= 2 ? "is-on" : ""} />
      <span className={meta.level >= 3 ? "is-on" : ""} />
    </span>
  );
}

export function StudioHomePage({ search }: { search: string }) {
  const params = useMemo(() => new URLSearchParams(search), [search]);
  const currentProject = params.get("project") || "jarvis";
  const [data, setData] = useState<StudioWorkspacePayload | null>(null);
  const [ready, setReady] = useState(false);
  const [tab, setTab] = useState<HomeTaskTab>("active");
  const [pinned, setPinned] = useState<Set<string>>(() => readPinnedKeys());
  const [drawer, setDrawer] = useState<DrawerTarget | null>(null);

  // Quick-create modals
  const [newTaskOpen, setNewTaskOpen] = useState(false);
  const [newTaskTitle, setNewTaskTitle] = useState("");
  const [newTaskProject, setNewTaskProject] = useState(currentProject);
  const [newTaskError, setNewTaskError] = useState<string | null>(null);

  const [newProjectOpen, setNewProjectOpen] = useState(() => params.get("newProject") === "1");
  const [newProjectName, setNewProjectName] = useState("");
  const [newProjectError, setNewProjectError] = useState<string | null>(null);

  const [busyCard, setBusyCard] = useState<string | null>(null);
  const [statusNotice, setStatusNotice] = useState<string | null>(null);

  const load = useCallback(async () => {
    const payload = await fetchStudioWorkspace({ limit: 24 });
    if (payload) {
      setData(payload);
    }
    setReady(true);
  }, []);

  useEffect(() => {
    void load();
    const onRefresh = () => void load();
    window.addEventListener("jarvis-studio-refresh", onRefresh);
    const timer = window.setInterval(() => void load(), 15_000);
    return () => {
      window.removeEventListener("jarvis-studio-refresh", onRefresh);
      window.clearInterval(timer);
    };
  }, [load]);

  useEffect(() => {
    setNewTaskProject(currentProject);
  }, [currentProject]);

  const tasks = data?.tasks ?? [];
  const projects = data?.projects ?? [];
  const inbox = data?.inbox ?? [];
  const activity = data?.activity ?? [];
  const summary = data?.summary;

  const counts = useMemo(() => {
    let needs = 0;
    let active = 0;
    let backlog = 0;
    let completed = 0;
    for (const t of tasks) {
      if (t.lane === "needs_you") needs += 1;
      if (ACTIVE_LANES.has(t.lane)) active += 1;
      if (BACKLOG_LANES.has(t.lane)) backlog += 1;
      if (COMPLETED_LANES.has(t.lane)) completed += 1;
    }
    return { needs, active, backlog, completed };
  }, [tasks]);

  // If active has nothing yet but backlog has items, pick a sensible view only when switching initially
  const filteredTasks = useMemo(() => {
    const base = tasks.filter((t) => {
      if (tab === "needs_you") return t.lane === "needs_you";
      if (tab === "active") return ACTIVE_LANES.has(t.lane);
      if (tab === "backlog") return BACKLOG_LANES.has(t.lane);
      return COMPLETED_LANES.has(t.lane);
    });
    return base.slice(0, 8);
  }, [tasks, tab]);

  const groupedAttention = useMemo(() => {
    const groups: Array<{ id: string; label: string; items: StudioInboxItem[] }> = [
      { id: "needs_you", label: "Needs you now", items: [] },
      { id: "ready_to_merge", label: "Ready to merge", items: [] },
      { id: "review_qa", label: "In review & QA", items: [] },
    ];
    for (const item of inbox) {
      if (item.kind === "needs_you" || item.kind === "attention") groups[0].items.push(item);
      else if (item.kind === "ready_to_merge") groups[1].items.push(item);
      else groups[2].items.push(item);
    }
    return groups.filter((g) => g.items.length > 0);
  }, [inbox]);

  async function handleQuickApprove(item: StudioInboxItem) {
    setBusyCard(`${item.project_id}:${item.card_id}`);
    try {
      const res = await fetch(
        `/v1/fleet/approvals/${encodeURIComponent(item.project_id)}/${encodeURIComponent(item.card_id)}`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ decision: "approve" }),
        },
      );
      if (res.ok) {
        setStatusNotice(`Approved "${item.title}" — agent resumed`);
        window.setTimeout(() => setStatusNotice(null), 3500);
        notifyStudioRefresh();
        await load();
      }
    } finally {
      setBusyCard(null);
    }
  }

  async function handleCreateTask(event: FormEvent) {
    event.preventDefault();
    const title = newTaskTitle.trim();
    if (!title) return;
    const cardId = slugifyId(title, `task-${Date.now().toString(36)}`);
    setNewTaskError(null);
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(newTaskProject)}/commands`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ action: "idea", org_id: "local", title, card_id: cardId }),
      });
      if (!res.ok) {
        const body = (await res.json().catch(() => ({}))) as { error?: string };
        setNewTaskError(body.error ?? `Failed to capture task (${res.status})`);
        return;
      }
      setNewTaskTitle("");
      setNewTaskOpen(false);
      setTab("backlog");
      setStatusNotice(`Captured "${title}" in ${newTaskProject}`);
      window.setTimeout(() => setStatusNotice(null), 3500);
      notifyStudioRefresh();
      await load();
    } catch (err) {
      setNewTaskError(err instanceof Error ? err.message : "Could not reach daemon");
    }
  }

  async function handleCreateProject(event: FormEvent) {
    event.preventDefault();
    const name = newProjectName.trim();
    if (!name) return;
    const id = slugifyId(name, "");
    if (!id) {
      setNewProjectError("Use letters or numbers in the project name.");
      return;
    }
    setNewProjectError(null);
    try {
      const res = await fetch("/v1/projects", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ id, name }),
      });
      const body = (await res.json().catch(() => ({}))) as { error?: string; id?: string };
      if (!res.ok) {
        setNewProjectError(body.error ?? `Create project failed (${res.status})`);
        return;
      }
      setNewProjectName("");
      setNewProjectOpen(false);
      setStatusNotice(`Created project "${name}"`);
      window.setTimeout(() => setStatusNotice(null), 3500);
      notifyStudioRefresh();
      await load();
    } catch (err) {
      setNewProjectError(err instanceof Error ? err.message : "Could not reach daemon");
    }
  }

  function openTask(task: StudioTaskItem) {
    setDrawer(taskToDrawerTarget(task));
  }

  return (
    <main className="calm-studio-page" data-surface="studio-home" data-ready={ready ? "yes" : "no"}>
      <StudioTopbar
        title="Home"
        project={currentProject}
        inboxCount={summary?.inbox_count ?? 0}
        onNewTask={() => setNewTaskOpen(true)}
        onNewProject={() => setNewProjectOpen(true)}
      />

      <div className="studio-scroll">
        <div className="studio-container">
          <section className="studio-hero">
            <div className="studio-hero-copy">
              <h2 className="studio-greeting">{timeGreeting()}</h2>
              <p className="studio-subtitle">
                {formattedToday()} · Here&apos;s what&apos;s happening across your projects and agents.
              </p>
            </div>
            <div className="studio-hero-actions">
              <button
                type="button"
                className="studio-btn"
                onClick={() => navigateSpa(`/roster?project=${encodeURIComponent(currentProject)}`)}
              >
                <ActionGlyph kind="agent" />
                <span>Hire agent</span>
              </button>
              <button
                type="button"
                className="studio-btn"
                data-home-new-project=""
                onClick={() => setNewProjectOpen(true)}
              >
                <ActionGlyph kind="project" />
                <span>New project</span>
              </button>
              <button
                type="button"
                className="studio-btn studio-btn-primary"
                data-home-new-task=""
                onClick={() => setNewTaskOpen(true)}
              >
                <ActionGlyph kind="plus" />
                <span>New task</span>
              </button>
            </div>
          </section>

          {statusNotice ? (
            <div className="studio-notice" data-studio-notice="">
              {statusNotice}
            </div>
          ) : null}

          {/* Unified 4-column hairline KPI strip */}
          <section className="studio-kpi-strip" aria-label="Workspace overview" data-studio-kpis="">
            <div className="studio-kpi-cell" data-kpi="projects">
              <span className="studio-kpi-label">
                <KpiGlyph kind="projects" />
                Active projects
              </span>
              <strong className="studio-kpi-value">{summary?.active_projects ?? 0}</strong>
              <span className="studio-kpi-sub">
                {(summary?.projects_needing_attention ?? 0) > 0
                  ? `${summary?.projects_needing_attention} need attention`
                  : "All healthy"}
              </span>
            </div>
            <div className="studio-kpi-cell" data-kpi="open-tasks">
              <span className="studio-kpi-label">
                <KpiGlyph kind="tasks" />
                Open tasks
              </span>
              <strong className="studio-kpi-value">{summary?.open_tasks ?? 0}</strong>
              <span className="studio-kpi-sub">
                {summary?.running_agents ?? 0} {(summary?.running_agents ?? 0) === 1 ? "agent" : "agents"} active
              </span>
            </div>
            <div className="studio-kpi-cell" data-kpi="completed">
              <span className="studio-kpi-label">
                <KpiGlyph kind="completed" />
                Completed
              </span>
              <strong className="studio-kpi-value">{summary?.completed_tasks ?? 0}</strong>
              <span className="studio-kpi-sub is-pass">merged &amp; shipped</span>
            </div>
            <button
              type="button"
              className="studio-kpi-cell studio-kpi-btn"
              data-kpi="needs-you"
              onClick={() => navigateSpa(`/inbox?project=${encodeURIComponent(currentProject)}`)}
            >
              <span className="studio-kpi-label">
                <KpiGlyph kind="needs" />
                Needs you
              </span>
              <strong
                className={`studio-kpi-value ${(summary?.needs_you ?? 0) > 0 ? "is-alert" : ""}`}
              >
                {summary?.needs_you ?? 0}
              </strong>
              <span className={`studio-kpi-sub ${(summary?.needs_you ?? 0) > 0 ? "is-alert" : ""}`}>
                {(summary?.needs_you ?? 0) > 0 ? "need attention" : "all clear"}
              </span>
            </button>
          </section>

          {/* Calm 2-column main grid */}
          <div className="studio-home-grid">
            <div className="studio-col-main">
              {/* My Tasks Card */}
              <section className="studio-card" data-home-tasks="">
                <header className="studio-card-head">
                  <h3>My tasks</h3>
                  <div className="studio-card-head-right">
                    <div className="studio-seg" role="tablist" aria-label="Task filter">
                      {(
                        [
                          ["active", "Active", counts.active],
                          ["needs_you", "Needs you", counts.needs],
                          ["backlog", "Backlog", counts.backlog],
                          ["completed", "Completed", counts.completed],
                        ] as const
                      ).map(([id, label, count]) => (
                        <button
                          key={id}
                          type="button"
                          role="tab"
                          aria-selected={tab === id}
                          className={tab === id ? "studio-seg-btn is-active" : "studio-seg-btn"}
                          data-home-task-tab={id}
                          onClick={() => setTab(id)}
                        >
                          {label} <span>{count}</span>
                        </button>
                      ))}
                    </div>
                    <button
                      type="button"
                      className="studio-card-link"
                      title="Open My Tasks"
                      onClick={() => navigateSpa(`/tasks?project=${encodeURIComponent(currentProject)}`)}
                    >
                      ↗
                    </button>
                  </div>
                </header>

                {filteredTasks.length === 0 ? (
                  <div className="studio-empty">
                    <p>No tasks in this view yet.</p>
                    <button
                      type="button"
                      className="studio-btn"
                      onClick={() => setNewTaskOpen(true)}
                    >
                      + Capture a task
                    </button>
                  </div>
                ) : (
                  <ul className="studio-task-list">
                    {filteredTasks.map((task) => {
                      const key = taskPinKey(task.project_id, task.card_id);
                      const isPinned = pinned.has(key);
                      const tone = projectTone(task.project_id);
                      return (
                        <li key={key} className="studio-task-row" data-home-task={task.card_id}>
                          <button
                            type="button"
                            className={isPinned ? "studio-pin-btn is-pinned" : "studio-pin-btn"}
                            aria-label={isPinned ? "Unpin task" : "Pin task"}
                            title={isPinned ? "Pinned" : "Pin task"}
                            onClick={(e) => {
                              e.stopPropagation();
                              setPinned(togglePinnedKey(key));
                            }}
                          >
                            <ActionGlyph kind={isPinned ? "star-filled" : "star"} />
                          </button>
                          <button
                            type="button"
                            className="studio-task-row-main"
                            onClick={() => openTask(task)}
                          >
                            <StatusRing lane={task.lane} blocked={task.blocked} />
                            <span className="studio-task-title">{task.title}</span>
                            <span className="studio-task-project">
                              <span className={`studio-proj-dot studio-proj-dot-${tone}`} aria-hidden="true" />
                              {task.project_name}
                            </span>
                            <PriorityBars
                              lane={task.lane}
                              blocked={task.blocked}
                              gateFailures={task.gate_failures}
                            />
                            <span className={`studio-task-when ${task.lane === "needs_you" ? "is-urgent" : ""}`}>
                              {task.lane === "needs_you"
                                ? "Needs you"
                                : formatRelativeTime(task.updated_ms || task.entered_ms)}
                            </span>
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </section>

              {/* Project Progress Card */}
              <section className="studio-card" data-home-projects="">
                <header className="studio-card-head">
                  <h3>Project progress</h3>
                  <button
                    type="button"
                    className="studio-card-link"
                    onClick={() => navigateSpa(`/fleet?project=${encodeURIComponent(currentProject)}`)}
                  >
                    All projects
                  </button>
                </header>
                <div className="studio-table-wrap">
                  <table className="studio-table">
                    <thead>
                      <tr>
                        <th>Project</th>
                        <th>Status</th>
                        <th>Progress</th>
                        <th>Cards</th>
                        <th>Agents</th>
                      </tr>
                    </thead>
                    <tbody>
                      {projects.map((proj) => {
                        const status = projectStatusMeta(proj.status);
                        const tone = projectTone(proj.id);
                        return (
                          <tr
                            key={proj.id}
                            className="studio-project-row"
                            data-home-project={proj.id}
                            onClick={() =>
                              navigateSpa(`/board?project=${encodeURIComponent(proj.id)}&view=overview`)
                            }
                          >
                            <td>
                              <div className="studio-proj-cell">
                                <span className={`studio-proj-tile studio-proj-tile-${tone}`} aria-hidden="true">
                                  <ProjectGlyph tone={tone} size={14} />
                                </span>
                                <strong className="studio-proj-name">{proj.name}</strong>
                              </div>
                            </td>
                            <td>
                              <span className={`studio-status-pill is-${status.tone}`}>
                                <span className="studio-status-dot" aria-hidden="true" />
                                {status.label}
                              </span>
                            </td>
                            <td>
                              <div className="studio-progress-cell">
                                <div className="studio-progress-track">
                                  <div
                                    className="studio-progress-fill"
                                    style={{ width: `${Math.max(0, Math.min(100, proj.progress_pct))}%` }}
                                  />
                                </div>
                                <span className="studio-progress-pct">{proj.progress_pct}%</span>
                              </div>
                            </td>
                            <td className="studio-cards-count">
                              {proj.active_cards} open · {proj.completed_cards} done
                            </td>
                            <td>
                              <div className="studio-avatar-stack">
                                {proj.agents.length === 0 ? (
                                  <span className="muted">—</span>
                                ) : (
                                  <>
                                    {proj.agents.slice(0, 3).map((agent) => (
                                      <span
                                        key={agent}
                                        className={`studio-avatar ${avatarColorClass(agent)}`}
                                        title={agent}
                                      >
                                        {initialsOf(agent)}
                                      </span>
                                    ))}
                                    {proj.agents.length > 3 ? (
                                      <span className="studio-avatar studio-avatar-more">
                                        +{proj.agents.length - 3}
                                      </span>
                                    ) : null}
                                  </>
                                )}
                              </div>
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              </section>
            </div>

            {/* Right Column: Needs Attention + Recent Activity */}
            <div className="studio-col-side">
              <section className="studio-card" data-home-attention="">
                <header className="studio-card-head">
                  <h3>Attention queue</h3>
                  <button
                    type="button"
                    className="studio-card-link"
                    onClick={() => navigateSpa(`/inbox?project=${encodeURIComponent(currentProject)}`)}
                  >
                    Inbox
                  </button>
                </header>
                {groupedAttention.length === 0 ? (
                  <div className="studio-empty studio-empty-compact">
                    <p>All clear — no approvals or reviews waiting.</p>
                  </div>
                ) : (
                  <div className="studio-attention-groups">
                    {groupedAttention.map((group) => (
                      <div key={group.id} className="studio-attention-group">
                        <p className="studio-attention-head">
                          {group.label} <span>{group.items.length}</span>
                        </p>
                        <ul>
                          {group.items.slice(0, 4).map((item) => {
                            const key = `${item.project_id}:${item.card_id}`;
                            const tone = projectTone(item.project_id);
                            return (
                              <li key={key} className="studio-attention-row" data-home-inbox={item.card_id}>
                                <button
                                  type="button"
                                  className="studio-attention-main"
                                  onClick={() =>
                                    setDrawer({
                                      project_id: item.project_id,
                                      project_name: item.project_name,
                                      card_id: item.card_id,
                                      title: item.title,
                                      lane: item.lane,
                                      agent_id: item.agent_id,
                                      branch: item.branch,
                                      needs_input: item.kind === "needs_you" ? item.reason : null,
                                      ci_passed: item.ci_passed,
                                      pr: item.pr,
                                      entered_ms: item.entered_ms,
                                    })
                                  }
                                >
                                  <span className={`studio-proj-dot studio-proj-dot-${tone}`} aria-hidden="true" />
                                  <span className="studio-attention-copy">
                                    <strong>{item.title}</strong>
                                    <span className="muted">{item.reason}</span>
                                  </span>
                                </button>
                                {item.kind === "needs_you" ? (
                                  <button
                                    type="button"
                                    className="studio-inline-approve"
                                    data-home-approve={item.card_id}
                                    disabled={busyCard === key}
                                    onClick={() => void handleQuickApprove(item)}
                                  >
                                    Approve
                                  </button>
                                ) : (
                                  <span
                                    className={`studio-avatar ${avatarColorClass(item.agent_id ?? item.project_name)}`}
                                    title={item.agent_id ?? item.project_name}
                                  >
                                    {initialsOf(item.agent_id ?? item.project_name)}
                                  </span>
                                )}
                              </li>
                            );
                          })}
                        </ul>
                      </div>
                    ))}
                  </div>
                )}
              </section>

              <section className="studio-card" data-home-activity="">
                <header className="studio-card-head">
                  <h3>Recent activity</h3>
                  <button
                    type="button"
                    className="studio-card-link"
                    onClick={() => navigateSpa(`/activity?project=${encodeURIComponent(currentProject)}`)}
                  >
                    View all
                  </button>
                </header>
                {activity.length === 0 ? (
                  <div className="studio-empty studio-empty-compact">
                    <p>Events will appear here as agents and operators work.</p>
                  </div>
                ) : (
                  <ul className="studio-activity-list">
                    {activity.slice(0, 6).map((ev) => (
                      <li key={`${ev.id}-${ev.seq}`} className="studio-activity-row" data-home-event={ev.id}>
                        <span
                          className={`studio-avatar ${avatarColorClass(ev.agent_id ?? ev.project_name)}`}
                        >
                          {initialsOf(ev.agent_id ?? ev.project_name)}
                        </span>
                        <button
                          type="button"
                          className="studio-activity-copy"
                          onClick={() =>
                            navigateSpa(
                              `/board/cards/${encodeURIComponent(ev.card_id)}?project=${encodeURIComponent(ev.project_id)}`,
                            )
                          }
                        >
                          <span>
                            <strong>{ev.agent_id ?? "operator"}</strong> {ev.summary} on{" "}
                            <strong>{ev.card_title}</strong> in {ev.project_name}
                          </span>
                          <time className="muted">{formatRelativeTime(ev.ts_ms)}</time>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </section>
            </div>
          </div>
        </div>
      </div>

      {/* Inline New Task Modal */}
      {newTaskOpen ? (
        <div
          className="studio-modal-backdrop"
          onClick={(e) => {
            if (e.target === e.currentTarget) setNewTaskOpen(false);
          }}
        >
          <form
            className="studio-modal"
            data-home-task-modal=""
            onSubmit={(e) => void handleCreateTask(e)}
          >
            <header className="studio-modal-head">
              <h3>New task</h3>
              <button type="button" className="studio-icon-btn" onClick={() => setNewTaskOpen(false)}>
                ×
              </button>
            </header>
            <label className="studio-field">
              <span>Project</span>
              <select
                value={newTaskProject}
                data-home-task-project=""
                onChange={(e) => setNewTaskProject(e.target.value)}
              >
                {projects.length === 0 ? (
                  <option value={currentProject}>{currentProject}</option>
                ) : (
                  projects.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                    </option>
                  ))
                )}
              </select>
            </label>
            <label className="studio-field">
              <span>Title</span>
              <input
                type="text"
                autoFocus
                data-home-task-input=""
                placeholder="Describe what an agent or you should build…"
                value={newTaskTitle}
                onChange={(e) => setNewTaskTitle(e.target.value)}
              />
            </label>
            {newTaskError ? <p className="studio-form-error">{newTaskError}</p> : null}
            <footer className="studio-modal-foot">
              <button type="button" className="studio-btn" onClick={() => setNewTaskOpen(false)}>
                Cancel
              </button>
              <button
                type="submit"
                className="studio-btn studio-btn-primary"
                data-home-task-submit=""
                disabled={!newTaskTitle.trim()}
              >
                Capture task
              </button>
            </footer>
          </form>
        </div>
      ) : null}

      {/* Inline New Project Modal */}
      {newProjectOpen ? (
        <div
          className="studio-modal-backdrop"
          onClick={(e) => {
            if (e.target === e.currentTarget) setNewProjectOpen(false);
          }}
        >
          <form
            className="studio-modal"
            data-home-project-modal=""
            onSubmit={(e) => void handleCreateProject(e)}
          >
            <header className="studio-modal-head">
              <h3>New project</h3>
              <button type="button" className="studio-icon-btn" onClick={() => setNewProjectOpen(false)}>
                ×
              </button>
            </header>
            <label className="studio-field">
              <span>Project name</span>
              <input
                type="text"
                autoFocus
                data-home-project-input=""
                placeholder="e.g. Website Redesign or API Gateway"
                value={newProjectName}
                onChange={(e) => setNewProjectName(e.target.value)}
              />
            </label>
            {newProjectError ? <p className="studio-form-error">{newProjectError}</p> : null}
            <footer className="studio-modal-foot">
              <button type="button" className="studio-btn" onClick={() => setNewProjectOpen(false)}>
                Cancel
              </button>
              <button
                type="submit"
                className="studio-btn studio-btn-primary"
                data-home-project-submit=""
                disabled={!newProjectName.trim()}
              >
                Create project
              </button>
            </footer>
          </form>
        </div>
      ) : null}

      <StudioTaskDrawer
        target={drawer}
        onClose={() => setDrawer(null)}
        onMutated={() => void load()}
      />
    </main>
  );
}
