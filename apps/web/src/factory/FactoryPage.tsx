import { useCallback, useEffect, useRef, useState } from "react";
import { familyLabel, formatMs, notRecordedIntel } from "../board/format";
import { PresenceMark } from "../chrome/PresenceMark";
import { SignalRow } from "../board/MergeIntel";
import { MockBadge } from "../chrome/MockBadge";
import { DaemonLinkBanner } from "../link/OfflineBanner";
import { useDaemonLink } from "../link/useDaemonLink";
import { cardShareHref } from "../routes";
import { ThemeSwitch } from "../theme/ThemeSwitch";
import type { FactoryResponse, StageNode } from "./types";
import { WorkflowPanel } from "./WorkflowPanel";

interface FactoryPageProps {
  search: string;
}

const MAIN_ROW = [
  "ideas",
  "specced",
  "ready",
  "working",
  "review",
  "qa",
  "ready_to_merge",
  "merged",
  "shipped",
  "learned",
];

function query(search: string): { project: string; stream: string | null } {
  const params = new URLSearchParams(search);
  return {
    project: params.get("project") || "jarvis",
    stream: params.get("stream"),
  };
}

function CanvasPage({ search }: FactoryPageProps) {
  const { project, stream: streamBase } = query(search);
  const link = useDaemonLink();
  const linkRef = useRef(link);
  linkRef.current = link;
  const [canvas, setCanvas] = useState<FactoryResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [stream, setStream] = useState<"connecting" | "open" | "closed">("connecting");
  const [streamCount, setStreamCount] = useState(0);
  const [selected, setSelected] = useState<string | null>(null);

  const reload = useCallback(async () => {
    try {
      const response = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/factory?t=${Date.now()}`,
        { cache: "no-store" },
      );
      if (!response.ok) {
        setError(`factory request failed: ${response.status}`);
        return;
      }
      const body = (await response.json()) as FactoryResponse;
      setCanvas(body);
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : "factory request failed");
    }
  }, [project]);

  useEffect(() => {
    void reload();
  }, [reload]);

  useEffect(() => {
    if (!canvas) return;
    setSelected((current) => {
      if (current && canvas.stages.some((stage) => stage.id === current)) return current;
      return canvas.stages.find((stage) => stage.state !== "idle")?.id ?? canvas.stages[0]?.id ?? null;
    });
  }, [canvas]);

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
    socket.onmessage = () => {
      setStreamCount((count) => count + 1);
      void reload();
    };
    return () => {
      intentional = true;
      socket.close();
    };
  }, [reload, streamBase, link.epoch]);

  const byId = new Map(canvas?.stages.map((stage) => [stage.id, stage]) ?? []);
  const selectedStage = canvas?.stages.find((stage) => stage.id === selected) ?? null;
  const sideStages = (canvas?.stages ?? []).filter((stage) => !MAIN_ROW.includes(stage.id));

  return (
    <div className="daemon-link-host">
      <DaemonLinkBanner link={link} />
    <main className="factory-shell" data-link-phase={link.state.phase}>
      <aside className="factory-rail">
        <a className="factory-brand" href="/">
          Jarvis
        </a>
        <ThemeSwitch />
        <nav className="factory-nav" aria-label="Modes">
          <a href="/board">Board</a>
          <a href={`/factory?project=${encodeURIComponent(project)}`} aria-current="page">
            Factory
          </a>
          <a href={`/control?project=${encodeURIComponent(project)}`} data-control-room-entry="">
            <span>Control Room</span>
            <MockBadge />
          </a>
        </nav>
        <p className="muted" data-project={project}>
          {project}
        </p>
        <p className="muted" data-stream={stream} data-stream-count={streamCount}>
          event stream {stream}
        </p>
      </aside>
      <header className="factory-topbar">
        <h1>Factory</h1>
        <PresenceMark />
        <p
          data-template={canvas?.template ?? ""}
          data-loading={canvas || error ? undefined : "factory"}
        >
          {canvas ? canvas.template : error ? "Factory unavailable" : "Loading factory…"}
        </p>
        <p className="muted" data-source={canvas?.source ?? ""}>
          {canvas ? "Event log projection" : ""}
        </p>
      </header>
      <section
        className="factory-canvas"
        data-factory-canvas=""
        aria-label="Factory stage projection"
        aria-busy={!canvas && !error}
      >
        {error ? <p className="status">{error}</p> : null}
        {!canvas && !error ? (
          <p className="muted loading" data-loading="factory" role="status">
            Loading factory…
          </p>
        ) : null}
        {canvas ? (
          <>
            <div className="stage-row" data-row="main">
              {MAIN_ROW.map((id, index) => {
                const stage = byId.get(id);
                if (!stage) return null;
                return (
                  <span className="stage-slot" key={id}>
                    {index > 0 ? <span className="stage-link" aria-hidden="true" /> : null}
                    <StageButton stage={stage} selected={selected === id} onSelect={setSelected} />
                  </span>
                );
              })}
            </div>
            <div className="stage-row stage-row-side" data-row="side">
              {sideStages.map((stage) => (
                <StageButton
                  key={stage.id}
                  stage={stage}
                  selected={selected === stage.id}
                  onSelect={setSelected}
                />
              ))}
            </div>
            <ul className="edge-list" data-edges="">
              {canvas.edges.map((edge) => (
                <li
                  key={`${edge.from}:${edge.to}:${edge.kind}`}
                  data-from={edge.from}
                  data-to={edge.to}
                  data-kind={edge.kind}
                >
                  {edge.from} → {edge.to}
                  <span className="muted"> {edge.kind}</span>
                </li>
              ))}
            </ul>
          </>
        ) : null}
        <WorkflowPanel project={project} stages={canvas?.stages ?? []} />
      </section>
      <aside className="factory-inspector" data-inspector="" aria-label="Stage inspector">
        {!canvas && !error ? (
          <p className="muted loading" data-loading="factory" role="status">
            Loading factory…
          </p>
        ) : selectedStage ? (
          <>
            <p className="stage-role">{selectedStage.role}</p>
            <h2 data-inspector-stage={selectedStage.id}>{selectedStage.label}</h2>
            <p data-inspector-state={selectedStage.state}>{selectedStage.state}</p>
            <p data-inspector-elapsed={selectedStage.elapsed_ms}>
              Elapsed {formatMs(selectedStage.elapsed_ms)}
            </p>
            {selectedStage.cards.length === 0 ? (
              <p className="empty-state empty-inline">No cards in this stage.</p>
            ) : (
              <ul className="inspector-cards">
                {selectedStage.cards.map((card) => (
                  <li key={card.id} data-inspector-card={card.id}>
                    <a
                      href={cardShareHref({ search, cardId: card.id, hashMode: false })}
                      data-card-route={card.id}
                    >
                      {card.title}
                    </a>
                    <span>Agent {card.agent_id ?? "—"}</span>
                    <span>Family {familyLabel(card.author_family)}</span>
                    <span>Branch {card.branch ?? "—"}</span>
                    <span data-inspector-card-state={card.state}>{card.state}</span>
                    {card.needs_input ? <span>Waiting {card.needs_input}</span> : null}
                    {card.blocked ? <span>Blocked {card.blocked}</span> : null}
                    <span>Gate failures {card.gate_failures}</span>
                    <SignalRow
                      cardId={card.id}
                      intel={card.merge_intel ?? notRecordedIntel()}
                      scope="factory"
                    />
                  </li>
                ))}
              </ul>
            )}
          </>
        ) : canvas ? (
          <p className="empty-state empty-inline">Select a stage.</p>
        ) : null}
        <p className="muted inspector-note">
          Template edges stay fixed. Node state is read from the event log.
        </p>
      </aside>
    </main>
    </div>
  );
}

function StageButton({
  stage,
  selected,
  onSelect,
}: {
  stage: StageNode;
  selected: boolean;
  onSelect: (id: string) => void;
}) {
  return (
    <button
      type="button"
      className={`stage stage-${stage.state}`}
      data-stage={stage.id}
      data-state={stage.state}
      data-role={stage.role}
      data-elapsed-ms={stage.elapsed_ms}
      aria-pressed={selected}
      onClick={() => onSelect(stage.id)}
    >
      <span className="stage-role">{stage.role}</span>
      <span className="stage-label">{stage.label}</span>
      <span className="state-pill" data-state={stage.state}>
        {stage.state}
      </span>
      <span className="stage-elapsed">{formatMs(stage.elapsed_ms)}</span>
      <ul className="stage-cards">
        {stage.cards.map((card) => (
          <li key={card.id} data-card-id={card.id} data-card-state={card.state}>
            <span className="stage-card-title">{card.title}</span>
            <span className="stage-card-agent">{card.agent_id ?? "—"}</span>
          </li>
        ))}
      </ul>
    </button>
  );
}

interface WorkflowNode {
  id: string;
  type: string;
  title: string;
  stage: number;
  state: string;
  elapsed_ms: number;
  detail?: string;
  tokens: number | null;
  cost: number | null;
}

interface WorkflowProjection {
  template_id: string;
  name: string;
  source: string;
  active_node: string | null;
  returned_to: string | null;
  halted: string | null;
  mock: string[];
  measured: string[];
  nodes: WorkflowNode[];
}

function workflowQuery(search: string): { project: string; card: string; now: string | null } {
  const params = new URLSearchParams(search);
  return {
    project: params.get("project") || "jarvis",
    card: params.get("card") || "",
    now: params.get("now"),
  };
}

function WorkflowStrip({ search }: FactoryPageProps) {
  const { project, card, now } = workflowQuery(search);
  const [view, setView] = useState<WorkflowProjection | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!card) {
      setView(null);
      setError("missing card");
      return;
    }
    let cancelled = false;
    const params = new URLSearchParams();
    if (now) params.set("now", now);
    const queryString = params.toString();
    const suffix = queryString ? `?${queryString}` : "";
    const url = `/v1/projects/${encodeURIComponent(project)}/cards/${encodeURIComponent(card)}/workflow${suffix}`;
    const load = () => {
      fetch(url)
        .then(async (response) => {
          const text = await response.text();
          if (!response.ok) throw new Error(text || response.statusText);
          return JSON.parse(text) as WorkflowProjection;
        })
        .then((body) => {
          if (!cancelled) {
            setView(body);
            setError(null);
          }
        })
        .catch((err: unknown) => {
          if (!cancelled) {
            setView(null);
            setError(err instanceof Error ? err.message : "workflow request failed");
          }
        });
    };
    load();
    const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    const socket = new WebSocket(`${protocol}//${window.location.host}/v1/events/stream`);
    socket.onmessage = () => {
      if (!cancelled) load();
    };
    return () => {
      cancelled = true;
      socket.close();
    };
  }, [project, card, now]);

  return (
    <main className="factory-page">
      <header className="board-bar">
        <h1>Factory workflow</h1>
        <a href="/board">Board</a>
      </header>
      <p className="muted">Node state is projected from the event log. Tokens and cost are MOCK.</p>
      {!card ? <p className="status">Add a card query, for example ?card=ticket</p> : null}
      {error ? <p className="status">{error}</p> : null}
      {view ? (
        <section
          data-template={view.template_id}
          data-source={view.source}
          data-active-node={view.active_node ?? ""}
          data-returned-to={view.returned_to ?? ""}
        >
          <h2>{view.name}</h2>
          <ol className="stage-strip">
            {view.nodes.map((node) => (
              <li
                key={node.id}
                data-node-id={node.id}
                data-state={node.state}
                data-elapsed={node.elapsed_ms}
                data-detail={node.detail ?? ""}
                data-active={view.active_node === node.id ? "yes" : "no"}
                className={`stage-node state-${node.state}`}
              >
                <span className="stage-index">{node.stage}</span>
                <span className="stage-title">{node.title}</span>
                <span className="stage-state">{node.state}</span>
                <span className="stage-elapsed">{node.elapsed_ms} ms</span>
                {node.detail ? <span className="stage-detail">{node.detail}</span> : null}
                <span className="stage-measure" data-measure="tokens">
                  tokens MOCK
                </span>
                <span className="stage-measure" data-measure="cost">
                  cost MOCK
                </span>
              </li>
            ))}
          </ol>
        </section>
      ) : null}
    </main>
  );
}

export function FactoryPage({ search }: FactoryPageProps) {
  const params = new URLSearchParams(search);
  if (params.has("card")) return <WorkflowStrip search={search} />;
  return <CanvasPage search={search} />;
}
