import { useCallback, useEffect, useMemo, useState } from "react";
import { navigateSpa } from "../chrome/Shell";
import { StudioTaskDrawer, type DrawerTarget } from "./StudioTaskDrawer";
import { StudioTopbar } from "./StudioTopbar";
import {
  fetchStudioWorkspace,
  formatRelativeTime,
  initialsOf,
  notifyStudioRefresh,
  projectTone,
  type StudioInboxItem,
  type StudioWorkspacePayload,
} from "./types";

type InboxFilter = "all" | "needs_you" | "ready_to_merge" | "review_qa" | "attention";

export function InboxPage({ search }: { search: string }) {
  const currentProject = useMemo(
    () => new URLSearchParams(search).get("project") || "jarvis",
    [search],
  );
  const [data, setData] = useState<StudioWorkspacePayload | null>(null);
  const [ready, setReady] = useState(false);
  const [filter, setFilter] = useState<InboxFilter>("all");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [drawer, setDrawer] = useState<DrawerTarget | null>(null);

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

  const items = data?.inbox ?? [];
  const filtered = useMemo(() => {
    if (filter === "all") return items;
    return items.filter((item) => item.kind === filter);
  }, [items, filter]);

  const counts = useMemo(() => {
    const map = { all: items.length, needs_you: 0, ready_to_merge: 0, review_qa: 0, attention: 0 };
    for (const item of items) {
      map[item.kind] += 1;
    }
    return map;
  }, [items]);

  async function resolveApproval(item: StudioInboxItem, decision: "approve" | "reject") {
    const key = `${item.project_id}:${item.card_id}`;
    setBusyKey(key);
    try {
      const res = await fetch(
        `/v1/fleet/approvals/${encodeURIComponent(item.project_id)}/${encodeURIComponent(item.card_id)}`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ decision }),
        },
      );
      if (res.ok) {
        setNotice(
          decision === "approve"
            ? `Approved "${item.title}" — agent resumed`
            : `Dropped "${item.title}"`,
        );
        window.setTimeout(() => setNotice(null), 3500);
        notifyStudioRefresh();
        await load();
      }
    } finally {
      setBusyKey(null);
    }
  }

  return (
    <main className="calm-studio-page" data-surface="studio-inbox" data-ready={ready ? "yes" : "no"}>
      <StudioTopbar
        title="Inbox"
        project={currentProject}
        inboxCount={items.length}
      />

      <div className="studio-scroll">
        <div className="studio-container">
          <section className="studio-hero studio-hero-compact">
            <div className="studio-hero-copy">
              <h2 className="studio-greeting">Inbox</h2>
              <p className="studio-subtitle">
                Approvals, permission prompts, merge decisions, and review handoffs across every project.
              </p>
            </div>
            <div className="studio-seg" role="tablist" aria-label="Inbox filter">
              {(
                [
                  ["all", "All", counts.all],
                  ["needs_you", "Needs you", counts.needs_you],
                  ["ready_to_merge", "Ready to merge", counts.ready_to_merge],
                  ["review_qa", "Review & QA", counts.review_qa],
                  ["attention", "Blocked", counts.attention],
                ] as const
              ).map(([id, label, count]) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={filter === id}
                  className={filter === id ? "studio-seg-btn is-active" : "studio-seg-btn"}
                  data-inbox-filter={id}
                  onClick={() => setFilter(id)}
                >
                  {label} <span>{count}</span>
                </button>
              ))}
            </div>
          </section>

          {notice ? (
            <div className="studio-notice" data-inbox-notice="">
              {notice}
            </div>
          ) : null}

          <section className="studio-card" data-inbox-list="">
            {filtered.length === 0 ? (
              <div className="studio-empty">
                <p>Inbox zero — nothing waiting on your decision right now.</p>
                <button
                  type="button"
                  className="studio-btn"
                  onClick={() => navigateSpa(`/overview?project=${encodeURIComponent(currentProject)}`)}
                >
                  Back to Home
                </button>
              </div>
            ) : (
              <ul className="studio-inbox-rows">
                {filtered.map((item) => {
                  const key = `${item.project_id}:${item.card_id}`;
                  const tone = projectTone(item.project_id);
                  const badgeLabel =
                    item.kind === "needs_you"
                      ? "Needs input"
                      : item.kind === "ready_to_merge"
                        ? "Ready to merge"
                        : item.kind === "attention"
                          ? "Attention"
                          : "Review / QA";
                  const badgeTone =
                    item.kind === "needs_you"
                      ? "wait"
                      : item.kind === "ready_to_merge"
                        ? "pass"
                        : item.kind === "attention"
                          ? "fail"
                          : "accent";
                  return (
                    <li key={key} className="studio-inbox-row" data-inbox-item={item.card_id}>
                      <span className={`studio-avatar studio-avatar-tone-${badgeTone}`}>
                        {initialsOf(item.agent_id ?? item.project_name)}
                      </span>
                      <button
                        type="button"
                        className="studio-inbox-main"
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
                        <div className="studio-inbox-top">
                          <span className={`studio-status-pill is-${badgeTone}`}>{badgeLabel}</span>
                          <strong>{item.title}</strong>
                          <span className="studio-task-project">
                            <span className={`studio-proj-dot studio-proj-dot-${tone}`} aria-hidden="true" />
                            {item.project_name}
                          </span>
                        </div>
                        <p className="studio-inbox-reason">
                          {item.reason}
                          {item.branch ? <span className="mono"> · {item.branch}</span> : null}
                          <span className="muted"> · {formatRelativeTime(item.entered_ms)}</span>
                        </p>
                      </button>
                      <div className="studio-inbox-actions">
                        {item.kind === "needs_you" ? (
                          <>
                            <button
                              type="button"
                              className="studio-btn studio-btn-pass"
                              data-inbox-approve={item.card_id}
                              disabled={busyKey === key}
                              onClick={() => void resolveApproval(item, "approve")}
                            >
                              Approve &amp; Resume
                            </button>
                            <button
                              type="button"
                              className="studio-btn"
                              disabled={busyKey === key}
                              onClick={() => void resolveApproval(item, "reject")}
                            >
                              Drop
                            </button>
                          </>
                        ) : (
                          <button
                            type="button"
                            className="studio-btn"
                            onClick={() =>
                              navigateSpa(
                                `/board/cards/${encodeURIComponent(item.card_id)}?project=${encodeURIComponent(item.project_id)}`,
                              )
                            }
                          >
                            Inspect
                          </button>
                        )}
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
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
