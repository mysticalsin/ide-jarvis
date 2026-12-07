import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { HunkReview } from "./HunkReview";
import { SignalRow } from "./MergeIntel";
import type { MergeIntel } from "./types";
import { attachTerminalTheme, readTerminalTheme } from "../theme/terminalTheme";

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

const TABS = ["terminal", "diff", "timeline"] as const;

export function Inspector({
  cardId,
  project,
  streamBase,
  focusToken,
  onClose,
  intel,
  permalink,
}: {
  cardId: string;
  project: string;
  streamBase: string | null;
  focusToken: number;
  onClose: () => void;
  intel?: MergeIntel;
  permalink?: string;
}) {
  const [tab, setTab] = useState<Tab>("terminal");
  const [body, setBody] = useState<InspectorBody | null>(null);
  const [diff, setDiff] = useState<string>("");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const closeRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (focusToken > 0) closeRef.current?.focus();
  }, [focusToken]);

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
        <button ref={closeRef} type="button" data-inspector-close="" onClick={onClose}>
          Close
        </button>
      </header>
      {permalink ? (
        <a className="card-permalink" data-card-permalink="" href={permalink}>
          {permalink}
        </a>
      ) : null}
      {intel ? <SignalRow cardId={cardId} intel={intel} scope="panel" /> : null}
      <div
        className="tabs"
        role="tablist"
        aria-label="Card inspector"
        onKeyDown={(event) => {
          if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
          event.preventDefault();
          event.stopPropagation();
          const index = TABS.indexOf(tab);
          const next =
            event.key === "ArrowRight"
              ? (index + 1) % TABS.length
              : (index - 1 + TABS.length) % TABS.length;
          const name = TABS[next] ?? "terminal";
          setTab(name);
          event.currentTarget.querySelector<HTMLButtonElement>(`[data-tab="${name}"]`)?.focus();
        }}
      >
        {TABS.map((name) => (
          <button
            key={name}
            type="button"
            role="tab"
            data-tab={name}
            aria-pressed={tab === name}
            aria-selected={tab === name}
            tabIndex={tab === name ? 0 : -1}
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
      <div className="panel-body">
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
      theme: readTerminalTheme(),
    });
    term.open(node);
    const detachTheme = attachTerminalTheme(term);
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
      detachTheme();
      subscription.dispose();
      socket.close();
      term.dispose();
    };
  }, [terminalId, streamBase, onError]);

  return <div className="terminal-host" ref={host} data-terminal={terminalId} />;
}
