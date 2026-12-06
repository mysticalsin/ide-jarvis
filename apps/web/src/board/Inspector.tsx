import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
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

const TABS: readonly Tab[] = ["terminal", "diff", "timeline"];

function tabLabel(name: Tab): string {
  if (name === "terminal") return "Terminal";
  if (name === "diff") return "Diff";
  return "Timeline";
}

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

  function selectTab(name: Tab) {
    setTab(name);
    document.querySelector<HTMLButtonElement>(`[data-inspector="${CSS.escape(cardId)}"] [data-tab="${name}"]`)?.focus();
  }

  return (
    <aside
      className="inspector"
      data-inspector={cardId}
      data-panel="inspector"
      aria-label={`Inspector ${cardId}`}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        if (event.target instanceof HTMLElement && event.target.closest(".xterm")) return;
        event.stopPropagation();
        onClose();
      }}
    >
      <header className="panel-header">
        <h2>{cardId}</h2>
        <button type="button" onClick={onClose}>
          Close
        </button>
      </header>
      {intel ? <SignalRow cardId={cardId} intel={intel} scope="panel" /> : null}
      <div className="tabs" role="tablist" aria-label="Card inspector" aria-orientation="horizontal">
        {TABS.map((name) => (
          <button
            key={name}
            type="button"
            id={`inspector-tab-${name}`}
            role="tab"
            data-tab={name}
            aria-selected={tab === name}
            aria-pressed={tab === name}
            aria-controls={`inspector-panel-${name}`}
            tabIndex={tab === name ? 0 : -1}
            onClick={() => setTab(name)}
            onKeyDown={(event) => {
              const index = TABS.indexOf(name);
              let next = index;
              if (event.key === "ArrowRight" || event.key === "ArrowDown") next = (index + 1) % TABS.length;
              else if (event.key === "ArrowLeft" || event.key === "ArrowUp") next = (index - 1 + TABS.length) % TABS.length;
              else if (event.key === "Home") next = 0;
              else if (event.key === "End") next = TABS.length - 1;
              else return;
              event.preventDefault();
              const target = TABS[next];
              if (target) selectTab(target);
            }}
          >
            {tabLabel(name)}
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
        id={`inspector-panel-${tab}`}
        aria-labelledby={`inspector-tab-${tab}`}
      >
        {error ? <p className="status">{error}</p> : null}
        {loading && !body ? (
          <p className="muted loading" data-loading="inspector" role="status">
            Loading inspector…
          </p>
        ) : null}
        {body ? (
          tab === "terminal" ? (
            workspace && body.terminal_id ? (
              <LiveTerminal terminalId={body.terminal_id} streamBase={streamBase} onError={setError} />
            ) : (
              <EmptyState kicker="No session" kind="terminal" detail="no workspace yet" />
            )
          ) : tab === "diff" ? (
            workspace ? (
              <>
                <HunkReview cardId={cardId} project={project} onRaw={setDiff} />
                <pre data-diff="">{diff}</pre>
              </>
            ) : (
              <EmptyState kicker="No diff" kind="diff" detail="no workspace yet" />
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
      theme: { background: "#050508", foreground: "#e6ebf0", cursor: "#4ca8e8" },
    });
    term.open(node);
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

  return (
    <div
      className="terminal-host"
      ref={host}
      data-terminal={terminalId}
      role="region"
      aria-label={`Terminal ${terminalId}`}
    />
  );
}
