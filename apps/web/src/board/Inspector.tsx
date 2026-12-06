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

type Tab = "terminal" | "diff" | "timeline" | "screenshots";

const TABS: Array<[Tab, string]> = [
  ["terminal", "Terminal"],
  ["diff", "Diff"],
  ["timeline", "Timeline"],
  ["screenshots", "Screenshots"],
];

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
        <button type="button" onClick={onClose}>
          Close
        </button>
      </header>
      {intel ? <SignalRow cardId={cardId} intel={intel} scope="panel" /> : null}
      <div className="tabs" role="tablist">
        {TABS.map(([name, label]) => (
          <button key={name} type="button" data-tab={name} aria-pressed={tab === name} onClick={() => setTab(name)}>
            {label}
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
        {tab === "screenshots" ? (
          <CardScreenshots cardId={cardId} project={project} />
        ) : body ? (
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

interface Shot {
  artifact_id: string;
  name: string;
  media_type: string;
  bytes: number;
  sha256: string;
  source: string;
}

function CardScreenshots({ cardId, project }: { cardId: string; project: string }) {
  const fileRef = useRef<HTMLInputElement>(null);
  const [shots, setShots] = useState<Shot[]>([]);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [missing, setMissing] = useState<Record<string, boolean>>({});

  const load = async () => {
    const response = await fetch(
      `/v1/cards/${encodeURIComponent(cardId)}/screenshots?project_id=${encodeURIComponent(project)}&org_id=amaris&t=${Date.now()}`,
      { cache: "no-store" },
    );
    if (!response.ok) {
      setNote(await response.text());
      setShots([]);
      return;
    }
    const payload = (await response.json()) as { screenshots?: Shot[] };
    setShots(payload.screenshots ?? []);
    setNote(null);
  };

  useEffect(() => {
    void load();
  }, [cardId, project]);

  const attach = async () => {
    const file = fileRef.current?.files?.[0];
    if (!file) {
      setNote("choose a local image");
      return;
    }
    setBusy(true);
    try {
      const response = await fetch(
        `/v1/cards/${encodeURIComponent(cardId)}/screenshots?project_id=${encodeURIComponent(project)}&org_id=amaris`,
        {
          method: "POST",
          headers: {
            "content-type": file.type || "application/octet-stream",
            "x-jarvis-filename": file.name,
            "x-jarvis-source": "local",
          },
          body: file,
        },
      );
      if (!response.ok) {
        setNote(await response.text());
        return;
      }
      if (fileRef.current) fileRef.current.value = "";
      await load();
    } catch (err) {
      setNote(err instanceof Error ? err.message : "attach failed");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div data-screenshots-panel="">
      <form
        className="shot-form"
        data-screenshot-form=""
        onSubmit={(event) => {
          event.preventDefault();
          void attach();
        }}
      >
        <label>
          Local image
          <input ref={fileRef} type="file" accept="image/png,image/jpeg,image/webp,image/gif" data-screenshot-file="" />
        </label>
        <button type="submit" data-screenshot-attach="" disabled={busy}>
          Attach
        </button>
      </form>
      <p className="shot-hint">Attaches a file from this machine. This does not capture the screen.</p>
      {note ? (
        <p className="status" data-screenshot-error="">
          {note}
        </p>
      ) : null}
      {shots.length === 0 ? <p data-empty="screenshots">no screenshots yet</p> : null}
      <div className="shot-list">
        {shots.map((shot) => (
          <figure key={shot.artifact_id} data-screenshot-id={shot.artifact_id} data-screenshot-source={shot.source}>
            {shot.source === "mock" ? (
              <p className="shot-mock" data-mock="screenshot" data-screenshot-mock={shot.artifact_id}>
                <strong>MOCK</strong> stand-in image. It was not captured from a screen.
              </p>
            ) : null}
            {missing[shot.artifact_id] ? (
              <p data-screenshot-missing={shot.artifact_id}>screenshot file missing</p>
            ) : (
              <img
                alt={shot.name}
                src={`/v1/cards/${encodeURIComponent(cardId)}/screenshots/${encodeURIComponent(shot.artifact_id)}?project_id=${encodeURIComponent(project)}&org_id=amaris`}
                onError={() => setMissing((current) => ({ ...current, [shot.artifact_id]: true }))}
              />
            )}
            <figcaption>
              {shot.name} · {shot.source}
            </figcaption>
          </figure>
        ))}
      </div>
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

  return <div className="terminal-host" ref={host} data-terminal={terminalId} />;
}
