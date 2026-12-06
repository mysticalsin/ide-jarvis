import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { cardTone, fleetRoster, laneCount, longestWaitMs } from "./fleet";
import {
  familyLabel,
  formatBoardLines,
  formatMs,
  inLaneMs,
  intelOf,
  LANE_LABEL,
  lastMessage,
  reasonLabel,
} from "./format";
import { cardHistoryUrl, cardShareHref, readRoute } from "../routes";
import { Inspector } from "./Inspector";
import { LessonHook } from "../lessons/LessonHook";
import { FactoryMergePanel, MergePanel, SignalRow } from "./MergeIntel";
import { StickyNotesLayer, StickyNotesProvider, StickyNotesToggle } from "./StickyNotes";
import type { BoardResponse, Card } from "./types";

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

function FleetStrip({
  board,
  agents,
  nowMs,
  project,
}: {
  board: BoardResponse;
  agents: RegisteredAgent[];
  nowMs: number;
  project: string;
}) {
  const needs = laneCount(board, "needs_you");
  const working = laneCount(board, "working");
  const review = laneCount(board, "review");
  const ready = laneCount(board, "ready_to_merge");
  const needsCards = board.lanes.find((column) => column.lane === "needs_you")?.cards ?? [];
  const longest = longestWaitMs(needsCards, nowMs);
  const active = [
    ["needs_you", needs, "Needs you"],
    ["working", working, "Working"],
    ["review", review, "In review"],
    ["ready_to_merge", ready, "Ready to merge"],
  ] as const;
  const roster = fleetRoster(board, agents);

  return (
    <div className="fleet" data-fleet="">
      <LessonHook project={project} />
      {active.map(([lane, count, label]) => {
        const wait = lane === "needs_you" && longest != null ? ` · ${formatMs(longest)}` : "";
        return (
          <button
            key={lane}
            type="button"
            className={lane === "needs_you" && count > 0 ? "pill pill-wait" : "pill"}
            data-fleet-lane={lane}
            data-fleet-needs={lane === "needs_you" ? needs : undefined}
            data-fleet-working={lane === "working" ? working : undefined}
            data-fleet-longest={lane === "needs_you" ? (longest == null ? "" : formatMs(longest)) : undefined}
            onClick={() => focusLane(lane)}
          >
            {label} {count}
            {wait}
          </button>
        );
      })}
      <p className="roster" data-fleet-agents={roster.map((agent) => agent.id).join(",")}>
        {roster.length === 0 ? "No agents" : null}
        {roster.map((agent) => (
          <span key={agent.id} data-fleet-agent={agent.id} data-fleet-family={agent.family} data-fleet-state={agent.lane}>
            {agent.id}
            <span>{agent.family === "—" ? "" : ` ${agent.family}`}</span>
          </span>
        ))}
      </p>
    </div>
  );
}

