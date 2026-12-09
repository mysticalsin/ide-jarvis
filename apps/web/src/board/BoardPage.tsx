import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type DragEvent,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import { PresenceMark } from "../chrome/PresenceMark";
import { cardTone, fleetRoster, laneCount, longestUiWaitMs } from "./fleet";
import {
  familyLabel,
  formatBoardLines,
  formatMs,
  formatUiMs,
  inLaneUiMs,
  intelOf,
  LANE_LABEL,
  lastMessage,
  reasonLabel,
} from "./format";
import { GlobalSearch } from "./GlobalSearch";
import { cardHistoryUrl, cardShareHref, readRoute } from "../routes";
import { Inspector } from "./Inspector";
import { LessonHook } from "../lessons/LessonHook";
import { dropHint, laneDrag, laneDragNotice, motionCardMs, proposeLane } from "./laneDrag";
import { LAST_BOARD_PROJECTION, NO_BOARD_PROJECTION } from "../link/daemonLink";
import { DaemonLinkBanner } from "../link/OfflineBanner";
import { useDaemonLink } from "../link/useDaemonLink";
import { selectHarnessForTask, type TaskSelectionResult } from "../studio/types";
import {
  BOARD_SHORTCUTS,
  columnsFromBoard,
  commandForKey,
  focusAnnouncement,
  focusFromActive,
  isTabStop,
  readKeyTarget,
  resolveFocus,
  type FocusPoint,
} from "./keys";
import { FactoryMergePanel, MergePanel, SignalRow } from "./MergeIntel";
import {
  ProjectFilesView,
  ProjectOverviewView,
  ProjectTableView,
  ProjectTimelineView,
} from "./ProjectViews";
import { ReviewQueue } from "./ReviewQueue";
import { reviewQueue } from "./reviewQueue";
import { StickyNotesLayer, StickyNotesProvider, StickyNotesToggle } from "./StickyNotes";
import type { BoardResponse, Card } from "./types";

interface DragPayload {
  cardId: string;
  fromLane: string;
}

interface LaneProposal {
  cardId: string;
  fromLane: string;
  lane: string;
}

interface RegisteredAgent {
  id: string;
  family: string;
}

interface BoardPageProps {
  search: string;
}

function familyKey(family: Card["author_family"]): string {
  if (family == null) return "";
  if (typeof family === "string") return family;
  return family.other;
}

function ReviewButton({
  card,
  agents,
  onRequest,
}: {
  card: Card;
  agents: RegisteredAgent[];
  onRequest: (cardId: string) => void;
}) {
  const author = familyKey(card.author_family);
  const canReview = agents.some((agent) => agent.family !== author);
  const tooltip = canReview ? "Request review" : "no reviewer from another model family";
  return (
    <button
      type="button"
      data-request-review={card.id}
      data-review-ready={canReview ? "yes" : "no"}
      disabled={!canReview}
      title={tooltip}
      onClick={() => onRequest(card.id)}
    >
      Request review
    </button>
  );
}

function safeDecode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

function focusLane(lane: string) {
  document.querySelector(`[data-lane="${lane}"]`)?.scrollIntoView({ inline: "center", block: "nearest" });
}

type BoardViewMode = "overview" | "board" | "list" | "table" | "timeline" | "files";
type TriageFilter = "all" | "backlog" | "active" | "needs_you";

function parseBoardViewMode(raw: string | null): BoardViewMode {
  if (
    raw === "overview" ||
    raw === "board" ||
    raw === "list" ||
    raw === "table" ||
    raw === "timeline" ||
    raw === "files"
  ) {
    return raw;
  }
  return "board";
}

const BACKLOG_LANES = new Set(["ideas", "specced", "ready"]);
const ACTIVE_LANES = new Set(["ready", "working", "needs_you", "review", "qa", "ready_to_merge"]);

function FleetStrip({
  board,
  agents,
  nowMs,
  factoryLabel,
  triage,
  onTriage,
  agentFilter,
  onAgentFilter,
  viewMode,
}: {
  board: BoardResponse;
  agents: RegisteredAgent[];
  nowMs: number;
  factoryLabel: string;
  triage: TriageFilter;
  onTriage: (next: TriageFilter) => void;
  agentFilter: string | null;
  onAgentFilter: (agentId: string | null) => void;
  viewMode: BoardViewMode;
}) {
  const backlog =
    laneCount(board, "ideas") + laneCount(board, "specced") + laneCount(board, "ready");
  const needs = laneCount(board, "needs_you");
  const working = laneCount(board, "working");
  const review = laneCount(board, "review");
  const ready = laneCount(board, "ready_to_merge");
  const needsCards = board.lanes.find((column) => column.lane === "needs_you")?.cards ?? [];
  const longest = longestUiWaitMs(needsCards, nowMs);
  const longestText = formatUiMs(longest);
  const active = [
    ["needs_you", needs, "Needs you"],
    ["working", working, "Working"],
    ["review", review, "In review"],
    ["ready_to_merge", ready, "Ready to merge"],
  ] as const;
  const roster = fleetRoster(board, agents);

  return (
    <div className="fleet" data-fleet="">
      <div className="fleet-counts">
        {active.map(([lane, count, label]) => {
          const wait = lane === "needs_you" && longestText ? ` · ${longestText}` : "";
          const pillClass =
            lane === "needs_you" && count > 0
              ? "pill pill-wait"
              : lane === "ready_to_merge" && count > 0
                ? "pill pill-pass"
                : lane === "working" && count > 0
                  ? "pill pill-accent"
                  : "pill";
          return (
            <button
              key={lane}
              type="button"
              className={pillClass}
              data-fleet-lane={lane}
              data-fleet-needs={lane === "needs_you" ? needs : undefined}
              data-fleet-working={lane === "working" ? working : undefined}
              data-fleet-longest={lane === "needs_you" ? longestText : undefined}
              onClick={() => {
                if (viewMode === "board") focusLane(lane);
                else if (lane === "needs_you") onTriage(triage === "needs_you" ? "all" : "needs_you");
              }}
            >
              <span className={`fleet-dot fleet-dot-${lane}`} aria-hidden="true" />
              {label} {count}
              {wait}
            </button>
          );
        })}
      </div>
      <div className="fleet-triage" role="group" aria-label="Quick filters" data-triage-filters="">
        {(
          [
            ["all", "All"],
            ["backlog", `Backlog ${backlog}`],
            ["active", "Active"],
            ["needs_you", "Needs me"],
          ] as const
        ).map(([id, label]) => (
          <button
            key={id}
            type="button"
            className={triage === id ? "triage-btn triage-btn-on" : "triage-btn"}
            data-triage={id}
            aria-pressed={triage === id}
            onClick={() => {
              onTriage(id);
              if (id === "backlog" && viewMode === "board") focusLane("ideas");
            }}
          >
            {label}
          </button>
        ))}
        {agentFilter ? (
          <button
            type="button"
            className="triage-btn triage-btn-on"
            data-clear-agent-filter=""
            onClick={() => onAgentFilter(null)}
            title="Clear agent filter"
          >
            @{agentFilter} ×
          </button>
        ) : null}
      </div>
      <p className="roster" data-fleet-agents={roster.map((agent) => agent.id).join(",")}>
        {roster.length === 0 ? "No agents" : null}
        {roster.map((agent) => (
          <span
            key={agent.id}
            className={agentFilter === agent.id ? "roster-chip roster-chip-active" : "roster-chip"}
            data-fleet-agent={agent.id}
            data-fleet-family={agent.family}
            data-fleet-state={agent.lane}
            role="button"
            tabIndex={0}
            title={`Filter by ${agent.id}`}
            onClick={() => onAgentFilter(agentFilter === agent.id ? null : agent.id)}
            onKeyDown={(event) => {
              if (event.key === "Enter" || event.key === " ") {
                event.preventDefault();
                onAgentFilter(agentFilter === agent.id ? null : agent.id);
              }
            }}
          >
            {agent.id}
            <span>{agent.family === "—" ? "" : ` ${agent.family}`}</span>
          </span>
        ))}
      </p>
      <p className="status-pill fleet-factory-pill" data-factory-status={factoryLabel}>
        {factoryLabel}
      </p>
    </div>
  );
}

