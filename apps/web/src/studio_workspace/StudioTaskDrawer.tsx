import { useEffect, useState } from "react";
import { navigateSpa } from "../chrome/Shell";
import { familyLabel, LANE_LABEL } from "../board/format";
import {
  formatRelativeTime,
  notifyStudioRefresh,
  projectTone,
  type StudioTaskItem,
} from "./types";

interface InspectorEvent {
  id: string;
  ts_ms: number;
  seq: number;
  kind: Record<string, unknown> & { type: string };
}

interface InspectorSnapshot {
  card_id: string;
  terminal_id: string | null;
  workspace: { path: string; branch: string; base_commit: string } | null;
  events: InspectorEvent[];
}

export interface DrawerTarget {
  project_id: string;
  project_name: string;
  card_id: string;
  title: string;
  lane: string;
  agent_id: string | null;
  author_family?: string | { other: string } | null;
  branch: string | null;
  needs_input?: string | null;
  blocked?: string | null;
  ci_passed?: boolean | null;
  pr?: string | null;
  entered_ms?: number;
}

export function taskToDrawerTarget(task: StudioTaskItem): DrawerTarget {
  return {
    project_id: task.project_id,
    project_name: task.project_name,
    card_id: task.card_id,
    title: task.title,
    lane: task.lane,
    agent_id: task.agent_id,
    author_family: task.author_family,
    branch: task.branch,
    needs_input: task.needs_input,
    blocked: task.blocked,
    ci_passed: task.ci_passed,
    pr: task.pr,
    entered_ms: task.entered_ms,
  };
}

