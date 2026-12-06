import { useEffect, useRef, useState } from "react";
import { ControlRoomPage } from "./ControlRoomPage";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { EmptyState } from "../empty/EmptyState";

interface TerminalSession {
  id: string;
  project_id: string;
  card_id: string;
  agent_id: string;
  owner: string;
  program: string;
  args: string[];
  cwd: string;
  pid: number | null;
  running: boolean;
  needs_input: boolean;
  cols: number;
  rows: number;
  exit_code: number | null;
}

interface ScrollHit {
  line: number;
  text: string;
}

export function ControlRoom({ search }: { search: string }) {
  const streamBase = new URLSearchParams(search).get("stream");
  const [terminals, setTerminals] = useState<TerminalSession[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [detail, setDetail] = useState<TerminalSession | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<ScrollHit[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [searched, setSearched] = useState("");

  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      try {
        const response = await fetch(`/v1/terminals?t=${Date.now()}`, { cache: "no-store" });
        if (!response.ok) {
          if (!cancelled) setError(`terminal list ${response.status}`);
          return;
        }
        const payload = (await response.json()) as { terminals?: TerminalSession[] };
        if (!cancelled) {
          setTerminals(payload.terminals ?? []);
          setError(null);
          setLoaded(true);
        }
      } catch {
        if (!cancelled) {
          setError("terminal list failed");
          setLoaded(true);
        }
      }
    };
    void load();
    const timer = window.setInterval(() => void load(), 400);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    if (!selected) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    const load = async () => {
      try {
        const response = await fetch(`/v1/terminals/${encodeURIComponent(selected)}?t=${Date.now()}`, {
          cache: "no-store",
        });
        if (!response.ok) return;
        const payload = (await response.json()) as TerminalSession;
        if (!cancelled) setDetail(payload);
      } catch {
        if (!cancelled) setError("process inspector failed");
      }
    };
    void load();
    const timer = window.setInterval(() => void load(), 400);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [selected]);

  useEffect(() => {
    const needle = query.trim();
    if (!selected || needle === "") {
      setHits([]);
      setSearched("");
      return;
    }
    let cancelled = false;
    const handle = window.setTimeout(() => {
      void (async () => {
        const response = await fetch(
          `/v1/terminals/${encodeURIComponent(selected)}/scrollback?q=${encodeURIComponent(needle)}`,
          { cache: "no-store" },
        );
        if (!response.ok) return;
        const payload = (await response.json()) as { hits?: ScrollHit[] };
        if (!cancelled) {
          setHits(payload.hits ?? []);
          setSearched(needle);
        }
      })();
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(handle);
    };
  }, [selected, query]);

  return (
    <div className="control-room">
      <header className="control-bar">
        <a href="/">Jarvis</a>
        <h1>Control Room</h1>
        <a href="/board">Board</a>
        <a href="/studio">Studio</a>
        <p className="muted" data-terminal-count={terminals.length}>
          {terminals.length} terminals
        </p>
      </header>
      {error ? <p className="status">{error}</p> : null}
      <div className="control-layout">
        <nav className="terminal-rail" data-terminal-rail aria-label="Terminals">
          {loaded && !error && terminals.length === 0 ? (
            <EmptyState
              surface="rail"
              title="No sessions"
              detail="Open a card terminal and the session is listed here."
            />
          ) : null}
          {terminals.map((session) => (
            <button
              key={session.id}
              type="button"
              data-rail={session.id}
              data-waiting={session.needs_input ? "true" : "false"}
              aria-pressed={selected === session.id}
              onClick={() => setSelected(session.id)}
            >
              <span>{session.card_id || session.id}</span>
              <span className="muted">{session.agent_id || session.owner}</span>
            </button>
          ))}
        </nav>
        <section className="terminal-wall" data-terminal-wall>
          {loaded && !error && terminals.length === 0 ? (
            <EmptyState
              surface="wall"
              title="No terminals"
              detail="The wall lists daemon PTY sessions. None are open."
            />
          ) : null}
          {terminals.map((session) => (
            <article
              key={session.id}
              className="terminal-tile"
              data-tile={session.id}
              data-waiting={session.needs_input ? "true" : "false"}
              data-label-project={session.project_id}
              data-label-card={session.card_id}
              data-label-agent={session.agent_id}
              data-label-owner={session.owner}
            >
              <header>
                <button type="button" data-inspect={session.id} onClick={() => setSelected(session.id)}>
                  <span>{session.project_id || "no project"}</span>
                  <span>{session.card_id || "no card"}</span>
                  <span>{session.agent_id || "shell"}</span>
                  <span>{session.owner}</span>
                </button>
                {session.needs_input ? <span data-waiting-label>waiting for input</span> : null}
              </header>
              <WallTerminal id={session.id} streamBase={streamBase} />
            </article>
          ))}
        </section>
        <aside className="process-inspector" data-process-inspector data-terminal={detail?.id ?? ""}>
          <h2>Process</h2>
          {detail ? (
            <dl>
              <div>
                <dt>pid</dt>
                <dd data-process-pid={detail.pid ?? ""}>{detail.pid ?? "none"}</dd>
              </div>
              <div>
                <dt>cwd</dt>
                <dd data-process-cwd={detail.cwd}>{detail.cwd}</dd>
              </div>
              <div>
                <dt>program</dt>
                <dd data-process-program={detail.program}>{detail.program}</dd>
              </div>
              <div>
                <dt>running</dt>
                <dd data-process-running={detail.running ? "yes" : "no"}>{detail.running ? "yes" : "no"}</dd>
              </div>
              <div>
                <dt>owner</dt>
                <dd data-process-owner={detail.owner}>{detail.owner}</dd>
              </div>
              <div>
                <dt>exit</dt>
                <dd data-process-exit={detail.exit_code ?? ""}>{detail.exit_code ?? "none"}</dd>
              </div>
            </dl>
          ) : (
            <EmptyState
              surface="session"
              title="Select a terminal"
              detail="The inspector reads pid, cwd, program, and running state from the selected session."
            />
          )}
          <label className="scrollback-search">
            Scrollback
            <input
              data-scrollback-query=""
              aria-label="Search scrollback"
              value={query}
              placeholder="Search retained lines"
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
          {selected && searched === query.trim() && query.trim() !== "" && hits.length === 0 ? (
            <EmptyState
              surface="scrollback"
              title="No matching lines"
              detail="The search reads the retained scrollback for this session."
            />
          ) : null}
          <ol data-scrollback-hits>
            {hits.map((hit) => (
              <li key={`${hit.line}:${hit.text}`} data-scrollback-hit={hit.line}>
                {hit.line}: {hit.text}
              </li>
            ))}
          </ol>
        </aside>
      </div>
      <ControlRoomPage />
    </div>
  );
}

function WallTerminal({ id, streamBase }: { id: string; streamBase: string | null }) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const node = host.current;
    if (!node) return;
    const term = new Terminal({
      fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace",
      fontSize: 12,
      rows: 12,
      cols: 80,
      theme: {
        background: "#050508",
        foreground: "#e6ebf0",
        cursor: "#4ca8e8",
        selectionBackground: "#1c222c",
      },
    });
    term.open(node);
    const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    const base = streamBase ? streamBase.replace(/\/$/, "") : `${protocol}//${window.location.host}`;
    const socket = new WebSocket(`${base}/v1/terminals/${encodeURIComponent(id)}/attach`);
    socket.binaryType = "arraybuffer";
    socket.onmessage = (message) => {
      if (message.data instanceof ArrayBuffer) term.write(new Uint8Array(message.data));
    };
    const subscription = term.onData((data) => {
      if (socket.readyState === WebSocket.OPEN) socket.send(data);
    });
    return () => {
      subscription.dispose();
      socket.close();
      term.dispose();
    };
  }, [id, streamBase]);

  return <div className="terminal-host" ref={host} data-terminal={id} />;
}