function BoardListView({
  board,
  nowMs,
  streamed,
  selected,
  searchActive,
  matchSet,
  triage,
  agentFilter,
  onOpen,
  onStartAgent,
  onAnswerCard,
  onMarkReady,
  onApproveMerge,
  onDropCard,
}: {
  board: BoardResponse;
  nowMs: number;
  streamed: Record<string, string>;
  selected: string | null;
  searchActive: boolean;
  matchSet: Set<string>;
  triage: TriageFilter;
  agentFilter: string | null;
  onOpen: (cardId: string) => void;
  onStartAgent: (cardId: string, agentId: "claude-code" | "codex") => void;
  onAnswerCard: (cardId: string, action: "approve" | "deny" | "reply", text?: string) => void;
  onMarkReady: (cardId: string) => void;
  onApproveMerge: (cardId: string) => void;
  onDropCard: (cardId: string) => void;
}) {
  const groups = board.lanes
    .map((column) => ({
      lane: column.lane,
      cards: column.cards.filter((card) => {
        if (triage === "backlog" && !BACKLOG_LANES.has(column.lane)) return false;
        if (triage === "needs_you" && column.lane !== "needs_you") return false;
        if (triage === "active" && !ACTIVE_LANES.has(column.lane)) return false;
        if (agentFilter && card.agent_id !== agentFilter) return false;
        if (searchActive && !matchSet.has(card.id)) return false;
        return true;
      }),
    }))
    .filter((group) => group.cards.length > 0);

  if (groups.length === 0) {
    return (
      <div className="list-view-empty" data-list-view="empty">
        <p className="muted">No cards match the current filter.</p>
      </div>
    );
  }

  return (
    <div className="list-view" data-list-view="open" role="region" aria-label="Card list">
      {groups.map((group) => {
        const longest = group.lane === "needs_you" ? longestUiWaitMs(group.cards, nowMs) : null;
        const longestText = formatUiMs(longest);
        return (
          <section key={group.lane} className="list-group" data-list-lane={group.lane}>
            <header className="list-group-head">
              <span className={`fleet-dot fleet-dot-${group.lane}`} aria-hidden="true" />
              <h2>{LANE_LABEL[group.lane] ?? group.lane}</h2>
              <span className="list-group-count">{group.cards.length}</span>
              {longestText ? <span className="lane-wait">longest {longestText}</span> : null}
            </header>
            <div className="list-rows">
              {group.cards.map((card) => {
                const tone = cardTone(group.lane, card);
                const waited = formatUiMs(inLaneUiMs(card, nowMs));
                const family = familyLabel(card.author_family);
                const message = lastMessage(card, streamed[card.id]);
                const intel = intelOf(card);
                return (
                  <div
                    key={card.id}
                    className={selected === card.id ? "list-row list-row-selected" : "list-row"}
                    data-list-card={card.id}
                    data-tone={tone}
                    tabIndex={0}
                    onClick={() => onOpen(card.id)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") {
                        event.preventDefault();
                        onOpen(card.id);
                      }
                    }}
                  >
                    <span className="list-row-id mono">{card.id}</span>
                    <div className="list-row-main">
                      <span className="list-row-title">{card.title}</span>
                      {message !== "—" ? <span className="list-row-msg">{message}</span> : null}
                    </div>
                    <span className="list-row-meta mono">
                      {[card.agent_id, family === "—" ? null : family, card.branch].filter(Boolean).join(" · ") || "—"}
                    </span>
                    <span className="list-row-intel">
                      {intel.conflict.level === "risk" ? (
                        <span className="signal" data-state="risk">
                          conflict risk
                        </span>
                      ) : null}
                      {intel.review.gates === "failed" ? (
                        <span className="signal" data-state="failed">
                          gates failed
                        </span>
                      ) : intel.review.gates === "recorded" ? (
                        <span className="signal" data-state="recorded">
                          gates ok
                        </span>
                      ) : null}
                    </span>
                    {waited ? <span className="wait-badge">{waited}</span> : null}
                    <div className="list-row-actions" onClick={(event) => event.stopPropagation()}>
                      {group.lane === "needs_you" ? (
                        <>
                          <button
                            type="button"
                            className="btn-pass"
                            onClick={() => onAnswerCard(card.id, "approve")}
                          >
                            Approve
                          </button>
                          <button
                            type="button"
                            className="btn-fail"
                            onClick={() => onAnswerCard(card.id, "deny")}
                          >
                            Deny
                          </button>
                        </>
                      ) : group.lane === "ready" ? (
                        <>
                          <button
                            type="button"
                            className="btn-accent"
                            onClick={() => onStartAgent(card.id, "claude-code")}
                          >
                            Start Claude
                          </button>
                          <button type="button" onClick={() => onStartAgent(card.id, "codex")}>
                            Codex
                          </button>
                        </>
                      ) : group.lane === "ideas" ? (
                        <>
                          <button type="button" className="btn-accent" onClick={() => onOpen(card.id)}>
                            Spec &amp; approve
                          </button>
                          <button
                            type="button"
                            className="btn-ghost-danger"
                            onClick={() => onDropCard(card.id)}
                          >
                            Drop
                          </button>
                        </>
                      ) : group.lane === "specced" ? (
                        <button type="button" onClick={() => onMarkReady(card.id)}>
                          Mark ready
                        </button>
                      ) : group.lane === "ready_to_merge" && card.ci_passed === true ? (
                        <button type="button" className="btn-pass" onClick={() => onApproveMerge(card.id)}>
                          Approve merge
                        </button>
                      ) : null}
                    </div>
                  </div>
                );
              })}
            </div>
          </section>
        );
      })}
    </div>
  );
}


