import { useEffect, useMemo, useState } from "react";
import { navigateSpa } from "../chrome/Shell";
import type { GitSummary, TreeEntry, WorkspaceEntry } from "../code/types";
import {
  initialsOf,
  projectStatusMeta,
  projectTone,
} from "../studio_workspace/types";
import { ActionGlyph, avatarColorClass, KpiGlyph, ProjectGlyph } from "../studio_workspace/StudioIcons";
import { cardTone, fleetRoster, laneCount } from "./fleet";
import { familyLabel, formatUiMs, inLaneUiMs, intelOf, LANE_LABEL } from "./format";
import type { BoardResponse, Card } from "./types";

export interface FilteredCardRow {
  lane: string;
  card: Card;
}

const COMPLETED_LANES = new Set(["merged", "shipped", "learned"]);
const TIMELINE_STAGES = [
  "ideas",
  "specced",
  "ready",
  "working",
  "needs_you",
  "review",
  "qa",
  "ready_to_merge",
  "merged",
  "shipped",
] as const;

function filterCards(
  board: BoardResponse,
  predicate: (lane: string, card: Card) => boolean,
): FilteredCardRow[] {
  const rows: FilteredCardRow[] = [];
  for (const col of board.lanes) {
    for (const card of col.cards) {
      if (predicate(col.lane, card)) {
        rows.push({ lane: col.lane, card });
      }
    }
  }
  return rows;
}

// ============================================================================
// 1. Project Overview View
// ============================================================================

