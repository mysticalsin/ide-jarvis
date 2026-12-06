import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { SurfaceState } from "../chrome/SurfaceState";
import { ASTROCORTEX_DARK } from "../theme/astrocortex";
import { HunkReview } from "./HunkReview";
import { SignalRow } from "./MergeIntel";
import type { MergeIntel } from "./types";

interface InspectorEvent {
  id: string;
  ts_ms: number;
  seq: number;
  kind: { type: string };
}

interface InspectorBody {
  card_id: string;
  terminal_id: string | null;
  workspace: { path: string; branch: string; base_commit: string } | null;
  events: InspectorEvent[];
}

type Tab = "terminal" | "diff" | "timeline";

export function Inspector({
  cardId,
  project,
  streamBase,
  onClose,
  intel,
}: {
  cardId: string;
  project: string;
  streamBase: string | null;
  onClose: () => void;
  intel?: MergeIntel;
}) {
  const [tab, setTab] = useState<Tab>("terminal");
  const [body, setBody] = useState<InspectorBody | null>(null);
  const [diff, setDiff] = useState<string>("");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setBody(null);
    setError(null);
    setDiff("");
    const load = async () => {
      try {
        const response = await fetch(
          `/v1/cards/${encodeURIComponent(cardId)}/inspector?project_id=${encodeURIComponent(project)}&t=${Date.now()}`,
          { cache: "no-store" },
        );
        if (!response.ok) {
          if (!cancelled) setError(`inspector request failed: ${response.status}`);
          return;
        }
        const payload = (await response.json()) as InspectorBody;
        if (!cancelled) {
          setBody(payload);
          setError(null);
        }
      } catch (err) {
        if (!cancelled) setError(err instanceof Error ? err.message : "inspector request failed");
      } finally {
        if (!cancelled) setLoading(false);
      }
    };
    void load();
    const timer = window.setInterval(() => void load(), 400);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [cardId, project]);

  const workspace = body?.workspace ?? null;

  return (
    <aside className="inspector" data-inspector={cardId} data-panel="inspector">
      <header className="panel-header">
        <h2>{cardId}</h2>
        <button type="button" onClick={onClose} aria-label="Close inspector">
          Close
        </button>
      </header>
      {intel ? <SignalRow cardId={cardId} intel={intel} scope="panel" /> : null}
      <div className="tabs" role="tablist" aria-label="Control Room">
        {(["terminal", "diff", "timeline"] as const).map((name) => (
          <button
            key={name}
            type="button"
            role="tab"
            id={`${cardId}-${name}-tab`}
            data-tab={name}
            aria-selected={tab === name}
            aria-controls={`${cardId}-${name}-panel`}
            onClick={() => setTab(name)}
          >
            {name === "terminal" ? "Terminal" : name === "diff" ? "Diff" : "Timeline"}
          </button>
        ))}
      </div>
      {workspace ? (
        <p className="inspector-path" data-workspace={workspace.path} title={workspace.path}>
          {workspace.branch || "detached"} · {workspace.path}
        </p>
      ) : null}
      <div
        className="panel-body"
        role="tabpanel"
        id={`${cardId}-${tab}-panel`}
        aria-labelledby={`${cardId}-${tab}-tab`}
        data-control-room=""
        data-loading={loading && !body ? "inspector" : undefined}
      >
        {loading && !body ? (
          <SurfaceState
            kind="loading"
            kicker="Control Room"
            title="Loading workspace…"
            detail="Checking this card for a terminal and a diff."
          />
        ) : null}
        {!loading && error ? <p className="status">{error}</p> : null}
        {body ? (
          tab === "terminal" ? (
            workspace && body.terminal_id ? (
              <LiveTerminal terminalId={body.terminal_id} streamBase={streamBase} onError={setError} />
            ) : (
              <SurfaceState
                kind="empty"
                kicker="Control Room"
                title="no workspace yet"
                detail="This card has no workspace, so there is no terminal to attach."
                empty="terminal"
              />
            )
          ) : tab === "diff" ? (
            workspace ? (
              <>
                <HunkReview cardId={cardId} project={project} onRaw={setDiff} />
                <pre data-diff="">{diff}</pre>
              </>
            ) : (
              <SurfaceState
                kind="empty"
                kicker="Diff"
                title="no workspace yet"
                detail="This card has no workspace, so there is no diff to show."
                empty="diff"
              />
            )
          ) : (body.events.length ?? 0) === 0 ? (
            <EmptyState kicker="No events" kind="timeline" detail="no events yet" />
          ) : (
            <ol data-timeline="">
              {(body.events ?? []).map((event) => (
                <li key={event.id}>
                  <span className="timeline-time">{event.ts_ms}</span> {event.kind.type}
                </li>
              ))}
            </ol>
          )
        ) : null}
      </div>
    </aside>
  );
}

function EmptyState({ kicker, kind, detail }: { kicker: string; kind: string; detail: string }) {
  return (
    <div className="empty-state">
      <p className="empty-title">{kicker}</p>
      <p data-empty={kind}>{detail}</p>
    </div>
  );
}

function LiveTerminal({
  terminalId,
  streamBase,
  onError,
}: {
  terminalId: string;
  streamBase: string | null;
  onError: (message: string) => void;
}) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const node = host.current;
    if (!node) return;
    const term = new Terminal({
      fontSize: 12,
      fontFamily: 'ui-monospace, "SF Mono", SFMono-Regular, Menlo, Consolas, monospace',
      theme: {
        background: ASTROCORTEX_DARK.bg,
        foreground: ASTROCORTEX_DARK.ink,
        cursor: ASTROCORTEX_DARK.accent,
      },
    });
    term.open(node);
    node.querySelector("textarea")?.setAttribute("aria-label", "Control Room terminal input");
    const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    const base = streamBase
      ? streamBase.replace(/\/$/, "")
      : `${protocol}//${window.location.host}`;
    const socket = new WebSocket(`${base}/v1/terminals/${encodeURIComponent(terminalId)}/attach`);
    socket.binaryType = "arraybuffer";
    socket.onmessage = (message) => {
      if (message.data instanceof ArrayBuffer) term.write(new Uint8Array(message.data));
    };
    socket.onerror = () => onError("terminal attach failed");
    const subscription = term.onData((data) => {
      if (socket.readyState === WebSocket.OPEN) socket.send(data);
    });
    return () => {
      subscription.dispose();
      socket.close();
      term.dispose();
    };
  }, [terminalId, streamBase, onError]);

  return <div className="terminal-host" ref={host} data-terminal={terminalId} />;
}