function BoardCard({
  card,
  lane,
  nowMs,
  streamed,
  selected,
  searchMatch,
  dragging,
  proposed,
  tabIndex,
  kbFocus,
  href,
  onOpen,
  onFocusCard,
  onDragStart,
  onDragEnd,
  onKeyDown,
  children,
}: {
  card: Card;
  lane: string;
  nowMs: number;
  streamed: string | undefined;
  selected: boolean;
  searchMatch?: "yes" | "no";
  dragging: boolean;
  proposed: string | null;
  tabIndex: number;
  kbFocus: boolean;
  href: string;
  onOpen: (cardId: string) => void;
  onFocusCard: () => void;
  onDragStart: (event: DragEvent<HTMLButtonElement>) => void;
  onDragEnd: () => void;
  onKeyDown: (event: ReactKeyboardEvent<HTMLButtonElement>) => void;
  children?: ReactNode;
}) {
  const etaLane = lane === "working" || lane === "review" || lane === "qa";
  const eta = card.eta
    ? `p50 ${formatMs(card.eta.p50_ms)} p80 ${formatMs(card.eta.p80_ms)}`
    : "not enough history";
  const etaTitle = !etaLane
    ? undefined
    : card.eta
      ? `${card.eta.samples} samples. Waiting-on-you time is excluded.`
      : "not enough history. Waiting-on-you time is excluded.";
  const message = lastMessage(card, streamed);
  const waited = formatUiMs(inLaneUiMs(card, nowMs));
  const tone = cardTone(lane, card);
  const family = familyLabel(card.author_family);
  const metaParts = [card.agent_id, family === "—" ? null : family, card.branch].filter(
    (part): part is string => Boolean(part),
  );
  return (
    <article
      className={selected ? "card card-selected" : "card"}
      data-card-id={card.id}
      data-tone={tone}
      data-selected={selected ? "yes" : "no"}
      data-search-match={searchMatch}
      data-dragging={dragging ? "yes" : "no"}
      data-kb-focus={kbFocus ? "yes" : "no"}
      tabIndex={tabIndex}
      aria-label={card.title}
      onClickCapture={(event) => {
        const target = event.target;
        if (target instanceof HTMLElement && target.closest("a, button, select, [data-drag-handle]")) {
          return;
        }
        onOpen(card.id);
      }}
      onFocus={(event) => {
        if (event.target === event.currentTarget) onFocusCard();
      }}
    >
      <div className="card-head">
        <h3 data-title={card.title}>
          <a
            href={href}
            data-card-route={card.id}
            onClick={(event) => {
              if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) return;
              event.preventDefault();
              onOpen(card.id);
            }}
          >
            {card.title}
          </a>
        </h3>
        <button
          type="button"
          className="drag-handle"
          draggable
          data-drag-handle={card.id}
          data-from-lane={lane}
          aria-label={`Move ${card.title}`}
          onClick={(event) => event.stopPropagation()}
          onDragStart={onDragStart}
          onDragEnd={onDragEnd}
          onKeyDown={onKeyDown}
        >
          Move
          {proposed ? (
            <span data-proposed-lane={proposed}> {LANE_LABEL[proposed] ?? proposed}</span>
          ) : null}
        </button>
        <span
          className={waited ? "wait-badge" : "wait-badge is-empty"}
          data-in-lane={waited}
          data-wait={waited}
        >
          {waited}
        </span>
      </div>
      {lane === "needs_you" ? (
        <p className="ask" data-needs-request="" data-last-message={message}>
          <span className="ask-label">Waiting</span>
          {message}
        </p>
      ) : message === "—" ? (
        <span className="sr-only" data-last-message={message}>
          {message}
        </span>
      ) : (
        <p className="last" data-last-message={message}>
          {message}
        </p>
      )}
      <p
        className="meta"
        data-meta=""
        data-agent={card.agent_id ?? ""}
        data-family={family}
        data-branch={card.branch ?? ""}
      >
        {metaParts.join(" · ")}
      </p>
      {card.blocked ? (
        <p className="meta meta-fail" data-blocked={card.blocked}>
          {card.blocked}
        </p>
      ) : null}
      <div className="chips">
        <span data-gate-failures={card.gate_failures} className={card.gate_failures > 0 ? "chip chip-fail" : "sr-only"}>
          {card.gate_failures > 0 ? `${card.gate_failures} gate failures` : card.gate_failures}
        </span>
        <span data-eta={eta} title={etaTitle} className={etaLane ? "chip" : "sr-only"}>
          {eta}
        </span>
      </div>
      {card.gates_note ? <p data-gates-note={card.gates_note}>{card.gates_note}</p> : null}
      {card.factory_machine && card.factory_state ? (
        <p
          data-factory-machine={card.factory_machine}
          data-factory-state={card.factory_state}
          data-factory-lane={card.factory_lane ?? ""}
        >
          Factory {card.factory_machine}.{card.factory_state}
        </p>
      ) : null}
      {(card.gates ?? []).length > 0 ? (
        <ul data-gates="">
          {(card.gates ?? []).map((gate) => {
            const mark = gate.passed === true ? "passed" : gate.passed === false ? "failed" : "not run";
            const passed = gate.passed === true ? "true" : gate.passed === false ? "false" : "not-run";
            return (
              <li
                key={gate.id}
                data-gate-id={gate.id}
                data-gate-source={gate.source}
                data-gate-passed={passed}
                data-gate-advisory={gate.advisory ? "true" : "false"}
              >
                {gate.id} {mark}
                {gate.advisory ? " advisory" : ""}
              </li>
            );
          })}
        </ul>
      ) : null}
      <SignalRow cardId={card.id} intel={intelOf(card)} />
      {children}
    </article>
  );
}

function query(search: string): {
  project: string;
  now: number | null;
  stream: string | null;
  repo: string;
  base: string;
} {
  const params = new URLSearchParams(search);
  const project = params.get("project") || "jarvis";
  const stream = params.get("stream");
  const repo = params.get("repo") || "";
  const base = params.get("base") || "";
  const nowRaw = params.get("now");
  if (nowRaw == null || nowRaw === "") return { project, now: null, stream, repo, base };
  const now = Number(nowRaw);
  return { project, now: Number.isFinite(now) ? now : null, stream, repo, base };
}

/** P0-4: starter idea titles that prefill the real "New idea" form (nothing is created until Enter). */
const BOARD_IDEA_TEMPLATES = [
  "Fix the flaky test in CI",
  "Add a health-check endpoint",
  "Write a README quick start",
] as const;