export function ProjectOverviewView({
  project,
  board,
  agents,
  nowMs,
  onOpenCard,
  onNewIdea,
  onSwitchView,
}: {
  project: string;
  board: BoardResponse;
  agents: Array<{ id: string; family: string }>;
  nowMs: number;
  onOpenCard: (cardId: string) => void;
  onNewIdea: () => void;
  onSwitchView: (mode: "board" | "list" | "table" | "timeline" | "files") => void;
}) {
  const [vmSummary, setVmSummary] = useState<string>("checking…");
  const [boxVersion, setBoxVersion] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    void Promise.all([
      fetch(`/v1/projects/${encodeURIComponent(project)}/vm`, { cache: "no-store" })
        .then((r) => (r.ok ? r.json() : null))
        .catch(() => null),
      fetch("/v1/box/status", { cache: "no-store" })
        .then((r) => (r.ok ? r.json() : null))
        .catch(() => null),
    ]).then(([vmBody, boxBody]) => {
      if (cancelled) return;
      const vm = vmBody as { vm?: { status?: string; backend?: string } } | null;
      if (vm?.vm?.status) {
        setVmSummary(`${vm.vm.status}${vm.vm.backend ? ` (${vm.vm.backend})` : ""}`);
      } else {
        setVmSummary("ready to boot");
      }
      const box = boxBody as { available?: boolean; version?: string } | null;
      if (box?.available) {
        setBoxVersion(box.version ?? "installed");
      } else {
        setBoxVersion(null);
      }
    });
    return () => {
      cancelled = true;
    };
  }, [project]);

  const allCards = board.lanes.flatMap((col) => col.cards.map((card) => ({ lane: col.lane, card })));
  const droppedCount = laneCount(board, "dropped");
  const completedCount =
    laneCount(board, "merged") + laneCount(board, "shipped") + laneCount(board, "learned");
  const effectiveTotal = Math.max(0, allCards.length - droppedCount);
  const progressPct = effectiveTotal === 0 ? 0 : Math.round((completedCount / effectiveTotal) * 100);
  const needsCount = laneCount(board, "needs_you");
  const workingCount = laneCount(board, "working");
  const reviewQaCount = laneCount(board, "review") + laneCount(board, "qa");
  const readyToMerge = laneCount(board, "ready_to_merge");
  const activeCount = Math.max(0, effectiveTotal - completedCount);

  const statusKey =
    needsCount > 0
      ? "needs_attention"
      : readyToMerge > 0
        ? "ready_to_ship"
        : workingCount > 0 || reviewQaCount > 0
          ? "in_progress"
          : activeCount > 0
            ? "planning"
            : "idle";
  const status = projectStatusMeta(statusKey);
  const tone = projectTone(project);
  const roster = fleetRoster(board, agents);

  const attentionCards = allCards
    .filter(({ lane, card }) => lane === "needs_you" || lane === "ready_to_merge" || Boolean(card.blocked))
    .slice(0, 6);

  return (
    <div className="proj-view-scroll" data-project-view="overview">
      <div className="proj-view-container">
        <header className="proj-ov-hero">
          <div className="proj-ov-ident">
            <span className={`studio-proj-tile studio-proj-tile-lg studio-proj-tile-${tone}`}>
              <ProjectGlyph tone={tone} size={18} />
            </span>
            <div>
              <div className="proj-ov-title-row">
                <h2>{project}</h2>
                <span className={`studio-status-pill is-${status.tone}`}>
                  <span className="studio-status-dot" aria-hidden="true" />
                  {status.label}
                </span>
              </div>
              <p className="muted">
                Event-sourced workspace overview · Project VM: <span className="mono">{vmSummary}</span>
                {boxVersion ? (
                  <>
                    {" "}
                    · Strands Box: <span className="mono">{boxVersion}</span>
                  </>
                ) : null}
              </p>
            </div>
          </div>
          <div className="proj-ov-actions">
            <button
              type="button"
              className="studio-btn"
              onClick={() => navigateSpa(`/code?project=${encodeURIComponent(project)}`)}
            >
              <ActionGlyph kind="code" />
              <span>Code IDE</span>
            </button>
            <button
              type="button"
              className="studio-btn"
              onClick={() => navigateSpa(`/threads?project=${encodeURIComponent(project)}`)}
            >
              <ActionGlyph kind="threads" />
              <span>Threads</span>
            </button>
            <button type="button" className="studio-btn studio-btn-primary" onClick={onNewIdea}>
              <ActionGlyph kind="plus" />
              <span>New idea</span>
            </button>
          </div>
        </header>

        <section className="studio-kpi-strip" aria-label="Project summary">
          <div className="studio-kpi-cell">
            <span className="studio-kpi-label">
              <KpiGlyph kind="progress" />
              Progress
            </span>
            <strong className="studio-kpi-value">{progressPct}%</strong>
            <div className="studio-progress-track">
              <div className="studio-progress-fill" style={{ width: `${progressPct}%` }} />
            </div>
          </div>
          <div className="studio-kpi-cell">
            <span className="studio-kpi-label">
              <KpiGlyph kind="tasks" />
              Open cards
            </span>
            <strong className="studio-kpi-value">{activeCount}</strong>
            <span className="studio-kpi-sub">{workingCount} working · {reviewQaCount} review/QA</span>
          </div>
          <div className="studio-kpi-cell">
            <span className="studio-kpi-label">
              <KpiGlyph kind="needs" />
              Needs you
            </span>
            <strong className={`studio-kpi-value ${needsCount > 0 ? "is-alert" : ""}`}>
              {needsCount}
            </strong>
            <span className={`studio-kpi-sub ${needsCount > 0 ? "is-alert" : ""}`}>
              {needsCount > 0 ? "awaiting decision" : "all clear"}
            </span>
          </div>
          <div className="studio-kpi-cell">
            <span className="studio-kpi-label">
              <KpiGlyph kind="completed" />
              Shipped
            </span>
            <strong className="studio-kpi-value">{completedCount}</strong>
            <span className="studio-kpi-sub is-pass">{readyToMerge} ready to merge</span>
          </div>
        </section>

        <div className="studio-home-grid">
          <div className="studio-col-main">
            <section className="studio-card">
              <header className="studio-card-head">
                <h3>Stage breakdown</h3>
                <button
                  type="button"
                  className="studio-card-link"
                  onClick={() => onSwitchView("board")}
                >
                  Open Board
                </button>
              </header>
              <div className="proj-stage-bars">
                {board.lanes
                  .filter((col) => col.cards.length > 0 || col.lane === "working" || col.lane === "needs_you" || col.lane === "ideas")
                  .map((col) => {
                    const pct = allCards.length === 0 ? 0 : Math.round((col.cards.length / allCards.length) * 100);
                    return (
                      <div key={col.lane} className="proj-stage-row">
                        <span className="proj-stage-name">
                          <span className={`fleet-dot fleet-dot-${col.lane}`} aria-hidden="true" />
                          {LANE_LABEL[col.lane] ?? col.lane}
                        </span>
                        <div className="studio-progress-track">
                          <div className="studio-progress-fill" style={{ width: `${pct}%` }} />
                        </div>
                        <span className="mono muted">{col.cards.length}</span>
                      </div>
                    );
                  })}
              </div>
            </section>

            <section className="studio-card">
              <header className="studio-card-head">
                <h3>Needs attention in {project}</h3>
                <button
                  type="button"
                  className="studio-card-link"
                  onClick={() => onSwitchView("table")}
                >
                  View table
                </button>
              </header>
              {attentionCards.length === 0 ? (
                <div className="studio-empty studio-empty-compact">
                  <p>No blocked or waiting cards in this project.</p>
                </div>
              ) : (
                <ul className="studio-task-list">
                  {attentionCards.map(({ lane, card }) => (
                    <li key={card.id} className="studio-task-row">
                      <button
                        type="button"
                        className="studio-task-row-main"
                        onClick={() => onOpenCard(card.id)}
                      >
                        <span className={`fleet-dot fleet-dot-${lane}`} aria-hidden="true" />
                        <span className="studio-task-title">{card.title}</span>
                        <span className={`studio-lane-pill studio-lane-${lane}`}>
                          {LANE_LABEL[lane] ?? lane}
                        </span>
                        <span className="studio-task-when">
                          {formatUiMs(inLaneUiMs(card, nowMs)) || "now"}
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </section>
          </div>

          <div className="studio-col-side">
            <section className="studio-card">
              <header className="studio-card-head">
                <h3>Active fleet</h3>
                <button
                  type="button"
                  className="studio-card-link"
                  onClick={() => navigateSpa(`/roster?project=${encodeURIComponent(project)}`)}
                >
                  Roster
                </button>
              </header>
              {roster.length === 0 ? (
                <div className="studio-empty studio-empty-compact">
                  <p>No agents assigned to cards yet.</p>
                </div>
              ) : (
                <ul className="proj-agent-list">
                  {roster.map((agent) => (
                    <li key={agent.id} className="proj-agent-row">
                      <span className={`studio-avatar ${avatarColorClass(agent.id)}`}>
                        {initialsOf(agent.id)}
                      </span>
                      <div className="proj-agent-copy">
                        <strong>{agent.id}</strong>
                        <span className="muted mono">
                          {agent.family === "—" ? "agent" : agent.family} · {LANE_LABEL[agent.lane] ?? agent.lane}
                        </span>
                      </div>
                    </li>
                  ))}
                </ul>
              )}
            </section>

            <section className="studio-card">
              <header className="studio-card-head">
                <h3>Quick views</h3>
              </header>
              <div className="proj-quick-links">
                {(
                  [
                    ["board", "Kanban Board", "12-lane event-sourced workflow"],
                    ["list", "Grouped List", "Collapsible sections with inline actions"],
                    ["table", "Data Table", "Sortable columns across all cards"],
                    ["timeline", "Stage Timeline", "Real lane visit durations per card"],
                    ["files", "Workspace Files", "Live tree, git status & quick preview"],
                  ] as const
                ).map(([mode, title, desc]) => (
                  <button
                    key={mode}
                    type="button"
                    className="proj-quick-link"
                    onClick={() => onSwitchView(mode)}
                  >
                    <strong>{title}</strong>
                    <span className="muted">{desc}</span>
                  </button>
                ))}
              </div>
            </section>
          </div>
        </div>
      </div>
    </div>
  );
}

// ============================================================================
// 2. Project Table View (Sortable Structured Grid)
// ============================================================================

type TableSortKey = "title" | "lane" | "agent" | "wait";

export function ProjectTableView({
  board,
  nowMs,
  selected,
  predicate,
  onOpen,
  onAnswerCard,
  onStartAgent,
  onApproveMerge,
}: {
  board: BoardResponse;
  nowMs: number;
  selected: string | null;
  predicate: (lane: string, card: Card) => boolean;
  onOpen: (cardId: string) => void;
  onAnswerCard: (cardId: string, action: "approve" | "deny") => void;
  onStartAgent: (cardId: string, agentId: "claude-code" | "codex") => void;
  onApproveMerge: (cardId: string) => void;
}) {
  const [sortKey, setSortKey] = useState<TableSortKey>("lane");
  const [sortDir, setSortDir] = useState<"asc" | "desc">("asc");

  const rows = useMemo(() => {
    const base = filterCards(board, predicate);
    const laneRank = new Map<string, number>();
    board.lanes.forEach((col, i) => laneRank.set(col.lane, i));

    const sorted = [...base].sort((a, b) => {
      let cmp = 0;
      if (sortKey === "title") {
        cmp = a.card.title.localeCompare(b.card.title);
      } else if (sortKey === "agent") {
        cmp = (a.card.agent_id ?? "zzz").localeCompare(b.card.agent_id ?? "zzz");
      } else if (sortKey === "wait") {
        cmp = (inLaneUiMs(b.card, nowMs) ?? 0) - (inLaneUiMs(a.card, nowMs) ?? 0);
      } else {
        cmp = (laneRank.get(a.lane) ?? 99) - (laneRank.get(b.lane) ?? 99);
      }
      return sortDir === "asc" ? cmp : -cmp;
    });
    return sorted;
  }, [board, predicate, sortKey, sortDir, nowMs]);

  function toggleSort(key: TableSortKey) {
    if (sortKey === key) {
      setSortDir((d) => (d === "asc" ? "desc" : "asc"));
    } else {
      setSortKey(key);
      setSortDir("asc");
    }
  }

  return (
    <div className="proj-view-scroll" data-project-view="table">
      <div className="proj-view-container">
        <section className="studio-card">
          {rows.length === 0 ? (
            <div className="studio-empty">
              <p>No cards match the current filter.</p>
            </div>
          ) : (
            <div className="studio-table-wrap">
              <table className="studio-table proj-data-table" data-table-view="open">
                <thead>
                  <tr>
                    <th>
                      <button type="button" className="proj-sort-btn" onClick={() => toggleSort("title")}>
                        Card {sortKey === "title" ? (sortDir === "asc" ? "↑" : "↓") : ""}
                      </button>
                    </th>
                    <th>
                      <button type="button" className="proj-sort-btn" onClick={() => toggleSort("lane")}>
                        Status {sortKey === "lane" ? (sortDir === "asc" ? "↑" : "↓") : ""}
                      </button>
                    </th>
                    <th>
                      <button type="button" className="proj-sort-btn" onClick={() => toggleSort("agent")}>
                        Agent {sortKey === "agent" ? (sortDir === "asc" ? "↑" : "↓") : ""}
                      </button>
                    </th>
                    <th>Model</th>
                    <th>Branch</th>
                    <th>Gates</th>
                    <th>
                      <button type="button" className="proj-sort-btn" onClick={() => toggleSort("wait")}>
                        In stage {sortKey === "wait" ? (sortDir === "asc" ? "↑" : "↓") : ""}
                      </button>
                    </th>
                    <th>Action</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map(({ lane, card }) => {
                    const tone = cardTone(lane, card);
                    const family = familyLabel(card.author_family);
                    const intel = intelOf(card);
                    const waited = formatUiMs(inLaneUiMs(card, nowMs)) || "—";
                    return (
                      <tr
                        key={card.id}
                        className={selected === card.id ? "proj-table-row is-selected" : "proj-table-row"}
                        data-table-card={card.id}
                        data-tone={tone}
                        onClick={() => onOpen(card.id)}
                      >
                        <td>
                          <div className="proj-table-title">
                            <strong>{card.title}</strong>
                            <span className="mono muted">{card.id}</span>
                          </div>
                        </td>
                        <td>
                          <span className={`studio-lane-pill studio-lane-${lane}`}>
                            <span className={`fleet-dot fleet-dot-${lane}`} aria-hidden="true" />
                            {LANE_LABEL[lane] ?? lane}
                          </span>
                        </td>
                        <td className="mono">{card.agent_id ?? "—"}</td>
                        <td className="mono muted">{family}</td>
                        <td className="mono muted">{card.branch ?? "—"}</td>
                        <td>
                          {intel.review.gates === "failed" ? (
                            <span className="studio-status-pill is-fail">Failed</span>
                          ) : intel.review.gates === "recorded" ? (
                            <span className="studio-status-pill is-pass">Passed</span>
                          ) : (
                            <span className="muted">—</span>
                          )}
                        </td>
                        <td className="mono muted">{waited}</td>
                        <td onClick={(e) => e.stopPropagation()}>
                          {lane === "needs_you" ? (
                            <div className="proj-table-actions">
                              <button
                                type="button"
                                className="studio-btn studio-btn-sm studio-btn-pass"
                                onClick={() => onAnswerCard(card.id, "approve")}
                              >
                                Approve
                              </button>
                              <button
                                type="button"
                                className="studio-btn studio-btn-sm studio-btn-fail"
                                onClick={() => onAnswerCard(card.id, "deny")}
                              >
                                Deny
                              </button>
                            </div>
                          ) : lane === "ready" ? (
                            <button
                              type="button"
                              className="studio-btn studio-btn-sm studio-btn-primary"
                              onClick={() => onStartAgent(card.id, "claude-code")}
                            >
                              Run Claude
                            </button>
                          ) : lane === "ready_to_merge" && card.ci_passed === true ? (
                            <button
                              type="button"
                              className="studio-btn studio-btn-sm studio-btn-pass"
                              onClick={() => onApproveMerge(card.id)}
                            >
                              Merge
                            </button>
                          ) : (
                            <button
                              type="button"
                              className="studio-btn studio-btn-sm"
                              onClick={() => onOpen(card.id)}
                            >
                              Inspect
                            </button>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}

// ============================================================================
// 3. Project Timeline View (Real Workflow Stage Progression)
// ============================================================================

export function ProjectTimelineView({
  board,
  nowMs,
  selected,
  predicate,
  onOpen,
}: {
  board: BoardResponse;
  nowMs: number;
  selected: string | null;
  predicate: (lane: string, card: Card) => boolean;
  onOpen: (cardId: string) => void;
}) {
  const rows = useMemo(() => filterCards(board, predicate), [board, predicate]);

  return (
    <div className="proj-view-scroll" data-project-view="timeline">
      <div className="proj-view-container">
        <section className="studio-card">
          <header className="studio-card-head">
            <h3>Workflow timeline</h3>
            <span className="muted">
              Derived directly from each card&apos;s event-sourced lane visits ({rows.length} cards)
            </span>
          </header>
          {rows.length === 0 ? (
            <div className="studio-empty">
              <p>No cards match the current filter.</p>
            </div>
          ) : (
            <div className="proj-timeline-wrap" data-timeline-view="open">
              <div className="proj-timeline-head">
                <div className="proj-tl-card-col">Card</div>
                <div className="proj-tl-stages">
                  {TIMELINE_STAGES.map((stage) => (
                    <span key={stage} className="proj-tl-stage-label">
                      {LANE_LABEL[stage] ?? stage}
                    </span>
                  ))}
                </div>
              </div>
              <ul className="proj-timeline-rows">
                {rows.map(({ lane, card }) => {
                  const visited = new Set(card.history.map((h) => h.lane));
                  visited.add(lane);
                  const stageIdx = TIMELINE_STAGES.indexOf(
                    lane as (typeof TIMELINE_STAGES)[number],
                  );
                  const currentIdx = stageIdx >= 0 ? stageIdx : COMPLETED_LANES.has(lane) ? 9 : 0;
                  let firstIdx = currentIdx;
                  TIMELINE_STAGES.forEach((s, i) => {
                    if (visited.has(s) && i < firstIdx) firstIdx = i;
                  });
                  const spanCount = Math.max(1, currentIdx - firstIdx + 1);
                  const leftPct = (firstIdx / TIMELINE_STAGES.length) * 100;
                  const widthPct = (spanCount / TIMELINE_STAGES.length) * 100;
                  const elapsed = formatUiMs(inLaneUiMs(card, nowMs)) || "now";
                  const barTone =
                    lane === "needs_you" || lane === "qa"
                      ? "wait"
                      : card.blocked
                        ? "fail"
                        : COMPLETED_LANES.has(lane) || lane === "ready_to_merge"
                          ? "pass"
                          : "accent";

                  return (
                    <li
                      key={card.id}
                      className={selected === card.id ? "proj-tl-row is-selected" : "proj-tl-row"}
                      data-timeline-card={card.id}
                      onClick={() => onOpen(card.id)}
                    >
                      <div className="proj-tl-card-col">
                        <strong>{card.title}</strong>
                        <span className="muted mono">
                          {card.agent_id ? `${card.agent_id} · ` : ""}
                          {LANE_LABEL[lane] ?? lane} · {elapsed}
                        </span>
                      </div>
                      <div className="proj-tl-track">
                        <div className="proj-tl-grid-bg" aria-hidden="true">
                          {TIMELINE_STAGES.map((s) => (
                            <span key={s} />
                          ))}
                        </div>
                        <button
                          type="button"
                          className={`proj-tl-bar proj-tl-bar-${barTone}`}
                          style={{ left: `${leftPct}%`, width: `${widthPct}%` }}
                          title={`${card.title} — ${LANE_LABEL[lane] ?? lane} (${elapsed})`}
                          onClick={(e) => {
                            e.stopPropagation();
                            onOpen(card.id);
                          }}
                        >
                          <span>{LANE_LABEL[lane] ?? lane}</span>
                        </button>
                      </div>
                    </li>
                  );
                })}
              </ul>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}

// ============================================================================
// 4. Project Files View (Live Workspace Tree + Git Status + Inline Preview)
// ============================================================================

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "—";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function ProjectFilesView({ project }: { project: string }) {
  const [workspaces, setWorkspaces] = useState<WorkspaceEntry[]>([]);
  const [activeRoot, setActiveRoot] = useState<string>("");
  const [entries, setEntries] = useState<TreeEntry[]>([]);
  const [git, setGit] = useState<GitSummary | null>(null);
  const [filter, setFilter] = useState("");
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [previewContent, setPreviewContent] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [previewLoading, setPreviewLoading] = useState(false);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    void fetch(`/v1/code/workspaces?project=${encodeURIComponent(project)}`, { cache: "no-store" })
      .then(async (res) => {
        if (!res.ok || cancelled) return;
        const body = (await res.json()) as { workspaces?: WorkspaceEntry[] };
        const list = body.workspaces ?? [];
        if (cancelled) return;
        setWorkspaces(list);
        if (list.length > 0) {
          setActiveRoot((curr) => (curr && list.some((w) => w.path === curr) ? curr : list[0].path));
        } else {
          setLoading(false);
        }
      })
      .catch(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [project]);

  useEffect(() => {
    if (!activeRoot) return;
    let cancelled = false;
    setLoading(true);
    void Promise.all([
      fetch(
        `/v1/code/tree?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}`,
        { cache: "no-store" },
      )
        .then((r) => (r.ok ? r.json() : null))
        .catch(() => null),
      fetch(
        `/v1/code/git?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}`,
        { cache: "no-store" },
      )
        .then((r) => (r.ok ? r.json() : null))
        .catch(() => null),
    ]).then(([treeBody, gitBody]) => {
      if (cancelled) return;
      const tree = treeBody as { entries?: TreeEntry[] } | null;
      setEntries(tree?.entries ?? []);
      setGit((gitBody as GitSummary | null) ?? null);
      setLoading(false);
    });
    return () => {
      cancelled = true;
    };
  }, [project, activeRoot]);

  async function openPreview(entry: TreeEntry) {
    if (entry.is_dir || !activeRoot) return;
    setSelectedPath(entry.path);
    setPreviewLoading(true);
    try {
      const res = await fetch(
        `/v1/code/file?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}&path=${encodeURIComponent(entry.path)}`,
        { cache: "no-store" },
      );
      if (res.ok) {
        const body = (await res.json()) as { content?: string };
        setPreviewContent(body.content ?? "");
      } else {
        setPreviewContent(`Could not load file (${res.status})`);
      }
    } finally {
      setPreviewLoading(false);
    }
  }

  const visibleEntries = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const list = entries.filter((e) => !e.is_dir && (!q || e.path.toLowerCase().includes(q)));
    return list.slice(0, 120);
  }, [entries, filter]);

  return (
    <div className="proj-view-scroll" data-project-view="files">
      <div className="proj-view-container">
        <div className="proj-files-bar">
          <div className="proj-files-bar-left">
            {workspaces.length > 1 ? (
              <select
                aria-label="Workspace root"
                className="studio-filter-select"
                value={activeRoot}
                onChange={(e) => {
                  setActiveRoot(e.target.value);
                  setSelectedPath(null);
                  setPreviewContent(null);
                }}
              >
                {workspaces.map((ws) => (
                  <option key={ws.id} value={ws.path}>
                    {ws.label} ({ws.branch})
                  </option>
                ))}
              </select>
            ) : git ? (
              <span className="studio-status-pill is-accent mono">{git.branch || "workspace"}</span>
            ) : null}
            {git ? (
              <span className="muted mono">
                {git.changed_files.length} changed{" "}
                {git.ahead > 0 ? `· ↑${git.ahead}` : ""}
                {git.behind > 0 ? ` · ↓${git.behind}` : ""}
              </span>
            ) : null}
          </div>
          <div className="proj-files-bar-right">
            <input
              type="search"
              className="studio-filter-input"
              placeholder="Filter files…"
              value={filter}
              data-files-search=""
              onChange={(e) => setFilter(e.target.value)}
            />
            <button
              type="button"
              className="studio-btn studio-btn-primary"
              onClick={() => navigateSpa(`/code?project=${encodeURIComponent(project)}`)}
            >
              Open in Code IDE
            </button>
          </div>
        </div>

        <div className="proj-files-split" data-files-view="open">
          <section className="studio-card proj-files-list-card">
            {loading ? (
              <div className="studio-empty">
                <p>Loading workspace files…</p>
              </div>
            ) : visibleEntries.length === 0 ? (
              <div className="studio-empty">
                <p>No workspace files found.</p>
              </div>
            ) : (
              <div className="studio-table-wrap">
                <table className="studio-table">
                  <thead>
                    <tr>
                      <th>File</th>
                      <th>Git</th>
                      <th>Size</th>
                    </tr>
                  </thead>
                  <tbody>
                    {visibleEntries.map((entry) => (
                      <tr
                        key={entry.path}
                        className={selectedPath === entry.path ? "proj-table-row is-selected" : "proj-table-row"}
                        data-file-row={entry.path}
                        onClick={() => void openPreview(entry)}
                      >
                        <td className="mono">{entry.path}</td>
                        <td>
                          {entry.git_status ? (
                            <span className="studio-status-pill is-wait mono">{entry.git_status}</span>
                          ) : (
                            <span className="muted">—</span>
                          )}
                        </td>
                        <td className="mono muted">{formatBytes(entry.size)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>

          <section className="studio-card proj-files-preview-card" data-files-preview="">
            <header className="studio-card-head">
              <h3 className="mono">{selectedPath ?? "File preview"}</h3>
              {selectedPath ? (
                <button
                  type="button"
                  className="studio-card-link"
                  onClick={() => navigateSpa(`/code?project=${encodeURIComponent(project)}`)}
                >
                  Edit in Code ↗
                </button>
              ) : null}
            </header>
            {previewLoading ? (
              <div className="studio-empty">
                <p>Reading file…</p>
              </div>
            ) : previewContent == null ? (
              <div className="studio-empty">
                <p>Select any workspace file to inspect its contents.</p>
              </div>
            ) : (
              <pre className="proj-file-pre mono">{previewContent.slice(0, 24_000)}</pre>
            )}
          </section>
        </div>
      </div>
    </div>
  );
}
