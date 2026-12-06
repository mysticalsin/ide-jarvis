import { useCallback, useEffect, useRef, useState } from "react";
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
import { Inspector } from "./Inspector";
import { FactoryMergePanel, MergePanel, SignalRow } from "./MergeIntel";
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
  const [agents, setAgents] = useState<RegisteredAgent[]>([]);
  const [auditOpen, setAuditOpen] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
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

  return (
    <main className="board-page" data-board="">
      <header className="topbar" data-topbar="">
        <h1>Board</h1>
        <a href={`/factory?project=${encodeURIComponent(project)}`}>Factory</a>
        <p className="status-pill" data-factory-status={board?.factory_status ?? "factory not connected"}>
          {board?.factory_status ?? "factory not connected"}
        </p>
        <button type="button" onClick={() => setIdeaOpen(true)} title="New idea (N)">
          New idea
        </button>
        <button
          type="button"
          data-audit-toggle=""
          aria-pressed={auditOpen}
          onClick={() => setAuditOpen((open) => !open)}
        >
          Audit
        </button>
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
      {error ? <p className="status banner">{error}</p> : null}
      {commandError ? (
        <p className="banner banner-fail" data-command-error="">
          {commandError}
        </p>
      ) : null}
      <div className="workspace-body">
        <div className="board-canvas" data-board-canvas="">
          {board ? (
            <>
          <MergePanel cards={cards} />
          <FactoryMergePanel
            status={board.factory_status ?? "factory not connected"}
            tickets={board.factory_tickets ?? []}
            cards={cards}
          />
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
                      className={selected === card.id ? "card card-selected" : "card"}
                      data-card-id={card.id}
                      data-selected={selected === card.id ? "yes" : "no"}
                      onClick={() => setSelected(card.id)}
                    >
                      <h3 data-title={card.title}>{card.title}</h3>
                      <p className="meta" data-agent={card.agent_id ?? ""}>
                        <span>Agent</span>
                        <span className="v">{card.agent_id ?? "—"}</span>
                      </p>
                      <p className="meta" data-family={familyLabel(card.author_family)}>
                        <span>Family</span>
                        <span className="v">{familyLabel(card.author_family)}</span>
                      </p>
                      <p className="meta" data-branch={card.branch ?? ""}>
                        <span>Branch</span>
                        <span className="v">{card.branch ?? "—"}</span>
                      </p>
                      <p className="meta" data-in-lane={formatMs(inLaneMs(card, nowMs))}>
                        <span>In lane</span>
                        <span className="v">{formatMs(inLaneMs(card, nowMs))}</span>
                      </p>
                      <p
                        className={column.lane === "needs_you" ? "meta meta-wait" : "meta"}
                        data-last-message={lastMessage(card, streamed[card.id])}
                      >
                        <span>Last</span>
                        <span className="v">{lastMessage(card, streamed[card.id])}</span>
                      </p>
                      <p
                        className={card.gate_failures > 0 ? "meta meta-fail" : "meta"}
                        data-gate-failures={card.gate_failures}
                      >
                        <span>Gates</span>
                        <span className="v">{card.gate_failures}</span>
                      </p>
                      <p className="meta" data-eta={eta} title={etaTitle}>
                        <span>ETA</span>
                        <span className="v">{eta}</span>
                      </p>
                      <SignalRow cardId={card.id} intel={intelOf(card)} />
                      {card.blocked ? (
                        <p className="meta meta-fail" data-blocked={card.blocked}>
                          <span>Blocked</span>
                          <span className="v">{card.blocked}</span>
                        </p>
                      ) : null}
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
                    </article>
                  );
                })}
              </section>
            ))}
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
          ) : error ? null : (
            <p className="muted loading">Loading board…</p>
          )}
        </div>
        {selected ? (
          <Inspector
            cardId={selected}
            project={project}
            streamBase={streamBase}
            onClose={() => setSelected(null)}
            intel={selectedCard ? intelOf(selectedCard) : undefined}
          />
        ) : null}
      </div>
    </main>
  );
}
