import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import { LANE_LABEL } from "../board/format";
import { StudioTaskDrawer, taskToDrawerTarget, type DrawerTarget } from "./StudioTaskDrawer";
import { StudioTopbar } from "./StudioTopbar";
import { ActionGlyph } from "./StudioIcons";
import {
  fetchStudioWorkspace,
  formatRelativeTime,
  notifyStudioRefresh,
  projectTone,
  readPinnedKeys,
  slugifyId,
  taskPinKey,
  taskPriorityBars,
  togglePinnedKey,
  type StudioTaskItem,
  type StudioWorkspacePayload,
} from "./types";

type TasksTab = "all" | "pinned" | "needs_you" | "active" | "backlog" | "completed";

const BACKLOG_LANES = new Set(["ideas", "specced", "ready"]);
const ACTIVE_LANES = new Set(["working", "needs_you", "review", "qa", "ready_to_merge"]);
const COMPLETED_LANES = new Set(["merged", "shipped", "learned"]);

export function TasksPage({ search }: { search: string }) {
  const params = useMemo(() => new URLSearchParams(search), [search]);
  const defaultProject = params.get("project") || "jarvis";

  const [data, setData] = useState<StudioWorkspacePayload | null>(null);
  const [ready, setReady] = useState(false);
  const [tab, setTab] = useState<TasksTab>("all");
  const [projectFilter, setProjectFilter] = useState<string>("all");
  const [query, setQuery] = useState("");
  const [pinned, setPinned] = useState<Set<string>>(() => readPinnedKeys());
  const [collapsed, setCollapsed] = useState<Set<string>>(() => new Set());
  const [drawer, setDrawer] = useState<DrawerTarget | null>(null);

  // Quick-add bar
  const [quickTitle, setQuickTitle] = useState("");
  const [quickProject, setQuickProject] = useState(defaultProject);
  const [quickBusy, setQuickBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);

  const load = useCallback(async () => {
    const payload = await fetchStudioWorkspace({ limit: 20 });
    if (payload) setData(payload);
    setReady(true);
  }, []);

  useEffect(() => {
    void load();
    const onRefresh = () => void load();
    window.addEventListener("jarvis-studio-refresh", onRefresh);
    return () => window.removeEventListener("jarvis-studio-refresh", onRefresh);
  }, [load]);

  const projects = data?.projects ?? [];
  const tasks = data?.tasks ?? [];

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return tasks.filter((task) => {
      if (projectFilter !== "all" && task.project_id !== projectFilter) return false;
      const key = taskPinKey(task.project_id, task.card_id);
      if (tab === "pinned" && !pinned.has(key)) return false;
      if (tab === "needs_you" && task.lane !== "needs_you") return false;
      if (tab === "active" && !ACTIVE_LANES.has(task.lane)) return false;
      if (tab === "backlog" && !BACKLOG_LANES.has(task.lane)) return false;
      if (tab === "completed" && !COMPLETED_LANES.has(task.lane)) return false;
      if (q) {
        const hay = `${task.title} ${task.card_id} ${task.project_name} ${task.agent_id ?? ""} ${task.branch ?? ""}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [tasks, projectFilter, tab, pinned, query]);

  const groups = useMemo(() => {
    const byLane = new Map<string, StudioTaskItem[]>();
    for (const task of filtered) {
      const list = byLane.get(task.lane) ?? [];
      list.push(task);
      byLane.set(task.lane, list);
    }
    return [...byLane.entries()].map(([lane, items]) => ({
      lane,
      label: LANE_LABEL[lane] ?? lane,
      items,
    }));
  }, [filtered]);

  async function handleQuickAdd(event: FormEvent) {
    event.preventDefault();
    const title = quickTitle.trim();
    if (!title || quickBusy) return;
    setQuickBusy(true);
    const cardId = slugifyId(title, `task-${Date.now().toString(36)}`);
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(quickProject)}/commands`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ action: "idea", org_id: "local", title, card_id: cardId }),
      });
      if (res.ok) {
        setQuickTitle("");
        setNotice(`Added "${title}" to ${quickProject}`);
        window.setTimeout(() => setNotice(null), 3200);
        notifyStudioRefresh();
        await load();
      }
    } finally {
      setQuickBusy(false);
    }
  }

  function toggleGroup(lane: string) {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(lane)) next.delete(lane);
      else next.add(lane);
      return next;
    });
  }

  return (
    <main className="calm-studio-page" data-surface="studio-tasks" data-ready={ready ? "yes" : "no"}>
      <StudioTopbar
        title="My Tasks"
        project={defaultProject}
        inboxCount={data?.summary.inbox_count ?? 0}
      />

      <div className="studio-scroll">
        <div className="studio-container">
          <section className="studio-hero studio-hero-compact">
            <div className="studio-hero-copy">
              <h2 className="studio-greeting">My tasks</h2>
              <p className="studio-subtitle">
                Every card across your workspace, organized by stage with quick capture and pinning.
              </p>
            </div>
            <div className="studio-seg" role="tablist" aria-label="Task status filter">
              {(
                [
                  ["all", "All"],
                  ["pinned", "Pinned"],
                  ["needs_you", "Needs you"],
                  ["active", "Active"],
                  ["backlog", "Backlog"],
                  ["completed", "Completed"],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={tab === id}
                  className={tab === id ? "studio-seg-btn is-active" : "studio-seg-btn"}
                  data-tasks-tab={id}
                  onClick={() => setTab(id)}
                >
                  {label}
                </button>
              ))}
            </div>
          </section>

          {/* Inline quick capture + filter toolbar */}
          <section className="studio-toolbar" data-tasks-toolbar="">
            <form className="studio-quick-add" onSubmit={(e) => void handleQuickAdd(e)}>
              <select
                aria-label="Target project"
                value={quickProject}
                data-tasks-quick-project=""
                onChange={(e) => setQuickProject(e.target.value)}
              >
                {projects.length === 0 ? (
                  <option value={defaultProject}>{defaultProject}</option>
                ) : (
                  projects.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                    </option>
                  ))
                )}
              </select>
              <input
                type="text"
                data-tasks-quick-input=""
                placeholder="+ Add a new task to capture as an idea…"
                value={quickTitle}
                onChange={(e) => setQuickTitle(e.target.value)}
              />
              <button
                type="submit"
                className="studio-btn studio-btn-primary"
                data-tasks-quick-submit=""
                disabled={quickBusy || !quickTitle.trim()}
              >
                Add task
              </button>
            </form>

            <div className="studio-filter-controls">
              <input
                type="search"
                className="studio-filter-input"
                placeholder="Filter tasks…"
                value={query}
                data-tasks-search=""
                onChange={(e) => setQuery(e.target.value)}
              />
              <select
                aria-label="Filter by project"
                className="studio-filter-select"
                value={projectFilter}
                data-tasks-project-filter=""
                onChange={(e) => setProjectFilter(e.target.value)}
              >
                <option value="all">All projects</option>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
            </div>
          </section>

          {notice ? (
            <div className="studio-notice" data-tasks-notice="">
              {notice}
            </div>
          ) : null}

          {groups.length === 0 ? (
            <section className="studio-card">
              <div className="studio-empty">
                <p>No tasks match the current filter.</p>
              </div>
            </section>
          ) : (
            <div className="studio-task-groups" data-tasks-groups="">
              {groups.map((group) => {
                const isClosed = collapsed.has(group.lane);
                return (
                  <section key={group.lane} className="studio-card studio-group-card" data-tasks-group={group.lane}>
                    <button
                      type="button"
                      className="studio-group-toggle"
                      aria-expanded={!isClosed}
                      onClick={() => toggleGroup(group.lane)}
                    >
                      <span className={`studio-chevron ${isClosed ? "" : "is-open"}`} aria-hidden="true">
                        ▸
                      </span>
                      <span className={`fleet-dot fleet-dot-${group.lane}`} aria-hidden="true" />
                      <strong>{group.label}</strong>
                      <span className="studio-group-count">{group.items.length}</span>
                    </button>
                    {!isClosed ? (
                      <ul className="studio-task-list">
                        {group.items.map((task) => {
                          const key = taskPinKey(task.project_id, task.card_id);
                          const isPinned = pinned.has(key);
                          const tone = projectTone(task.project_id);
                          const bars = taskPriorityBars(task.lane, task.blocked, task.gate_failures);
                          return (
                            <li key={key} className="studio-task-row" data-task-row={task.card_id}>
                              <button
                                type="button"
                                className={isPinned ? "studio-pin-btn is-pinned" : "studio-pin-btn"}
                                data-task-pin={task.card_id}
                                aria-label={isPinned ? "Unpin task" : "Pin task"}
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
                                onClick={() => setDrawer(taskToDrawerTarget(task))}
                              >
                                <span className={`fleet-dot fleet-dot-${task.lane}`} aria-hidden="true" />
                                <span className="studio-task-title">{task.title}</span>
                                <span className="studio-task-id mono muted">{task.card_id}</span>
                                <span className="studio-task-project">
                                  <span className={`studio-proj-dot studio-proj-dot-${tone}`} aria-hidden="true" />
                                  {task.project_name}
                                </span>
                                {task.agent_id ? (
                                  <span className="studio-agent-chip mono">{task.agent_id}</span>
                                ) : null}
                                <span className="studio-bars" title={bars.label}>
                                  <span className={bars.level >= 1 ? "is-on" : ""} />
                                  <span className={bars.level >= 2 ? "is-on" : ""} />
                                  <span className={bars.level >= 3 ? "is-on" : ""} />
                                </span>
                                <span className="studio-task-when">
                                  {formatRelativeTime(task.updated_ms || task.entered_ms)}
                                </span>
                              </button>
                            </li>
                          );
                        })}
                      </ul>
                    ) : null}
                  </section>
                );
              })}
            </div>
          )}
        </div>
      </div>

      <StudioTaskDrawer
        target={drawer}
        onClose={() => setDrawer(null)}
        onMutated={() => void load()}
      />
    </main>
  );
}