export function StudioTaskDrawer({
  target,
  onClose,
  onMutated,
}: {
  target: DrawerTarget | null;
  onClose: () => void;
  onMutated: () => void;
}) {
  const [snapshot, setSnapshot] = useState<InspectorSnapshot | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<string | null>(null);

  useEffect(() => {
    if (!target) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [target, onClose]);

  useEffect(() => {
    if (!target) {
      setSnapshot(null);
      setFeedback(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setFeedback(null);
    void fetch(
      `/v1/cards/${encodeURIComponent(target.card_id)}/inspector?project_id=${encodeURIComponent(target.project_id)}`,
      { cache: "no-store" },
    )
      .then(async (res) => {
        if (!res.ok || cancelled) return;
        const body = (await res.json()) as InspectorSnapshot;
        if (!cancelled) setSnapshot(body);
      })
      .catch(() => {
        // Inspector snapshot is optional enrichment.
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [target]);

  if (!target) return null;

  async function resolveNeedsYou(decision: "approve" | "reject") {
    if (!target || busy) return;
    setBusy(true);
    setFeedback(null);
    try {
      const res = await fetch(
        `/v1/fleet/approvals/${encodeURIComponent(target.project_id)}/${encodeURIComponent(target.card_id)}`,
        {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ decision }),
        },
      );
      if (!res.ok) {
        const err = (await res.json().catch(() => ({}))) as { error?: string };
        setFeedback(err.error ?? `Action failed (${res.status})`);
        return;
      }
      setFeedback(decision === "approve" ? "Approved — agent resumed" : "Card dropped");
      notifyStudioRefresh();
      onMutated();
    } catch (err) {
      setFeedback(err instanceof Error ? err.message : "Could not reach daemon");
    } finally {
      setBusy(false);
    }
  }

  async function markReady() {
    if (!target || busy) return;
    setBusy(true);
    setFeedback(null);
    try {
      const res = await fetch(`/v1/projects/${encodeURIComponent(target.project_id)}/commands`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ action: "ready", org_id: "local", card_id: target.card_id }),
      });
      if (!res.ok) {
        const err = (await res.json().catch(() => ({}))) as { error?: string };
        setFeedback(err.error ?? `Could not mark ready (${res.status})`);
        return;
      }
      setFeedback("Marked ready for agent dispatch");
      notifyStudioRefresh();
      onMutated();
    } finally {
      setBusy(false);
    }
  }

  const tone = projectTone(target.project_id);
  const laneLabel = LANE_LABEL[target.lane] ?? target.lane;
  const family = target.author_family ? familyLabel(target.author_family) : null;

  return (
    <div
      className="studio-drawer-backdrop"
      data-studio-drawer-backdrop=""
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <aside
        className="studio-drawer"
        role="dialog"
        aria-label={`Task details: ${target.title}`}
        data-studio-drawer={target.card_id}
      >
        <header className="studio-drawer-head">
          <div className="studio-drawer-crumbs">
            <span className={`studio-proj-dot studio-proj-dot-${tone}`} aria-hidden="true" />
            <span>{target.project_name}</span>
            <span className="muted">/</span>
            <span className="mono muted">{target.card_id}</span>
          </div>
          <button
            type="button"
            className="studio-icon-btn"
            data-studio-drawer-close=""
            aria-label="Close drawer"
            onClick={onClose}
          >
            ×
          </button>
        </header>

        <div className="studio-drawer-body">
          <h2 className="studio-drawer-title">{target.title}</h2>

          <dl className="studio-drawer-meta">
            <div>
              <dt>Status</dt>
              <dd>
                <span className={`studio-lane-pill studio-lane-${target.lane}`}>{laneLabel}</span>
              </dd>
            </div>
            <div>
              <dt>Agent</dt>
              <dd className="mono">
                {target.agent_id ?? "Unassigned"}
                {family && family !== "—" ? ` · ${family}` : ""}
              </dd>
            </div>
            <div>
              <dt>Branch</dt>
              <dd className="mono">{target.branch ?? snapshot?.workspace?.branch ?? "—"}</dd>
            </div>
            {target.pr ? (
              <div>
                <dt>Pull request</dt>
                <dd className="mono">{target.pr}</dd>
              </div>
            ) : null}
          </dl>

          {target.lane === "needs_you" ? (
            <div className="studio-drawer-callout is-wait" data-studio-drawer-needs="">
              <p className="studio-callout-eyebrow">Waiting on your input</p>
              <p className="studio-callout-text">
                {target.needs_input || "An agent requested approval before continuing."}
              </p>
              <div className="studio-callout-actions">
                <button
                  type="button"
                  className="studio-btn studio-btn-pass"
                  data-studio-drawer-approve=""
                  disabled={busy}
                  onClick={() => void resolveNeedsYou("approve")}
                >
                  Approve &amp; Resume
                </button>
                <button
                  type="button"
                  className="studio-btn studio-btn-fail"
                  disabled={busy}
                  onClick={() => void resolveNeedsYou("reject")}
                >
                  Drop card
                </button>
              </div>
            </div>
          ) : null}

          {target.lane === "specced" ? (
            <div className="studio-drawer-callout">
              <p className="studio-callout-text">Spec is approved. Move to Ready to let an agent start.</p>
              <button type="button" className="btn-accent" disabled={busy} onClick={() => void markReady()}>
                Mark Ready
              </button>
            </div>
          ) : null}

          {target.blocked ? (
            <div className="studio-drawer-callout is-fail">
              <p className="studio-callout-eyebrow">Blocked</p>
              <p className="studio-callout-text">{target.blocked}</p>
            </div>
          ) : null}

          {feedback ? (
            <p className="studio-drawer-feedback" data-studio-drawer-feedback="">
              {feedback}
            </p>
          ) : null}

          <section className="studio-drawer-section">
            <h3>Event timeline</h3>
            {loading ? (
              <p className="muted">Loading event history…</p>
            ) : !snapshot || snapshot.events.length === 0 ? (
              <p className="muted">No stored events yet for this card.</p>
            ) : (
              <ol className="studio-drawer-events">
                {[...snapshot.events].reverse().slice(0, 12).map((ev) => (
                  <li key={ev.id}>
                    <span className="studio-ev-dot" aria-hidden="true" />
                    <div className="studio-ev-copy">
                      <strong>{ev.kind.type.replace(/_/g, " ")}</strong>
                      <span className="muted mono">{formatRelativeTime(ev.ts_ms)}</span>
                    </div>
                  </li>
                ))}
              </ol>
            )}
          </section>
        </div>

        <footer className="studio-drawer-foot">
          <button
            type="button"
            className="btn-accent"
            onClick={() => {
              onClose();
              navigateSpa(
                `/board/cards/${encodeURIComponent(target.card_id)}?project=${encodeURIComponent(target.project_id)}`,
              );
            }}
          >
            Open on Board
          </button>
          <button
            type="button"
            onClick={() => {
              onClose();
              navigateSpa(`/code?project=${encodeURIComponent(target.project_id)}`);
            }}
          >
            Open in Code IDE
          </button>
        </footer>
      </aside>
    </div>
  );
}
