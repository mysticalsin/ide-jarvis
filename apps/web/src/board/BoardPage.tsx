import { useCallback, useEffect, useRef, useState } from "react";
import {
  familyLabel,
  formatBoardLines,
  formatMs,
  inLaneMs,
  LANE_LABEL,
  lastMessage,
  reasonLabel,
} from "./format";
import { Inspector } from "./Inspector";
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

function query(search: string): { project: string; now: number | null; stream: string | null } {
  const params = new URLSearchParams(search);
  const project = params.get("project") || "jarvis";
  const stream = params.get("stream");
  const nowRaw = params.get("now");
  if (nowRaw == null || nowRaw === "") return { project, now: null, stream };
  const now = Number(nowRaw);
  return { project, now: Number.isFinite(now) ? now : null, stream };
}

export function BoardPage({ search }: BoardPageProps) {
  const { project, now, stream: streamBase } = query(search);
  const [board, setBoard] = useState<BoardResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [stream, setStream] = useState<"connecting" | "open" | "closed">("connecting");
  const [streamCount, setStreamCount] = useState(0);
  const [streamed, setStreamed] = useState<Record<string, string>>({});
  const [agents, setAgents] = useState<RegisteredAgent[]>([]);
  const [auditOpen, setAuditOpen] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);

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

  useEffect(() => {
    let cancelled = false;
    void fetch("/v1/agents", { cache: "no-store" })
      .then(async (response) => {
        if (!response.ok) return;
        const body = (await response.json()) as { agents?: RegisteredAgent[] };
        if (!cancelled) setAgents(body.agents ?? []);
      })
      .catch(() => {
        if (!cancelled) setAgents([]);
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

  const nowMs = now ?? Date.now();
  const lines = board ? formatBoardLines(board, nowMs) : "";

  return (
    <main className="board-page">
      <header className="board-bar">
        <a href="/">Jarvis</a>
        <h1>Board</h1>
        <button type="button" data-audit-toggle="" onClick={() => setAuditOpen((open) => !open)}>
          Audit
        </button>
        <p
          className="muted"
          data-stream={stream}
          data-stream-count={streamCount}
          data-agents={agents.length}
        >
          {project} · event stream {stream}
        </p>
      </header>
      {error ? <p className="status">{error}</p> : null}
      {board ? (
        <>
          <div className="lanes">
            {board.lanes.map((column) => (
              <section
                key={column.lane}
                className={column.lane === "needs_you" ? "lane lane-needs" : "lane"}
                data-lane={column.lane}
              >
                <h2>
                  {LANE_LABEL[column.lane] ?? column.lane}
                  <span>{column.cards.length}</span>
                </h2>
                {column.cards.map((card) => {
                  const etaLane =
                    column.lane === "working" || column.lane === "review" || column.lane === "qa";
                  const eta = card.eta
                    ? `p50 ${formatMs(card.eta.p50_ms)} p80 ${formatMs(card.eta.p80_ms)}`
                    : "not enough history";
                  const etaTitle = !etaLane
                    ? undefined
                    : card.eta
                      ? `${card.eta.samples} samples. Waiting-on-you time is excluded.`
                      : "not enough history. Waiting-on-you time is excluded.";
                  return (
                    <article
                      key={card.id}
                      className="card"
                      data-card-id={card.id}
                      onClick={() => setSelected(card.id)}
                    >
                      <h3 data-title={card.title}>{card.title}</h3>
                      <p data-agent={card.agent_id ?? ""}>Agent {card.agent_id ?? "—"}</p>
                      <p data-family={familyLabel(card.author_family)}>
                        Family {familyLabel(card.author_family)}
                      </p>
                      <p data-branch={card.branch ?? ""}>Branch {card.branch ?? "—"}</p>
                      <p data-in-lane={formatMs(inLaneMs(card, nowMs))}>
                        Time in lane {formatMs(inLaneMs(card, nowMs))}
                      </p>
                      <p data-last-message={lastMessage(card, streamed[card.id])}>
                        Last message {lastMessage(card, streamed[card.id])}
                      </p>
                      <p data-gate-failures={card.gate_failures}>Gate failures {card.gate_failures}</p>
                      <p data-eta={eta} title={etaTitle}>
                        ETA {eta}
                      </p>
                      {card.blocked ? <p data-blocked={card.blocked}>{card.blocked}</p> : null}
                      {column.lane === "review" ? (
                        <ReviewButton
                          card={card}
                          agents={agents}
                          onRequest={requestReview}
                        />
                      ) : null}
                      {column.lane === "ready_to_merge" && card.ci_passed === true ? (
                        <button
                          type="button"
                          data-approve-merge={card.id}
                          onClick={(event) => {
                            event.stopPropagation();
                            void approveMerge(card.id);
                          }}
                        >
                          Approve merge
                        </button>
                      ) : null}
                    </article>
                  );
                })}
              </section>
            ))}
          </div>
          {auditOpen ? (
            <aside className="audit" data-audit="open">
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
          {selected ? (
            <Inspector
              cardId={selected}
              project={project}
              streamBase={streamBase}
              onClose={() => setSelected(null)}
            />
          ) : null}
          <pre className="board-lines" data-board-lines="">
            {lines}
          </pre>
        </>
      ) : null}
    </main>
  );
}