export function BoardPage({ search }: BoardPageProps) {
  const { project, now, stream: streamBase, repo, base } = query(search);
  const link = useDaemonLink();
  const linkRef = useRef(link);
  linkRef.current = link;
  const [board, setBoard] = useState<BoardResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [stream, setStream] = useState<"connecting" | "open" | "closed">("connecting");
  const [streamCount, setStreamCount] = useState(0);
  const [streamed, setStreamed] = useState<Record<string, string>>({});
  const [registered, setRegistered] = useState<RegisteredAgent[]>([]);
  const agents = board ? registered : [];
  const [auditOpen, setAuditOpen] = useState(false);
  const opened = readRoute({
    pathname: window.location.pathname,
    hash: window.location.hash,
    search: window.location.search,
  });
  const hashMode = opened.hashMode;
  const [selected, setSelected] = useState<string | null>(opened.kind === "board" ? opened.cardId : null);
  const [ideaOpen, setIdeaOpen] = useState(false);
  const [ideaTitle, setIdeaTitle] = useState("");
  const [ideaHarness, setIdeaHarness] = useState<TaskSelectionResult | null>(null);
  const [commandError, setCommandError] = useState<string | null>(null);

  useEffect(() => {
    const trimmed = ideaTitle.trim();
    if (!ideaOpen || trimmed.length < 3) {
      setIdeaHarness(null);
      return;
    }
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      void selectHarnessForTask(
        project,
        { title: trimmed, lane: "ready" },
        controller.signal,
      ).then((result) => {
        if (result) setIdeaHarness(result);
      });
    }, 180);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [ideaOpen, ideaTitle, project]);
  const [factoryError, setFactoryError] = useState<{ id: string; message: string } | null>(null);
  const [searchActive, setSearchActive] = useState(false);
  const [matchIds, setMatchIds] = useState<string[]>([]);
  const [queueOpen, setQueueOpen] = useState(false);
  const [dragging, setDragging] = useState<DragPayload | null>(null);
  const [hoverLane, setHoverLane] = useState<string | null>(null);
  const [proposal, setProposal] = useState<LaneProposal | null>(null);
  const [dragNotice, setDragNotice] = useState<{ cardId: string; outcome: string; message: string } | null>(
    null,
  );
  const [kbFocus, setKbFocus] = useState<FocusPoint | null>(null);
  const [focusGen, setFocusGen] = useState(0);
  const [helpOpen, setHelpOpen] = useState(false);
  const [inspectorKey, setInspectorKey] = useState(0);
  const [answerError, setAnswerError] = useState<{ id: string; message: string } | null>(null);
  const [replyDrafts, setReplyDrafts] = useState<Record<string, string>>({});
  const [viewMode, setViewMode] = useState<BoardViewMode>(() =>
    parseBoardViewMode(new URLSearchParams(search).get("view")),
  );
  const [triage, setTriage] = useState<TriageFilter>("all");
  const [agentFilter, setAgentFilter] = useState<string | null>(null);

  useEffect(() => {
    const next = parseBoardViewMode(new URLSearchParams(search).get("view"));
    setViewMode(next);
  }, [search]);

  const selectViewMode = useCallback(
    (next: BoardViewMode) => {
      setViewMode(next);
      if (!hashMode && typeof window !== "undefined") {
        const params = new URLSearchParams(window.location.search);
        if (next === "board") params.delete("view");
        else params.set("view", next);
        const qs = params.toString();
        const nextUrl = qs ? `${window.location.pathname}?${qs}` : window.location.pathname;
        window.history.replaceState(null, "", nextUrl);
        window.dispatchEvent(new CustomEvent("jarvis-board-view"));
      }
    },
    [hashMode],
  );

  const requestId = useRef(0);
  const dragRef = useRef<DragPayload | null>(null);
  const positions = useRef(new Map<string, DOMRect>());
  const reload = useCallback(async () => {
    const id = ++requestId.current;
    try {
      const response = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/board?t=${Date.now()}`,
        { cache: "no-store" },
      );
      if (id !== requestId.current) return;
      if (!response.ok) {
        setError(`board request failed: ${response.status}`);
        return;
      }
      const body = (await response.json()) as BoardResponse;
      if (id !== requestId.current) return;
      setBoard(body);
      setError(null);
    } catch (err) {
      if (id !== requestId.current) return;
      setError(err instanceof Error ? err.message : "board request failed");
    }
  }, [project]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const writeCard = useCallback(
    (cardId: string | null) => {
      setSelected(cardId);
      const href = cardHistoryUrl({ search, cardId, hashMode });
      const current = hashMode
        ? window.location.hash
        : `${window.location.pathname}${window.location.search}`;
      if (current === href || safeDecode(current) === safeDecode(href)) return;
      window.history.pushState({ cardId }, "", href);
    },
    [hashMode, search],
  );

  useEffect(() => {
    const sync = () => {
      const next = readRoute({
        pathname: window.location.pathname,
        hash: window.location.hash,
        search: window.location.search,
      });
      setSelected(next.kind === "board" ? next.cardId : null);
    };
    window.addEventListener("popstate", sync);
    return () => window.removeEventListener("popstate", sync);
  }, []);

  useEffect(() => {
    const onSelectFromRail = (event: Event) => {
      const detail = (event as CustomEvent<{ cardId?: string }>).detail;
      if (detail?.cardId) writeCard(detail.cardId);
    };
    window.addEventListener("jarvis-select-card", onSelectFromRail);
    return () => window.removeEventListener("jarvis-select-card", onSelectFromRail);
  }, [writeCard]);

  useEffect(() => {
    if (!board) return;
    const threads = board.lanes.flatMap((column) =>
      column.cards.map((card) => ({
        id: card.id,
        title: card.title,
        lane: column.lane,
        agent: card.agent_id,
        needsInput: Boolean(card.needs_input) || column.lane === "needs_you",
        blocked: Boolean(card.blocked),
      })),
    );
    window.dispatchEvent(
      new CustomEvent("jarvis-board-threads", {
        detail: { project, selected, threads },
      }),
    );
  }, [board, project, selected]);

  useEffect(() => {
    if (!selected) return;
    document
      .querySelector(`[data-card-id="${CSS.escape(selected)}"]`)
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [selected]);

  useLayoutEffect(() => {
    const duration = motionCardMs(
      getComputedStyle(document.documentElement).getPropertyValue("--motion-card"),
    );
    const nodes = document.querySelectorAll<HTMLElement>(".lanes [data-card-id]");
    nodes.forEach((node) => {
      const id = node.dataset.cardId;
      if (!id) return;
      const next = node.getBoundingClientRect();
      const prev = positions.current.get(id);
      const moved =
        prev != null && (Math.abs(prev.left - next.left) > 1 || Math.abs(prev.top - next.top) > 1);
      if (moved && prev) {
        node.dataset.lastMoveMs = String(Math.round(duration));
        if (duration > 0) {
          node.animate(
            [
              { transform: `translate(${prev.left - next.left}px, ${prev.top - next.top}px)` },
              { transform: "translate(0px, 0px)" },
            ],
            { duration, easing: "ease-out" },
          );
          node.dataset.lastMoveAnim = "yes";
        } else {
          delete node.dataset.lastMoveAnim;
        }
      }
      positions.current.set(id, next);
    });
  }, [board]);

  useEffect(() => {
    let cancelled = false;
    void fetch("/v1/agents", { cache: "no-store" })
      .then(async (response) => {
        if (!response.ok) return;
        const body = (await response.json()) as { agents?: RegisteredAgent[] };
        if (!cancelled) setRegistered(body.agents ?? []);
      })
      .catch(() => {
        if (!cancelled) setRegistered([]);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const approveMerge = useCallback(
    async (cardId: string) => {
      setError(null);
      try {
        const response = await fetch(`/v1/cards/${encodeURIComponent(cardId)}/merge`, {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ project_id: project, by: "tony" }),
        });
        if (!response.ok) {
          setError(await response.text());
        }
        await reload();
      } catch (err) {
        setError(err instanceof Error ? err.message : "merge request failed");
      }
    },
    [project, reload],
  );

  const requestReview = useCallback(
    async (cardId: string) => {
      setError(null);
      try {
        const response = await fetch(`/v1/cards/${encodeURIComponent(cardId)}/review`, {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ project_id: project }),
        });
        if (!response.ok) {
          const text = await response.text();
          setError(text);
        } else {
          await reload();
        }
      } catch (err) {
        setError(err instanceof Error ? err.message : "review request failed");
      }
    },
    [project, reload],
  );

  useEffect(() => {
    const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    const socketUrl = streamBase
      ? `${streamBase.replace(/\/$/, "")}/v1/events/stream`
      : `${protocol}//${window.location.host}/v1/events/stream`;
    const socket = new WebSocket(socketUrl);
    let intentional = false;
    socket.onopen = () => {
      linkRef.current.noteStreamOpen();
      setStream("open");
      void reload();
    };
    socket.onclose = () => {
      if (intentional) return;
      setStream("closed");
      linkRef.current.noteStreamClosed();
    };
    socket.onmessage = (message) => {
      const text = typeof message.data === "string" ? message.data : "";
      try {
        const event = JSON.parse(text) as {
          card_id?: string;
          kind?: { type?: string; reason?: string };
        };
        if (event.card_id && event.kind?.reason) {
          const cardId = event.card_id;
          const reason = event.kind.reason;
          setStreamed((current) => ({ ...current, [cardId]: reason }));
        }
      } catch {
        // A rejection frame is not a board event. The refetch still runs.
      }
      setStreamCount((count) => count + 1);
      void reload();
    };
    return () => {
      intentional = true;
      socket.close();
    };
  }, [reload, streamBase, link.epoch]);

  const sendCommand = useCallback(
    async (body: Record<string, unknown>) => {
      const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/commands`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ org_id: "amaris", ...body }),
      });
      const payload = (await response.json().catch(() => ({}))) as { error?: string };
      if (!response.ok) {
        setCommandError(payload.error ?? response.statusText);
        return false;
      }
      setCommandError(null);
      await reload();
      return true;
    },
    [project, reload],
  );

  const clearDrag = useCallback(() => {
    dragRef.current = null;
    setDragging(null);
    setHoverLane(null);
  }, []);

  const applyLaneDrop = useCallback(
    async (cardId: string, fromLane: string, toLane: string) => {
      const decision = laneDrag(fromLane, toLane);
      if (decision.outcome === "stay") return;
      if (decision.outcome === "command") {
        setDragNotice(null);
        setProposal(null);
        await sendCommand(
          decision.action === "drop"
            ? { action: "drop", card_id: cardId, reason: "dropped" }
            : { action: "ready", card_id: cardId },
        );
        return;
      }
      const message = laneDragNotice(decision);
      setProposal(null);
      setDragNotice({ cardId, outcome: decision.outcome, message: message ?? "" });
      if (decision.outcome === "needs_spec") {
        setSelected(cardId);
        queueMicrotask(() => {
          document.querySelector<HTMLInputElement>(`[data-spec-ref="${CSS.escape(cardId)}"]`)?.focus();
        });
      }
    },
    [sendCommand],
  );

  const startAgent = useCallback(
    async (cardId: string, agentId: "claude-code" | "codex") => {
      const response = await fetch(`/v1/cards/${encodeURIComponent(cardId)}/start`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          agent_id: agentId,
          project_id: project,
          org_id: "amaris",
          repo_id: "repo",
          repo_path: repo,
          slug: cardId,
          base_commit: base,
        }),
      });
      if (!response.ok) {
        setCommandError(await response.text());
        return;
      }
      setCommandError(null);
    },
    [base, project, repo],
  );

  const answerCard = useCallback(
    async (cardId: string, action: "approve" | "deny" | "reply", text = "") => {
      try {
        const response = await fetch(`/v1/cards/${encodeURIComponent(cardId)}/answer`, {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            project_id: project,
            action,
            text,
          }),
        });
        const payload = (await response.json().catch(() => ({}))) as { error?: string };
        if (!response.ok) {
          setAnswerError({ id: cardId, message: payload.error ?? response.statusText });
          return;
        }
        setAnswerError(null);
        if (action === "reply") {
          setReplyDrafts((current) => ({ ...current, [cardId]: "" }));
        }
        await reload();
      } catch (err) {
        setAnswerError({
          id: cardId,
          message: err instanceof Error ? err.message : "answer request failed",
        });
      }
    },
    [project, reload],
  );

  const boardRef = useRef(board);
  const kbRef = useRef(kbFocus);
  const helpRef = useRef(helpOpen);
  const ideaRef = useRef(ideaOpen);
  const selectedRef = useRef(selected);
  boardRef.current = board;
  kbRef.current = kbFocus;
  helpRef.current = helpOpen;
  ideaRef.current = ideaOpen;
  selectedRef.current = selected;

  const returnFocus = useCallback(() => {
    setFocusGen((current) => current + 1);
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const columns = columnsFromBoard(boardRef.current?.lanes);
      const target = readKeyTarget(event.target);
      const command = commandForKey(
        {
          key: event.key,
          metaKey: event.metaKey,
          ctrlKey: event.ctrlKey,
          altKey: event.altKey,
          shiftKey: event.shiftKey,
          typing: target.typing,
          terminal: target.terminal,
          nativeControl: target.nativeControl,
          inInspector: target.inInspector,
          helpOpen: helpRef.current,
        },
        columns,
        focusFromActive(kbRef.current),
      );
      if (command.type === "none") return;
      event.preventDefault();
      if (command.type === "focus") {
        setKbFocus(command.point);
        setFocusGen((current) => current + 1);
        return;
      }
      if (command.type === "open-card") {
        const lane = columns.find((column) => column.cardIds.includes(command.cardId))?.lane;
        setSelected(command.cardId);
        if (lane) setKbFocus({ lane, cardId: command.cardId });
        setInspectorKey((current) => current + 1);
        return;
      }
      if (command.type === "new-idea") {
        setIdeaOpen(true);
        return;
      }
      if (command.type === "toggle-audit") {
        setAuditOpen((open) => !open);
        return;
      }
      if (command.type === "toggle-help") {
        setHelpOpen((open) => !open);
        return;
      }
      if (helpRef.current) {
        setHelpOpen(false);
        returnFocus();
        return;
      }
      if (ideaRef.current) {
        setIdeaOpen(false);
        returnFocus();
        return;
      }
      if (selectedRef.current) {
        setSelected(null);
        returnFocus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [returnFocus]);

  useEffect(() => {
    if (!ideaOpen) return;
    document.querySelector<HTMLInputElement>("[data-idea-title]")?.focus();
  }, [ideaOpen]);

  useEffect(() => {
    if (!helpOpen) return;
    document.querySelector<HTMLElement>("[data-shortcut-help]")?.focus();
  }, [helpOpen]);

  useEffect(() => {
    if (focusGen === 0) return;
    const point = kbRef.current;
    if (!point) return;
    const selector = point.cardId
      ? `[data-card-id="${CSS.escape(point.cardId)}"]`
      : `[data-lane-focus="${CSS.escape(point.lane)}"]`;
    const node = document.querySelector<HTMLElement>(selector);
    node?.focus({ preventScroll: true });
    node?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [focusGen]);

  useEffect(() => {
    const pending = sessionStorage.getItem("jarvis-pending-command");
    if (pending === "idea.new") setIdeaOpen(true);
    if (pending === "audit.open") setAuditOpen(true);
    const onCommand = (event: Event) => {
      const detail = (event as CustomEvent<{ id?: string }>).detail;
      if (detail?.id === "idea.new") setIdeaOpen(true);
      if (detail?.id === "audit.open") setAuditOpen(true);
    };
    window.addEventListener("jarvis-command", onCommand);
    const timer = window.setTimeout(() => sessionStorage.removeItem("jarvis-pending-command"), 0);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("jarvis-command", onCommand);
    };
  }, []);

  const nowMs = now ?? Date.now();
  const queued = board ? reviewQueue(board, agents, nowMs) : [];
  const lines = board ? formatBoardLines(board, nowMs) : "";
  const cards = board ? board.lanes.flatMap((column) => column.cards) : [];
  const matchSet = new Set(matchIds);
  const columns = columnsFromBoard(board?.lanes);
  const resolvedFocus = resolveFocus(columns, kbFocus);
  const focusKey = kbFocus ? `${kbFocus.lane}:${kbFocus.cardId ?? ""}` : "";
  const resolvedKey = resolvedFocus ? `${resolvedFocus.lane}:${resolvedFocus.cardId ?? ""}` : "";
  const selectedCard = selected ? cards.find((card) => card.id === selected) : undefined;
  const factoryLabel = board
    ? (board.factory_status ?? "factory not connected")
    : error
      ? "unavailable"
      : "Loading board…";
  const titles = Object.fromEntries(cards.map((card) => [card.id, card.title]));
  const announcement = resolvedFocus ? focusAnnouncement(resolvedFocus, titles, LANE_LABEL) : "";

  useEffect(() => {
    if (!kbFocus || !resolvedFocus || focusKey === resolvedKey) return;
    setKbFocus(resolvedFocus);
  }, [focusKey, kbFocus, resolvedFocus, resolvedKey]);

  const offline = link.state.phase === "offline" || link.state.phase === "reconnecting";
  const permalink = selected ? cardShareHref({ search, cardId: selected, hashMode }) : "";

  const filterActive = triage !== "all" || agentFilter != null;
  const cardMatchesFilter = (lane: string, card: Card): boolean => {
    if (triage === "backlog" && !BACKLOG_LANES.has(lane)) return false;
    if (triage === "needs_you" && lane !== "needs_you") return false;
    if (triage === "active" && !ACTIVE_LANES.has(lane)) return false;
    if (agentFilter && card.agent_id !== agentFilter) return false;
    return true;
  };
  const markReady = useCallback(
    (cardId: string) => {
      void sendCommand({ action: "ready", card_id: cardId });
    },
    [sendCommand],
  );
  const dropCard = useCallback(
    (cardId: string) => {
      void sendCommand({ action: "drop", card_id: cardId, reason: "dropped" });
    },
    [sendCommand],
  );
  const approveSpec = useCallback(
    (cardId: string, specRef: string, size: string, touchedPaths: string[]) => {
      void sendCommand({
        action: "spec",
        card_id: cardId,
        spec_ref: specRef,
        size,
        repo_path: repo,
        touched_paths: touchedPaths,
      });
    },
    [repo, sendCommand],
  );

  return (
    <StickyNotesProvider project={project}>
    <main className="board-page" data-board="" data-board-keys="" data-link-phase={link.state.phase}>
      <header className="topbar" data-topbar="">
        <div className="topbar-left">
          <h1>Board</h1>
          <PresenceMark />
          <div className="view-switch" role="group" aria-label="View mode" data-view-toggle="">
            {(
              [
                ["overview", "Overview"],
                ["board", "Board"],
                ["list", "List"],
                ["table", "Table"],
                ["timeline", "Timeline"],
                ["files", "Files"],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                className={viewMode === id ? "view-switch-btn view-switch-on" : "view-switch-btn"}
                data-view-mode={id}
                aria-pressed={viewMode === id}
                onClick={() => selectViewMode(id)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
        <GlobalSearch
          project={project}
          onSelect={writeCard}
          onMatches={(ids, active) => {
            setSearchActive(active);
            setMatchIds(ids);
          }}
        />
        <div className="topbar-actions">
          <button
            type="button"
            className="btn-accent"
            onClick={() => setIdeaOpen(true)}
            title="New idea (N)"
          >
            + New idea
          </button>
          <button
            type="button"
            className={queued.length > 0 ? "btn-queue-active" : undefined}
            data-review-queue-toggle=""
            data-review-queue-count={queued.length}
            aria-expanded={queueOpen}
            onClick={() => setQueueOpen((open) => !open)}
          >
            Review queue {queued.length}
          </button>
          <StickyNotesToggle />
          <LessonHook project={project} />
          <button
            type="button"
            data-audit-toggle=""
            aria-pressed={auditOpen}
            onClick={() => setAuditOpen((open) => !open)}
          >
            Audit
          </button>
          <button
            type="button"
            data-shortcut-toggle=""
            aria-pressed={helpOpen}
            title="Board shortcuts (?)"
            onClick={() => setHelpOpen((open) => !open)}
          >
            ?
          </button>
          <a data-export-board="" href={`/v1/projects/${encodeURIComponent(project)}/board/export`}>
            Export JSON
          </a>
        </div>
        <p className="stream" data-stream={stream} data-stream-count={streamCount} data-agents={agents.length}>
          {stream}
        </p>
      </header>
      <DaemonLinkBanner link={link} />
      {offline && board ? (
        <p className="offline-cache" data-projection="cached">
          {LAST_BOARD_PROJECTION}
        </p>
      ) : null}
      {offline && !board ? (
        <p className="offline-empty" data-offline-empty="">
          {NO_BOARD_PROJECTION}
        </p>
      ) : null}
      <p className="sr-only" aria-live="polite" data-focus-announcement="">
        {announcement}
      </p>
      {helpOpen ? (
        <div className="shortcut-help" role="dialog" aria-label="Board shortcuts" data-shortcut-help="" tabIndex={-1}>
          <div className="shortcut-help-head">
            <h2>Board shortcuts</h2>
            <button type="button" onClick={() => setHelpOpen(false)}>
              Close
            </button>
          </div>
          <ul>
            {BOARD_SHORTCUTS.map((row) => (
              <li key={row.keys}>
                <kbd>{row.keys}</kbd>
                <span>{row.action}</span>
              </li>
            ))}
          </ul>
          <p>Shortcuts act on this board. Cards still move only from events.</p>
        </div>
      ) : null}
      {ideaOpen ? (
        <form
          className="idea-form"
          data-new-idea=""
          onSubmit={(event) => {
            event.preventDefault();
            const cardId =
              ideaTitle
                .trim()
                .toLowerCase()
                .replace(/[^a-z0-9]+/g, "-")
                .replace(/^-|-$/g, "") || "idea";
            void sendCommand({ action: "idea", title: ideaTitle.trim(), card_id: cardId }).then((ok) => {
              if (ok) {
                setIdeaTitle("");
                setIdeaOpen(false);
              }
            });
          }}
        >
          <label>
            New idea
            <input
              data-idea-title=""
              placeholder="Describe a task or feature to build… (Enter to capture, Esc to close)"
              value={ideaTitle}
              onChange={(event) => setIdeaTitle(event.target.value)}
            />
          </label>
          {ideaHarness ? (
            <span
              className="idea-auto-harness"
              data-idea-auto-harness={ideaHarness.selected.id}
              title={ideaHarness.reasons.join(" · ")}
            >
              <span
                className={`hb-dot hb-dot-${ideaHarness.selected.accent || "blue"}`}
                aria-hidden="true"
              />
              Auto harness: <strong>{ideaHarness.selected.name}</strong>
            </span>
          ) : null}
          <button type="submit" className="btn-accent">Capture idea</button>
          <span className="idea-form-hint" aria-hidden="true">Esc to close</span>
        </form>
      ) : null}
      {error && board && link.state.phase === "online" ? <p className="status banner">{error}</p> : null}
      {commandError ? (
        <p className="banner banner-fail" data-command-error="">
          {commandError}
        </p>
      ) : null}
      {dragNotice ? (
        <p className="banner banner-fail" data-drag-refused={dragNotice.cardId} data-drag-outcome={dragNotice.outcome}>
          {dragNotice.message}
        </p>
      ) : null}
      <p className="sr-only" aria-live="polite" data-drag-live="">
        {proposal ? `${proposal.cardId} ${LANE_LABEL[proposal.lane] ?? proposal.lane}` : (dragNotice?.message ?? "")}
      </p>
      <div className="workspace-body">
        <div className="board-canvas" data-board-canvas="" aria-busy={!board && !error}>
          {viewMode === "files" ? (
            <ProjectFilesView project={project} />
          ) : board ? (
            <>
            {viewMode !== "overview" ? (
              <FleetStrip
                board={board}
                agents={agents}
                nowMs={nowMs}
                factoryLabel={factoryLabel}
                triage={triage}
                onTriage={setTriage}
                agentFilter={agentFilter}
                onAgentFilter={setAgentFilter}
                viewMode={viewMode}
              />
            ) : null}
            {queueOpen ? (
              <ReviewQueue board={board} agents={agents} nowMs={nowMs} onRequest={requestReview} />
            ) : null}
            {(viewMode === "board" || viewMode === "list") &&
            board.lanes.every((column) => column.cards.length === 0) ? (
              <div className="board-onboarding">
                <p className="empty-banner" data-empty="board">
                  No cards yet. Press N to capture an idea.
                </p>
                <div className="onboarding-actions">
                  <button type="button" className="btn-accent" onClick={() => setIdeaOpen(true)}>
                    + Capture first idea
                  </button>
                  <button
                    type="button"
                    onClick={() => window.dispatchEvent(new CustomEvent("jarvis-open-palette"))}
                  >
                    Open Command Palette
                  </button>
                </div>
                <div className="empty-templates" data-empty-templates="board">
                  <span className="empty-templates-label">Start from a template</span>
                  {BOARD_IDEA_TEMPLATES.map((template) => (
                    <button
                      key={template}
                      type="button"
                      className="empty-template"
                      data-board-template={template}
                      onClick={() => {
                        setIdeaTitle(template);
                        setIdeaOpen(true);
                      }}
                    >
                      {template}
                    </button>
                  ))}
                </div>
                <ol className="onboarding-steps">
                  <li>
                    <strong>1. Capture</strong>
                    <span>Press N to add a task card to Ideas.</span>
                  </li>
                  <li>
                    <strong>2. Spec &amp; Ready</strong>
                    <span>Attach a spec path, approve, and mark Ready.</span>
                  </li>
                  <li>
                    <strong>3. Run Fleet</strong>
                    <span>Launch Claude Code or Codex in an isolated worktree.</span>
                  </li>
                </ol>
              </div>
            ) : null}
            {viewMode === "overview" ? (
              <ProjectOverviewView
                project={project}
                board={board}
                agents={agents}
                nowMs={nowMs}
                onOpenCard={writeCard}
                onNewIdea={() => setIdeaOpen(true)}
                onSwitchView={(next) => selectViewMode(next)}
              />
            ) : viewMode === "table" ? (
              <ProjectTableView
                board={board}
                nowMs={nowMs}
                selected={selected}
                predicate={(lane, card) =>
                  cardMatchesFilter(lane, card) && (!searchActive || matchSet.has(card.id))
                }
                onOpen={writeCard}
                onAnswerCard={(cardId, action) => void answerCard(cardId, action)}
                onStartAgent={(cardId, agentId) => void startAgent(cardId, agentId)}
                onApproveMerge={(cardId) => void approveMerge(cardId)}
              />
            ) : viewMode === "timeline" ? (
              <ProjectTimelineView
                board={board}
                nowMs={nowMs}
                selected={selected}
                predicate={(lane, card) =>
                  cardMatchesFilter(lane, card) && (!searchActive || matchSet.has(card.id))
                }
                onOpen={writeCard}
              />
            ) : viewMode === "list" ? (
              <BoardListView
                board={board}
                nowMs={nowMs}
                streamed={streamed}
                selected={selected}
                searchActive={searchActive}
                matchSet={matchSet}
                triage={triage}
                agentFilter={agentFilter}
                onOpen={writeCard}
                onStartAgent={(cardId, agentId) => void startAgent(cardId, agentId)}
                onAnswerCard={(cardId, action, text) => void answerCard(cardId, action, text)}
                onMarkReady={markReady}
                onApproveMerge={(cardId) => void approveMerge(cardId)}
                onDropCard={dropCard}
              />
            ) : (
            <div className="lanes" role="region" aria-label="Board lanes" aria-describedby="board-keys-hint">
              <p id="board-keys-hint" className="sr-only">
                Arrow keys move between cards. Enter opens a card. Escape closes it. Question mark lists shortcuts.
              </p>
            {board.lanes.map((column) => {
              const longest = column.lane === "needs_you" ? longestUiWaitMs(column.cards, nowMs) : null;
              const longestText = formatUiMs(longest);
              const hinted =
                dragging && hoverLane === column.lane
                  ? (dropHint(laneDrag(dragging.fromLane, column.lane)) ?? undefined)
                  : !dragging && proposal?.lane === column.lane
                    ? (dropHint(laneDrag(proposal.fromLane, column.lane)) ?? undefined)
                    : undefined;
              const allowDrop = (event: DragEvent<HTMLElement>) => {
                if (!dragRef.current && !event.dataTransfer.types.includes("application/x-jarvis-card")) return;
                event.preventDefault();
                setHoverLane(column.lane);
              };
              return (
              <section
                key={column.lane}
                className={column.lane === "needs_you" ? "lane lane-needs" : "lane"}
                data-lane={column.lane}
                data-collapsed={column.cards.length === 0 ? "yes" : "no"}
                data-empty={column.cards.length === 0 ? "lane" : undefined}
                title={column.cards.length === 0 ? "No cards" : undefined}
                data-drop-hint={hinted}
                onDragEnter={allowDrop}
                onDragOver={allowDrop}
                onDrop={(event) => {
                  event.preventDefault();
                  const cardId =
                    event.dataTransfer.getData("application/x-jarvis-card") || dragRef.current?.cardId;
                  const fromLane =
                    event.dataTransfer.getData("application/x-jarvis-lane") || dragRef.current?.fromLane;
                  clearDrag();
                  if (!cardId || !fromLane) return;
                  void applyLaneDrop(cardId, fromLane, column.lane);
                }}
              >
                <h2>
                  <button
                    type="button"
                    className="lane-name"
                    data-lane-focus={column.lane}
                    data-kb-focus={
                      resolvedFocus?.lane === column.lane && resolvedFocus.cardId == null ? "yes" : "no"
                    }
                    tabIndex={isTabStop(columns, kbFocus, column.lane, null) ? 0 : -1}
                    aria-label={`${LANE_LABEL[column.lane] ?? column.lane} lane`}
                    onClick={() => setKbFocus({ lane: column.lane, cardId: null })}
                    onFocus={() => setKbFocus({ lane: column.lane, cardId: null })}
                  >
                    {LANE_LABEL[column.lane] ?? column.lane}
                  </button>
                  <span>{column.cards.length}</span>
                  {longestText ? (
                    <em className="lane-wait" data-longest-wait={longestText}>
                      longest {longestText}
                    </em>
                  ) : null}
                </h2>
                {hinted ? (
                  <p className="drag-preview" data-drag-preview="MOCK">
                    MOCK
                  </p>
                ) : null}
                <div className="lane-cards">
                {column.cards.map((card) => {
                  const dimmedByFilter = filterActive && !cardMatchesFilter(column.lane, card);
                  const cardMatch: "yes" | "no" | undefined = searchActive
                    ? matchSet.has(card.id)
                      ? "yes"
                      : "no"
                    : dimmedByFilter
                      ? "no"
                      : undefined;
                  return (
                    <BoardCard
                      key={card.id}
                      card={card}
                      lane={column.lane}
                      nowMs={nowMs}
                      streamed={streamed[card.id]}
                      selected={selected === card.id}
                      searchMatch={cardMatch}
                      dragging={dragging?.cardId === card.id}
                      proposed={proposal?.cardId === card.id ? proposal.lane : null}
                      tabIndex={isTabStop(columns, kbFocus, column.lane, card.id) ? 0 : -1}
                      kbFocus={resolvedFocus?.lane === column.lane && resolvedFocus.cardId === card.id}
                      href={cardShareHref({ search, cardId: card.id, hashMode })}
                      onOpen={(cardId) => {
                        writeCard(cardId);
                        setKbFocus({ lane: column.lane, cardId });
                      }}
                      onFocusCard={() => setKbFocus({ lane: column.lane, cardId: card.id })}
                      onDragStart={(event) => {
                        const payload = { cardId: card.id, fromLane: column.lane };
                        dragRef.current = payload;
                        event.dataTransfer.setData("application/x-jarvis-card", card.id);
                        event.dataTransfer.setData("application/x-jarvis-lane", column.lane);
                        event.dataTransfer.effectAllowed = "move";
                        setDragging(payload);
                      }}
                      onDragEnd={clearDrag}
                      onKeyDown={(event) => {
                        if (
                          event.key !== "ArrowRight" &&
                          event.key !== "ArrowLeft" &&
                          event.key !== "Enter" &&
                          event.key !== "Escape"
                        ) {
                          return;
                        }
                        event.preventDefault();
                        event.stopPropagation();
                        if (event.key === "Escape") {
                          setProposal((current) => (current?.cardId === card.id ? null : current));
                          return;
                        }
                        if (event.key === "Enter") {
                          const chosen = proposal?.cardId === card.id ? proposal.lane : null;
                          if (!chosen) return;
                          void applyLaneDrop(card.id, column.lane, chosen);
                          return;
                        }
                        const next = proposeLane(
                          board.lanes.map((item) => item.lane),
                          column.lane,
                          proposal?.cardId === card.id ? proposal.lane : null,
                          event.key === "ArrowRight" ? 1 : -1,
                        );
                        setProposal({ cardId: card.id, fromLane: column.lane, lane: next });
                      }}
                    >
                      <div className="card-actions" onClick={(event) => event.stopPropagation()}>
                        {column.lane === "review" ? (
                          <ReviewButton card={card} agents={agents} onRequest={requestReview} />
                        ) : null}
                        {column.lane === "ideas" ? (
                          <div className="idea-spec-grid">
                            <div className="idea-spec-row">
                              <input data-spec-ref={card.id} placeholder="openspec/changes/…" />
                              <select data-spec-size={card.id} defaultValue="M" aria-label="Task size">
                                <option>S</option>
                                <option>M</option>
                                <option>L</option>
                              </select>
                            </div>
                            <input
                              data-touched-paths={card.id}
                              placeholder="Touched paths (src/a.rs, src/b.rs)"
                              aria-label="Touched paths"
                            />
                            <div className="idea-spec-buttons">
                              <button
                                type="button"
                                className="btn-accent"
                                data-approve-spec={card.id}
                                onClick={() => {
                                  const spec = document.querySelector<HTMLInputElement>(
                                    `[data-spec-ref="${card.id}"]`,
                                  )?.value;
                                  const size = document.querySelector<HTMLSelectElement>(
                                    `[data-spec-size="${card.id}"]`,
                                  )?.value;
                                  const touched = document.querySelector<HTMLInputElement>(
                                    `[data-touched-paths="${card.id}"]`,
                                  )?.value;
                                  const touched_paths = (touched ?? "")
                                    .split(/[\s,]+/)
                                    .map((path) => path.trim())
                                    .filter((path) => path.length > 0);
                                  void sendCommand({
                                    action: "spec",
                                    card_id: card.id,
                                    spec_ref: spec,
                                    size,
                                    repo_path: repo,
                                    touched_paths,
                                  });
                                }}
                              >
                                Approve spec
                              </button>
                              <button
                                type="button"
                                className="btn-ghost-danger"
                                data-drop={card.id}
                                onClick={() => void sendCommand({ action: "drop", card_id: card.id, reason: "dropped" })}
                              >
                                Drop
                              </button>
                            </div>
                          </div>
                        ) : null}
                        {column.lane === "specced" ? (
                          <button
                            type="button"
                            className="btn-accent"
                            data-mark-ready={card.id}
                            onClick={() => void sendCommand({ action: "ready", card_id: card.id })}
                          >
                            Mark ready
                          </button>
                        ) : null}
                        {board.factory_tickets?.find((ticket) => ticket.id === card.id) ? (
                          <form
                            onSubmit={(event) => {
                              event.preventDefault();
                              const status = document.querySelector<HTMLInputElement>(
                                `[data-factory-status-value="${card.id}"]`,
                              )?.value;
                              const version = board.factory_tickets?.find((ticket) => ticket.id === card.id)
                                ?.version;
                              void fetch(`/v1/factory/tickets/${encodeURIComponent(card.id)}/status`, {
                                method: "POST",
                                headers: { "content-type": "application/json" },
                                body: JSON.stringify({
                                  org_id: "amaris",
                                  project_id: project,
                                  version,
                                  status,
                                }),
                              }).then(async (response) => {
                                if (!response.ok) {
                                  const payload = (await response.json().catch(() => ({}))) as { error?: string };
                                  setFactoryError({
                                    id: card.id,
                                    message: payload.error ?? "changed elsewhere, reload",
                                  });
                                  return;
                                }
                                setFactoryError(null);
                                void reload();
                              });
                            }}
                          >
                            <input data-factory-status-value={card.id} defaultValue="ready" />
                            <button type="submit" data-factory-write={card.id}>
                              Update status
                            </button>
                            {factoryError?.id === card.id ? (
                              <p data-factory-error="">{factoryError.message}</p>
                            ) : null}
                          </form>
                        ) : null}
                        {column.lane === "ready" ? (
                          <>
                            <button
                              type="button"
                              className="btn-accent"
                              data-start-claude={card.id}
                              onClick={() => void startAgent(card.id, "claude-code")}
                            >
                              Start Claude Code
                            </button>
                            <button
                              type="button"
                              data-start-codex={card.id}
                              onClick={() => void startAgent(card.id, "codex")}
                            >
                              Start Codex
                            </button>
                          </>
                        ) : null}
                        {column.lane === "needs_you" ? (
                          <div className="needs-answer" data-needs-answer={card.id}>
                            <div className="needs-answer-buttons">
                              <button
                                type="button"
                                className="btn-pass"
                                data-answer-approve={card.id}
                                onClick={() => void answerCard(card.id, "approve")}
                              >
                                Approve
                              </button>
                              <button
                                type="button"
                                className="btn-fail"
                                data-answer-deny={card.id}
                                onClick={() => void answerCard(card.id, "deny")}
                              >
                                Deny
                              </button>
                            </div>
                            <form
                              className="needs-reply-form"
                              onSubmit={(event) => {
                                event.preventDefault();
                                const draft = (replyDrafts[card.id] ?? "").trim();
                                if (!draft) return;
                                void answerCard(card.id, "reply", draft);
                              }}
                            >
                              <input
                                type="text"
                                data-answer-input={card.id}
                                aria-label={`Reply to ${card.title}`}
                                placeholder="Reply to agent…"
                                value={replyDrafts[card.id] ?? ""}
                                onChange={(event) =>
                                  setReplyDrafts((current) => ({
                                    ...current,
                                    [card.id]: event.target.value,
                                  }))
                                }
                              />
                              <button type="submit" data-answer-reply={card.id}>
                                Reply
                              </button>
                            </form>
                            {answerError?.id === card.id ? (
                              <span
                                className="needs-answer-error"
                                role="alert"
                                data-answer-error={card.id}
                              >
                                {answerError.message}
                              </span>
                            ) : null}
                          </div>
                        ) : null}
                        {column.lane === "ready_to_merge" && card.ci_passed === true ? (
                          <button
                            type="button"
                            className="btn-pass"
                            data-approve-merge={card.id}
                            onClick={() => void approveMerge(card.id)}
                          >
                            Approve merge
                          </button>
                        ) : null}
                      </div>
                    </BoardCard>
                  );
                })}
                </div>
              </section>
              );
            })}
          </div>
            )}
          {auditOpen ? (
            <aside className="panel audit" data-audit="open" data-panel="audit">
              <h2>Audit</h2>
              {board.rejected.length === 0 ? <p>No rejected events</p> : null}
              {board.rejected.map((row) => (
                <p key={row.event_id} data-event-id={row.event_id} data-rejection={reasonLabel(row.reason)}>
                  <time dateTime={new Date(row.ts_ms).toISOString()} data-time={row.ts_ms}>
                    {row.ts_ms}
                  </time>
                  <span data-card={row.card_id}>{row.card_id}</span>
                  <span data-event-type={row.event_type}>{row.event_type}</span>
                  <span>{reasonLabel(row.reason)}</span>
                </p>
              ))}
            </aside>
          ) : null}
          {viewMode === "board" || viewMode === "list" ? (
            <>
              <div className="intel-dock" data-intel-dock="">
                <MergePanel cards={cards} />
                <FactoryMergePanel
                  status={board.factory_status ?? "factory not connected"}
                  tickets={board.factory_tickets ?? []}
                  cards={cards}
                />
              </div>
              <section className="panel projection" data-panel="projection">
                <h2>Event projection</h2>
                <pre className="board-lines" data-board-lines="">
                  {lines}
                </pre>
              </section>
            </>
          ) : null}
            </>
          ) : error ? (
            <div className="board-state-wrap">
              <p className="status-pill" data-factory-status={factoryLabel}>
                {factoryLabel}
              </p>
              <p className="empty-banner" data-empty="board">
                The board did not load. {error}
              </p>
            </div>
          ) : (
            <div className="board-state-wrap">
              <p className="status-pill" data-factory-status={factoryLabel}>
                {factoryLabel}
              </p>
              <p className="muted loading" data-loading="board" role="status">
                Loading board…
              </p>
            </div>
          )}
          <StickyNotesLayer />
        </div>
        {selected && selectedCard ? (
          <Inspector
            cardId={selected}
            card={selectedCard}
            project={project}
            streamBase={streamBase}
            focusToken={inspectorKey}
            onClose={() => {
              writeCard(null);
              returnFocus();
            }}
            onSelectCard={writeCard}
            onStartAgent={(cardId, agentId) => void startAgent(cardId, agentId)}
            onAnswerCard={(cardId, action, text) => void answerCard(cardId, action, text)}
            onMarkReady={markReady}
            onApproveMerge={(cardId) => void approveMerge(cardId)}
            onApproveSpec={approveSpec}
            onDropCard={dropCard}
            intel={intelOf(selectedCard)}
            permalink={permalink}
          />
        ) : selected && board ? (
          <aside className="inspector" data-inspector={selected} data-card-missing="yes" data-panel="inspector">
            <header className="panel-header">
              <h2>{selected}</h2>
              <button type="button" onClick={() => writeCard(null)}>
                Close
              </button>
            </header>
            <p className="card-missing" data-card-missing-reason="">
              This card is not on the board.
            </p>
            <a className="card-permalink" data-card-permalink="" href={permalink}>
              {permalink}
            </a>
          </aside>
        ) : selected && !error ? (
          <aside className="inspector" data-inspector={selected} data-card-route-state="loading" data-panel="inspector">
            <p className="muted loading">Loading board…</p>
          </aside>
        ) : (
          <aside className="inspector inspector-rest" data-panel="inspector">
            <p data-empty="inspector">Select a card</p>
          </aside>
        )}
      </div>
    </main>
    </StickyNotesProvider>
  );
}
