import { useEffect, useRef, useState } from "react";
import { PresenceMark } from "../chrome/PresenceMark";
import { ControlRoomPage } from "./ControlRoomPage";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { DaemonLinkBanner } from "../link/OfflineBanner";
import { useDaemonLink } from "../link/useDaemonLink";
import { attachTerminalTheme, readTerminalTheme } from "../theme/terminalTheme";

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
  archived?: boolean;
}

interface ArchiveHit {
  line: number;
  text: string;
  ts_ms: number;
}

interface ScrollHit {
  line: number;
  text: string;
}

export function ControlRoom({ search }: { search: string }) {
  const streamBase = new URLSearchParams(search).get("stream");
  const link = useDaemonLink();
  const [terminals, setTerminals] = useState<TerminalSession[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [detail, setDetail] = useState<TerminalSession | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<ScrollHit[]>([]);
  const [archiveQuery, setArchiveQuery] = useState("");
  const [archiveHits, setArchiveHits] = useState<ArchiveHit[]>([]);
  const [archiveDays, setArchiveDays] = useState<number | null>(null);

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
        }
      } catch {
        if (!cancelled) setError("terminal list failed");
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
        if (!cancelled) setHits(payload.hits ?? []);
      })();
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(handle);
    };
  }, [selected, query]);

  useEffect(() => {
    const needle = archiveQuery.trim();
    if (!selected || needle === "") {
      setArchiveHits([]);
      setArchiveDays(null);
      return;
    }
    let cancelled = false;
    const handle = window.setTimeout(() => {
      void (async () => {
        const response = await fetch(
          `/v1/terminals/${encodeURIComponent(selected)}/scrollback/archive?q=${encodeURIComponent(needle)}`,
          { cache: "no-store" },
        );
        if (!response.ok) {
          if (!cancelled) {
            setArchiveHits([]);
            setArchiveDays(null);
          }
          return;
        }
        const payload = (await response.json()) as { hits?: ArchiveHit[]; retention_days?: number };
        if (!cancelled) {
          setArchiveHits(payload.hits ?? []);
          setArchiveDays(typeof payload.retention_days === "number" ? payload.retention_days : null);
        }
      })();
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(handle);
    };
  }, [selected, archiveQuery]);

  return (
    <div className="daemon-link-host">
      <DaemonLinkBanner link={link} />
    <div className="control-room" data-link-phase={link.state.phase}>
      <header className="control-bar topbar" data-topbar="">
        <h1>Control Room</h1>
        <PresenceMark />
        <p className="status-pill" data-terminal-count={terminals.length}>
          {terminals.length} terminals
        </p>
      </header>
      {error ? <p className="status">{error}</p> : null}
      <div className="control-layout">
        <nav className="terminal-rail" data-terminal-rail aria-label="Terminals">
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
          {terminals.length === 0 ? (
            <div className="terminal-wall-empty">
              <p className="empty-title">Terminal wall is quiet</p>
              <p data-empty="wall">no terminals</p>
              <p className="empty-hint">
                Start Claude Code or Codex from any Ready card on the Board to attach live PTY sessions here.
              </p>
              <a className="terminal-wall-cta" href="/board">
                Open Board →
              </a>
            </div>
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
              data-archived={session.archived ? "true" : "false"}
            >
              <header>
                <button type="button" data-inspect={session.id} onClick={() => setSelected(session.id)}>
                  <span
                    className={
                      session.needs_input
                        ? "thread-dot thread-dot-wait"
                        : session.running
                          ? "thread-dot thread-dot-pass"
                          : "thread-dot thread-dot-muted"
                    }
                    aria-hidden="true"
                  />
                  <span>{session.project_id || "no project"}</span>
                  <span>{session.card_id || "no card"}</span>
                  <span>{session.agent_id || "shell"}</span>
                  <span>{session.owner}</span>
                </button>
                {session.needs_input ? <span data-waiting-label>waiting for input</span> : null}
                {session.archived ? <span data-archived-label>archived</span> : null}
              </header>
              <WallTerminal id={session.id} streamBase={streamBase} archived={session.archived === true} />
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
            <p data-empty="process">Select a terminal</p>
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
          <ol data-scrollback-hits>
            {hits.map((hit) => (
              <li key={`${hit.line}:${hit.text}`} data-scrollback-hit={hit.line}>
                {hit.line}: {hit.text}
              </li>
            ))}
          </ol>
          <label className="scrollback-search">
            {archiveDays === null ? "7-day archive" : `${archiveDays}-day archive`}
            <input
              data-archive-query=""
              aria-label="Search 7-day scrollback archive"
              value={archiveQuery}
              placeholder="Search retained file"
              onChange={(event) => setArchiveQuery(event.target.value)}
            />
          </label>
          <ol data-archive-hits>
            {archiveHits.map((hit) => (
              <li key={`${hit.line}:${hit.text}`} data-archive-hit={hit.line}>
                {hit.line}: {hit.text}
              </li>
            ))}
          </ol>
        </aside>
      </div>
      <ControlRoomPage />
    </div>
    </div>
  );
}

function WallTerminal({
  id,
  streamBase,
  archived,
}: {
  id: string;
  streamBase: string | null;
  archived: boolean;
}) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (archived) return;
    const node = host.current;
    if (!node) return;
    const term = new Terminal({
      fontFamily: 'ui-monospace, "SF Mono", SFMono-Regular, Menlo, Consolas, monospace',
      fontSize: 12,
      rows: 12,
      cols: 80,
      theme: readTerminalTheme(),
    });
    term.open(node);
    const detachTheme = attachTerminalTheme(term);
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
      detachTheme();
      subscription.dispose();
      socket.close();
      term.dispose();
    };
  }, [archived, id, streamBase]);

  if (archived) {
    return (
      <p className="terminal-host" data-terminal={id} data-archived="true">
        session ended
      </p>
    );
  }

  return <div className="terminal-host" ref={host} data-terminal={id} />;
}
