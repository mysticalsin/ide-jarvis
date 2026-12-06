import { useCallback, useEffect, useState } from "react";
import { familyLabel, formatMs, notRecordedIntel } from "../board/format";
import { SignalRow } from "../board/MergeIntel";
import type { FactoryResponse, StageNode } from "./types";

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

export function FactoryPage({ search }: FactoryPageProps) {
  const { project, stream: streamBase } = query(search);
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
    socket.onopen = () => {
      setStream("open");
      void reload();
    };
    socket.onclose = () => setStream("closed");
    socket.onmessage = () => {
      setStreamCount((count) => count + 1);
      void reload();
    };
    return () => socket.close();
  }, [reload, streamBase]);

  const byId = new Map(canvas?.stages.map((stage) => [stage.id, stage]) ?? []);
  const selectedStage = canvas?.stages.find((stage) => stage.id === selected) ?? null;
  const sideStages = (canvas?.stages ?? []).filter((stage) => !MAIN_ROW.includes(stage.id));

  return (
    <main className="factory-shell">
      <aside className="factory-rail">
        <a className="factory-brand" href="/">
          Jarvis
        </a>
        <nav className="factory-nav" aria-label="Modes">
          <a href="/board">Board</a>
          <a href={`/factory?project=${encodeURIComponent(project)}`} aria-current="page">
            Factory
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
              <p className="muted">No cards in this stage.</p>
            ) : (
              <ul className="inspector-cards">
                {selectedStage.cards.map((card) => (
                  <li key={card.id} data-inspector-card={card.id}>
                    <strong>{card.title}</strong>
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
          <p className="muted">Select a stage.</p>
        ) : null}
        <p className="muted inspector-note">
          Template edges stay fixed. Node state is read from the event log.
        </p>
      </aside>
    </main>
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
