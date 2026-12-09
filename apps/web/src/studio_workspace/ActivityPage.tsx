import { useCallback, useEffect, useMemo, useState } from "react";
import { navigateSpa } from "../chrome/Shell";
import { StudioTopbar } from "./StudioTopbar";
import {
  fetchStudioWorkspace,
  formatRelativeTime,
  initialsOf,
  projectTone,
  type StudioActivityItem,
  type StudioWorkspacePayload,
} from "./types";

type CategoryFilter = "all" | StudioActivityItem["category"];

export function ActivityPage({ search }: { search: string }) {
  const defaultProject = useMemo(
    () => new URLSearchParams(search).get("project") || "jarvis",
    [search],
  );
  const [data, setData] = useState<StudioWorkspacePayload | null>(null);
  const [ready, setReady] = useState(false);
  const [category, setCategory] = useState<CategoryFilter>("all");
  const [projectFilter, setProjectFilter] = useState<string>("all");
  const [query, setQuery] = useState("");

  const load = useCallback(async () => {
    const payload = await fetchStudioWorkspace({ limit: 120 });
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
  const activity = data?.activity ?? [];

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return activity.filter((item) => {
      if (category !== "all" && item.category !== category) return false;
      if (projectFilter !== "all" && item.project_id !== projectFilter) return false;
      if (q) {
        const hay = `${item.summary} ${item.card_title} ${item.card_id} ${item.project_name} ${item.agent_id ?? ""}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [activity, category, projectFilter, query]);

  return (
    <main className="calm-studio-page" data-surface="studio-activity" data-ready={ready ? "yes" : "no"}>
      <StudioTopbar
        title="Activity"
        project={defaultProject}
        inboxCount={data?.summary.inbox_count ?? 0}
      />

      <div className="studio-scroll">
        <div className="studio-container">
          <section className="studio-hero studio-hero-compact">
            <div className="studio-hero-copy">
              <h2 className="studio-greeting">Activity</h2>
              <p className="studio-subtitle">
                Append-only event log projected live across all projects, agents, gates, and merges.
              </p>
            </div>
            <div className="studio-seg" role="tablist" aria-label="Activity category filter">
              {(
                [
                  ["all", "All"],
                  ["agent", "Agents"],
                  ["lifecycle", "Lifecycle"],
                  ["review", "Review & QA"],
                  ["gate", "Gates"],
                  ["merge", "Merges"],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={category === id}
                  className={category === id ? "studio-seg-btn is-active" : "studio-seg-btn"}
                  data-activity-filter={id}
                  onClick={() => setCategory(id)}
                >
                  {label}
                </button>
              ))}
            </div>
          </section>

          <section className="studio-toolbar">
            <div className="studio-filter-controls">
              <input
                type="search"
                className="studio-filter-input"
                placeholder="Search events, cards, or agents…"
                value={query}
                data-activity-search=""
                onChange={(e) => setQuery(e.target.value)}
              />
              <select
                aria-label="Filter by project"
                className="studio-filter-select"
                value={projectFilter}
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
            <span className="muted mono">{filtered.length} events</span>
          </section>

          <section className="studio-card" data-activity-feed="">
            {filtered.length === 0 ? (
              <div className="studio-empty">
                <p>No matching events recorded yet.</p>
              </div>
            ) : (
              <ul className="studio-activity-feed">
                {filtered.map((ev) => {
                  const tone = projectTone(ev.project_id);
                  return (
                    <li key={`${ev.id}-${ev.seq}`} className="studio-activity-feed-row" data-activity-item={ev.id}>
                      <span className={`studio-avatar studio-avatar-tone-${ev.tone}`}>
                        {initialsOf(ev.agent_id ?? ev.project_name)}
                      </span>
                      <button
                        type="button"
                        className="studio-activity-feed-main"
                        onClick={() =>
                          navigateSpa(
                            `/board/cards/${encodeURIComponent(ev.card_id)}?project=${encodeURIComponent(ev.project_id)}`,
                          )
                        }
                      >
                        <div className="studio-activity-line">
                          <strong>{ev.agent_id ?? "operator"}</strong> {ev.summary} on{" "}
                          <strong>{ev.card_title}</strong>
                        </div>
                        <div className="studio-activity-meta">
                          <span className="studio-task-project">
                            <span className={`studio-proj-dot studio-proj-dot-${tone}`} aria-hidden="true" />
                            {ev.project_name}
                          </span>
                          <span className="mono muted">#{ev.seq}</span>
                          <span className={`studio-status-pill is-${ev.tone}`}>{ev.category}</span>
                        </div>
                      </button>
                      <time className="studio-task-when mono">{formatRelativeTime(ev.ts_ms)}</time>
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
        </div>
      </div>
    </main>
  );
}
