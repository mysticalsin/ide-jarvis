import { useCallback, useEffect, useRef, useState } from "react";
import { PresenceMark } from "../chrome/PresenceMark";
import { ControlRoomPage } from "./ControlRoomPage";
import {
  CommandRecipesDrawer,
  ControlRoomBusPanel,
  HostTelemetryHud,
  NewPaneModal,
  PaneChatView,
  RemoteAccessModal,
  TokenMeterModal,
  type HostTelemetry,
  type TokenMeterData,
} from "./MxOverlays";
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
  const params = new URLSearchParams(search);
  const streamBase = params.get("stream");
  const project = params.get("project") || "jarvis";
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

  // MXterm-grade Multi-Pane, Chat View, Recipes, Room Bus, Telemetry, Tokens & Remote Access
  const [layout, setLayout] = useState<"grid" | "split" | "focus">("grid");
  const [chatModeByTile, setChatModeByTile] = useState<Record<string, boolean>>({});
  const [spawnOpen, setSpawnOpen] = useState(false);
  const [recipesOpen, setRecipesOpen] = useState(false);
  const [tokensOpen, setTokensOpen] = useState(false);
  const [remoteOpen, setRemoteOpen] = useState(false);
  const [roomOpen, setRoomOpen] = useState(false);
  const [telemetry, setTelemetry] = useState<HostTelemetry | null>(null);
  const [tokens, setTokens] = useState<TokenMeterData | null>(null);

  const loadTerminals = useCallback(async () => {
    try {
      const response = await fetch(`/v1/terminals?t=${Date.now()}`, { cache: "no-store" });
      if (!response.ok) {
        setError(`terminal list ${response.status}`);
        return;
      }
      const payload = (await response.json()) as { terminals?: TerminalSession[] };
      setTerminals(payload.terminals ?? []);
      setError(null);
    } catch {
      setError("terminal list failed");
    }
  }, []);

  useEffect(() => {
    void loadTerminals();
    const timer = window.setInterval(() => void loadTerminals(), 400);
    return () => window.clearInterval(timer);
  }, [loadTerminals]);

  // Poll measured host telemetry & LLM token meter gently
  const refreshTokens = useCallback(async () => {
    const tokRes = await fetch("/v1/control/tokens", { cache: "no-store" }).catch(() => null);
    if (tokRes && tokRes.ok) setTokens((await tokRes.json()) as TokenMeterData);
  }, []);

  useEffect(() => {
    let active = true;
    const poll = async () => {
      const [telRes, tokRes] = await Promise.all([
        fetch("/v1/control/telemetry", { cache: "no-store" }).catch(() => null),
        fetch("/v1/control/tokens", { cache: "no-store" }).catch(() => null),
      ]);
      if (!active) return;
      if (telRes && telRes.ok) setTelemetry((await telRes.json()) as HostTelemetry);
      if (tokRes && tokRes.ok) setTokens((await tokRes.json()) as TokenMeterData);
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 5000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    if (tokensOpen) void refreshTokens();
  }, [tokensOpen, refreshTokens]);

  // Keyboard shortcuts: Ctrl+J (Command Recipes), Shift+Ctrl+A (Chat View on active tile)
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (mod && !event.shiftKey && event.key.toLowerCase() === "j") {
        event.preventDefault();
        setRecipesOpen((open) => !open);
      } else if (mod && event.shiftKey && event.key.toLowerCase() === "a") {
        const targetId = selected ?? terminals.find((t) => t.running && !t.archived)?.id;
        if (targetId) {
          event.preventDefault();
          setChatModeByTile((prev) => ({ ...prev, [targetId]: !prev[targetId] }));
        }
      } else if (event.key === "Escape") {
        setSpawnOpen(false);
        setRecipesOpen(false);
        setTokensOpen(false);
        setRemoteOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [selected, terminals]);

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

  const handleSpawnPane = async (preset: string, label: string, command?: string) => {
    const res = await fetch("/v1/control/panes", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        project_id: project,
        preset,
        label,
        command,
      }),
    });
    const body = (await res.json()) as { id?: string; error?: string };
    if (!res.ok) throw new Error(body.error || `spawn failed (${res.status})`);
    if (body.id) setSelected(body.id);
    await loadTerminals();
  };

  const handleWritePane = async (paneId: string, cmd: string) => {
    await fetch(`/v1/control/panes/${encodeURIComponent(paneId)}/write`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ input: cmd, newline: true }),
    });
  };

  const handleRunRecipe = async (command: string) => {
    const activeRunning =
      terminals.find((t) => t.id === selected && t.running && !t.archived) ??
      terminals.find((t) => t.running && !t.archived);
    if (activeRunning) {
      await handleWritePane(activeRunning.id, command);
      setSelected(activeRunning.id);
    } else {
      await handleSpawnPane("shell", "recipe-shell", command);
    }
  };

  const handleKillPane = async (paneId: string) => {
    await fetch(`/v1/control/panes/${encodeURIComponent(paneId)}/kill`, { method: "POST" });
    if (selected === paneId) setSelected(null);
    await loadTerminals();
  };

  const livePanes = terminals
    .filter((t) => t.running && !t.archived)
    .map((t) => ({ id: t.id, label: t.card_id || t.agent_id || t.id }));

  const visibleTerminals =
    layout === "focus" && selected
      ? terminals.filter((t) => t.id === selected)
      : terminals;

  return (
    <div className="daemon-link-host">
      <DaemonLinkBanner link={link} />
      <div className="control-room" data-link-phase={link.state.phase}>
        <header className="control-bar topbar" data-topbar="">
          <div className="mx-bar-left">
            <h1>Control Room</h1>
            <PresenceMark />
            <p className="status-pill" data-terminal-count={terminals.length}>
              {terminals.length} terminals
            </p>
          </div>
          <div className="mx-bar-actions">
            <button
              type="button"
              className="mx-btn-accent"
              data-mx-open-spawn=""
              onClick={() => setSpawnOpen(true)}
            >
              + New Pane
            </button>
            <div className="mx-seg" data-mx-layout={layout} role="group" aria-label="Pane layout">
              {(["grid", "split", "focus"] as const).map((m) => (
                <button
                  key={m}
                  type="button"
                  className={layout === m ? "is-active" : ""}
                  data-mx-layout-btn={m}
                  onClick={() => setLayout(m)}
                >
                  {m === "grid" ? "Grid" : m === "split" ? "Split" : "Focus"}
                </button>
              ))}
            </div>
            <button
              type="button"
              className="mx-btn"
              data-mx-open-recipes=""
              onClick={() => setRecipesOpen(true)}
            >
              Recipes <kbd>Ctrl+J</kbd>
            </button>
            <button
              type="button"
              className={`mx-btn ${roomOpen ? "is-active-chip" : ""}`}
              data-mx-open-room=""
              onClick={() => setRoomOpen((o) => !o)}
            >
              Room Bus
            </button>
            <button
              type="button"
              className="mx-btn"
              data-mx-open-tokens=""
              onClick={() => setTokensOpen(true)}
            >
              Tokens{" "}
              <span className="mono">{(tokens?.total_tokens ?? 0).toLocaleString()}</span>
            </button>
            <button
              type="button"
              className="mx-btn"
              data-mx-open-remote=""
              onClick={() => setRemoteOpen(true)}
            >
              Remote
            </button>
          </div>
        </header>
        {error ? <p className="status">{error}</p> : null}

        <ControlRoomBusPanel
          open={roomOpen}
          panes={livePanes}
          selectedPaneId={selected}
          onMessagePosted={() => void refreshTokens()}
        />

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
          <section className={`terminal-wall mx-wall-${layout}`} data-terminal-wall>
            {terminals.length === 0 ? (
              <div className="terminal-wall-empty">
                <p className="empty-title">Terminal wall is quiet</p>
                <p data-empty="wall">no terminals</p>
                <p className="empty-hint">
                  Spawn a live shell, Dev Server, or installed coding agent CLI directly here, or start an agent from the Board.
                </p>
                <div className="mx-empty-actions">
                  <button
                    type="button"
                    className="mx-btn-accent"
                    onClick={() => setSpawnOpen(true)}
                  >
                    + Spawn Live Pane
                  </button>
                  <a className="terminal-wall-cta" href="/board">
                    Open Board →
                  </a>
                </div>
              </div>
            ) : null}
            {visibleTerminals.map((session) => {
              const inChatMode = Boolean(chatModeByTile[session.id]);
              return (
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
                    <button
                      type="button"
                      className="mx-tile-title-btn"
                      data-inspect={session.id}
                      title={`${session.project_id || "no project"} · ${session.card_id || session.id} · ${session.agent_id || "shell"} (${session.owner})`}
                      onClick={() => setSelected(session.id)}
                    >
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
                      <span className="mx-tile-primary">{session.card_id || session.id}</span>
                      <span className="mx-tile-sub">
                        {session.agent_id || "shell"}
                        {session.project_id ? ` · ${session.project_id}` : ""}
                      </span>
                    </button>
                    {session.needs_input ? <span data-waiting-label>waiting for input</span> : null}
                    {session.archived ? <span data-archived-label>archived</span> : null}
                    {!session.archived ? (
                      <div className="mx-tile-tools">
                        <button
                          type="button"
                          className={`mx-tile-btn ${inChatMode ? "is-on" : ""}`}
                          data-tile-chat-toggle={session.id}
                          title="Toggle Terminal / Structured Chat View (Shift+Ctrl+A)"
                          onClick={() =>
                            setChatModeByTile((prev) => ({
                              ...prev,
                              [session.id]: !prev[session.id],
                            }))
                          }
                        >
                          {inChatMode ? "PTY" : "Chat"}
                        </button>
                        <button
                          type="button"
                          className="mx-tile-btn"
                          title="Focus / Unfocus pane"
                          onClick={() => {
                            if (layout === "focus" && selected === session.id) {
                              setLayout("grid");
                            } else {
                              setSelected(session.id);
                              setLayout("focus");
                            }
                          }}
                        >
                          {layout === "focus" && selected === session.id ? "Grid" : "Max"}
                        </button>
                        {session.owner === "human" && session.running ? (
                          <button
                            type="button"
                            className="mx-tile-btn mx-tile-kill"
                            data-tile-kill={session.id}
                            title="Terminate PTY session"
                            onClick={() => void handleKillPane(session.id)}
                          >
                            ×
                          </button>
                        ) : null}
                      </div>
                    ) : null}
                  </header>
                  {inChatMode && !session.archived ? (
                    <PaneChatView id={session.id} onSendCommand={handleWritePane} />
                  ) : (
                    <WallTerminal
                      id={session.id}
                      streamBase={streamBase}
                      archived={session.archived === true}
                    />
                  )}
                </article>
              );
            })}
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

        <HostTelemetryHud telemetry={telemetry} />
        <ControlRoomPage />

        <NewPaneModal
          open={spawnOpen}
          onClose={() => setSpawnOpen(false)}
          onSpawn={handleSpawnPane}
        />
        <CommandRecipesDrawer
          open={recipesOpen}
          activePaneId={selected}
          onClose={() => setRecipesOpen(false)}
          onRunRecipe={handleRunRecipe}
        />
        <TokenMeterModal
          open={tokensOpen}
          tokens={tokens}
          onClose={() => setTokensOpen(false)}
        />
        <RemoteAccessModal
          open={remoteOpen}
          panes={livePanes}
          onClose={() => setRemoteOpen(false)}
        />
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