function BoardCard({
  card,
  lane,
  nowMs,
  streamed,
  selected,
  href,
  onOpen,
  children,
}: {
  card: Card;
  lane: string;
  nowMs: number;
  streamed: string | undefined;
  selected: boolean;
  href: string;
  onOpen: (cardId: string) => void;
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
  const waited = formatMs(inLaneMs(card, nowMs));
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
      onClickCapture={(event) => {
        const target = event.target;
        if (target instanceof HTMLElement && target.closest("a, button, input, select, textarea, form")) return;
        onOpen(card.id);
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
        <span className="wait-badge" data-in-lane={waited} data-wait={waited}>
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
      {children}
      <SignalRow cardId={card.id} intel={intelOf(card)} />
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

export function BoardPage({ search }: BoardPageProps) {
  const { project, now, stream: streamBase, repo, base } = query(search);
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
  const [commandError, setCommandError] = useState<string | null>(null);
  const [factoryError, setFactoryError] = useState<{ id: string; message: string } | null>(null);

  const requestId = useRef(0);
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
    if (!selected) return;
    document
      .querySelector(`[data-card-id="${CSS.escape(selected)}"]`)
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [selected]);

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
    socket.onopen = () => {
      setStream("open");
      void reload();
    };
    socket.onclose = () => setStream("closed");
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
    return () => socket.close();
  }, [reload, streamBase]);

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

  const startClaude = useCallback(
    async (cardId: string) => {
      const response = await fetch(`/v1/cards/${encodeURIComponent(cardId)}/start`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          agent_id: "claude-code",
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

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() !== "n" || event.metaKey || event.ctrlKey || event.altKey) return;
      if (event.target instanceof HTMLElement && event.target.closest("input, textarea, select")) return;
      event.preventDefault();
      setIdeaOpen(true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const nowMs = now ?? Date.now();
  const lines = board ? formatBoardLines(board, nowMs) : "";
  const cards = board ? board.lanes.flatMap((column) => column.cards) : [];
  const selectedCard = selected ? cards.find((card) => card.id === selected) : undefined;
  const factoryLabel = board
    ? (board.factory_status ?? "factory not connected")
    : error
      ? "unavailable"
      : "Loading board…";
  const permalink = selected ? cardShareHref({ search, cardId: selected, hashMode }) : "";

  return (
    <StickyNotesProvider project={project}>
    <main className="board-page" data-board="">
      <header className="topbar" data-topbar="">
        <h1>Board</h1>
        <a href={`/factory?project=${encodeURIComponent(project)}`}>Factory</a>
        <a href="/control-room">Control Room</a>
        <LessonHook project={project} />
        <p className="status-pill" data-factory-status={factoryLabel}>
          {factoryLabel}
        </p>
        <button type="button" onClick={() => setIdeaOpen(true)} title="New idea (N)">
          New idea
        </button>
        <StickyNotesToggle />
        <button
          type="button"
          data-audit-toggle=""
          aria-pressed={auditOpen}
          onClick={() => setAuditOpen((open) => !open)}
        >
          Audit
        </button>
        <a data-export-board="" href={`/v1/projects/${encodeURIComponent(project)}/board/export`}>
          Export JSON
        </a>
        <p className="stream" data-stream={stream} data-stream-count={streamCount} data-agents={agents.length}>
          {project} · event stream {stream}
        </p>
      </header>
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
              value={ideaTitle}
              onChange={(event) => setIdeaTitle(event.target.value)}
            />
          </label>
          <button type="submit">Capture idea</button>
        </form>
      ) : null}
      {error && board ? <p className="status banner">{error}</p> : null}
      {commandError ? (
        <p className="banner banner-fail" data-command-error="">
          {commandError}
        </p>
      ) : null}
      <div className="workspace-body">
        <div className="board-canvas" data-board-canvas="" aria-busy={!board && !error}>
          {board ? (
            <>
            <FleetStrip board={board} agents={agents} nowMs={nowMs} project={project} />
            <MergePanel cards={cards} />
            <FactoryMergePanel
              status={board.factory_status ?? "factory not connected"}
              tickets={board.factory_tickets ?? []}
              cards={cards}
            />
            {board.lanes.every((column) => column.cards.length === 0) ? (
              <p className="empty-banner" data-empty="board">
                No cards yet. Press N to capture an idea.
              </p>
            ) : null}
            <div className="lanes">
            {board.lanes.map((column) => {
              const longest = column.lane === "needs_you" ? longestWaitMs(column.cards, nowMs) : null;
              return (
              <section
                key={column.lane}
                className={column.lane === "needs_you" ? "lane lane-needs" : "lane"}
                data-lane={column.lane}
                data-collapsed={column.cards.length === 0 ? "yes" : "no"}
                data-empty={column.cards.length === 0 ? "lane" : undefined}
                title={column.cards.length === 0 ? "No cards" : undefined}
              >
                <h2>
                  {LANE_LABEL[column.lane] ?? column.lane}
                  <span>{column.cards.length}</span>
                  {longest != null ? (
                    <em className="lane-wait" data-longest-wait={formatMs(longest)}>
                      longest {formatMs(longest)}
                    </em>
                  ) : null}
                </h2>
                <div className="lane-cards">
                {column.cards.map((card) => (
                    <BoardCard
                      key={card.id}
                      card={card}
                      lane={column.lane}
                      nowMs={nowMs}
                      streamed={streamed[card.id]}
                      selected={selected === card.id}
                      href={cardShareHref({ search, cardId: card.id, hashMode })}
                      onOpen={writeCard}
                    >
                      <div className="card-actions" onClick={(event) => event.stopPropagation()}>
                        {column.lane === "review" ? (
                          <ReviewButton card={card} agents={agents} onRequest={requestReview} />
                        ) : null}
                        {column.lane === "ideas" ? (
                          <>
                            <button
                              type="button"
                              data-drop={card.id}
                              onClick={() => void sendCommand({ action: "drop", card_id: card.id, reason: "dropped" })}
                            >
                              Drop
                            </button>
                            <input data-spec-ref={card.id} placeholder="openspec/changes/…" />
                            <input
                              data-touched-paths={card.id}
                              placeholder="src/a.rs, src/b.rs"
                              aria-label="Touched paths"
                            />
                            <select data-spec-size={card.id} defaultValue="M">
                              <option>S</option>
                              <option>M</option>
                              <option>L</option>
                            </select>
                            <button
                              type="button"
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
                          </>
                        ) : null}
                        {column.lane === "specced" ? (
                          <button
                            type="button"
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
                          <button
                            type="button"
                            data-start-claude={card.id}
                            onClick={() => void startClaude(card.id)}
                          >
                            Start Claude Code
                          </button>
                        ) : null}
                        {column.lane === "ready_to_merge" && card.ci_passed === true ? (
                          <button
                            type="button"
                            data-approve-merge={card.id}
                            onClick={() => void approveMerge(card.id)}
                          >
                            Approve merge
                          </button>
                        ) : null}
                      </div>
                    </BoardCard>
                ))}
                </div>
              </section>
              );
            })}
          </div>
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
          <section className="panel projection" data-panel="projection">
            <h2>Event projection</h2>
            <pre className="board-lines" data-board-lines="">
              {lines}
            </pre>
          </section>
            </>
          ) : error ? (
            <p className="empty-banner" data-empty="board">
              The board did not load. {error}
            </p>
          ) : (
            <p className="muted loading" data-loading="board" role="status">
              Loading board…
            </p>
          )}
          <StickyNotesLayer />
        </div>
        {selected && selectedCard ? (
          <Inspector
            cardId={selected}
            project={project}
            streamBase={streamBase}
            onClose={() => writeCard(null)}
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
