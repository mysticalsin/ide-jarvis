import { useCallback, useEffect, useState, type FormEvent } from "react";

export interface CliCatalogItem {
  id: string;
  name: string;
  binary: string;
  category: string;
  description: string;
  installed: boolean;
  resolved_path: string | null;
}

export interface CommandRecipe {
  id: string;
  title: string;
  category: string;
  command: string;
  description: string;
  keywords: string[];
  builtin: boolean;
}

export interface RoomMessage {
  id: string;
  ts_ms: number;
  sender: string;
  target: string;
  mode: string;
  body: string;
  pane_id: string | null;
  delivered_to_pty: boolean;
  harness_name: string | null;
  model: string | null;
}

export interface HostTelemetry {
  measured: boolean;
  cpu_cores: number;
  load_1m: number;
  load_5m: number;
  load_15m: number;
  mem_used_mb: number;
  mem_total_mb: number;
  mem_used_pct: number;
  disk_used_pct: number;
  disk_avail_gb: number;
  disk_total_gb: number;
  uptime_secs: number;
  listening_ports: number[];
}

export interface TokenMeterData {
  measured: boolean;
  total_calls: number;
  total_tokens_in: number;
  total_tokens_out: number;
  total_tokens: number;
  total_scrubbed_secrets: number;
  window_5h_tokens: number;
  window_24h_tokens: number;
  window_7d_tokens: number;
  providers: Array<{
    provider_id: string;
    provider_name: string;
    family: string;
    last_model: string;
    calls: number;
    tokens_in: number;
    tokens_out: number;
    total_tokens: number;
    window_5h_tokens: number;
    window_7d_tokens: number;
    avg_latency_ms: number;
  }>;
}

export interface RemoteAccessState {
  addresses: Array<{ kind: string; ip: string }>;
  pairings: Array<{
    code: string;
    label: string;
    created_at_ms: number;
    expires_at_ms: number;
    revoked: boolean;
  }>;
  pane_shares: Array<{
    pane_id: string;
    mode: string;
    expires_at_ms: number | null;
  }>;
}

interface ChatTurn {
  index: number;
  kind: "command" | "output" | "prompt";
  text: string;
}

function formatUptime(secs: number): string {
  const days = Math.floor(secs / 86400);
  const hours = Math.floor((secs % 86400) / 3600);
  const mins = Math.floor((secs % 3600) / 60);
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${mins}m`;
  return `${mins}m`;
}

export function PaneChatView({
  id,
  onSendCommand,
}: {
  id: string;
  onSendCommand: (paneId: string, cmd: string) => Promise<void>;
}) {
  const [turns, setTurns] = useState<ChatTurn[]>([]);
  const [input, setInput] = useState("");
  const [sending, setSending] = useState(false);

  useEffect(() => {
    let active = true;
    const load = async () => {
      try {
        const res = await fetch(`/v1/control/panes/${encodeURIComponent(id)}/chat?limit=160`, {
          cache: "no-store",
        });
        if (!res.ok) return;
        const body = (await res.json()) as { turns?: ChatTurn[] };
        if (active) setTurns(body.turns ?? []);
      } catch {
        // ignore transient poll error
      }
    };
    void load();
    const timer = window.setInterval(() => void load(), 700);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [id]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const cmd = input.trim();
    if (!cmd || sending) return;
    setSending(true);
    try {
      await onSendCommand(id, cmd);
      setInput("");
    } finally {
      setSending(false);
    }
  };

  return (
    <div className="mx-chat-view" data-tile-chat-view={id}>
      <div className="mx-chat-scroll">
        {turns.length === 0 ? (
          <p className="muted mx-chat-empty">Waiting for terminal output…</p>
        ) : (
          turns.map((t) => (
            <div key={t.index} className={`mx-chat-turn mx-chat-${t.kind}`}>
              <span className="mx-chat-badge mono">
                {t.kind === "command" ? "CMD" : t.kind === "prompt" ? "ASK" : "OUT"}
              </span>
              <pre className="mono">{t.text}</pre>
            </div>
          ))
        )}
      </div>
      <form className="mx-chat-input-row" onSubmit={(e) => void handleSubmit(e)}>
        <input
          type="text"
          data-tile-chat-input={id}
          value={input}
          onChange={(e) => setInput(e.target.value)}
          placeholder="Send command or answer prompt (Enter)…"
        />
        <button type="submit" className="mx-btn-accent" disabled={sending || !input.trim()}>
          Send
        </button>
      </form>
    </div>
  );
}

export function NewPaneModal({
  open,
  onClose,
  onSpawn,
}: {
  open: boolean;
  onClose: () => void;
  onSpawn: (preset: string, label: string, command?: string) => Promise<void>;
}) {
  const [clis, setClis] = useState<CliCatalogItem[]>([]);
  const [label, setLabel] = useState("");
  const [command, setCommand] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    void fetch("/v1/control/cli-catalog", { cache: "no-store" })
      .then((r) => (r.ok ? r.json() : null))
      .then((body: { clis?: CliCatalogItem[] } | null) => {
        if (body?.clis) setClis(body.clis);
      })
      .catch(() => {});
  }, [open]);

  if (!open) return null;

  const launch = async (preset: string, fallbackLabel: string) => {
    setBusy(preset);
    setError(null);
    try {
      await onSpawn(preset, label.trim() || fallbackLabel, command.trim() || undefined);
      setLabel("");
      setCommand("");
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to spawn pane");
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="mx-modal-backdrop" data-mx-new-pane="" onClick={onClose}>
      <div className="mx-modal" onClick={(e) => e.stopPropagation()}>
        <header className="mx-modal-head">
          <div>
            <strong>Spawn Live PTY Pane</strong>
            <span className="muted"> · Real local shell or installed agent CLI on PATH</span>
          </div>
          <button type="button" className="mx-btn" onClick={onClose}>
            Esc
          </button>
        </header>
        <div className="mx-modal-body">
          <div className="mx-form-row">
            <label>
              Pane label (optional)
              <input
                type="text"
                data-mx-spawn-label=""
                value={label}
                onChange={(e) => setLabel(e.target.value)}
                placeholder="e.g. api-server, qa-watch, ops"
              />
            </label>
            <label>
              Startup command (optional)
              <input
                type="text"
                data-mx-spawn-cmd=""
                value={command}
                onChange={(e) => setCommand(e.target.value)}
                placeholder="e.g. git status -sb"
              />
            </label>
          </div>
          {error ? <p className="mx-err">{error}</p> : null}
          <div className="mx-section-label">Quick Workspace Panes</div>
          <div className="mx-preset-grid">
            {[
              { id: "shell", title: "Interactive Shell", desc: "Real login shell in workspace" },
              { id: "dev", title: "Dev Server", desc: "Dedicated live service pane" },
              { id: "tests", title: "Test Runner", desc: "Watch & run unit/E2E suites" },
              { id: "logs", title: "Git & Logs", desc: "Inspect recent commits & tail logs" },
            ].map((p) => (
              <button
                key={p.id}
                type="button"
                className="mx-preset-btn"
                data-mx-spawn-preset={p.id}
                disabled={busy !== null}
                onClick={() => void launch(p.id, p.title)}
              >
                <strong>{p.title}</strong>
                <span className="muted">{p.desc}</span>
              </button>
            ))}
          </div>

          <div className="mx-section-label">
            Detected Agent &amp; Dev CLIs ({clis.filter((c) => c.installed).length}/{clis.length} installed)
          </div>
          <div className="mx-cli-grid">
            {clis
              .filter((c) => c.id !== "shell")
              .map((cli) => (
                <button
                  key={cli.id}
                  type="button"
                  className={`mx-cli-item ${cli.installed ? "is-ready" : "is-missing"}`}
                  data-mx-cli={cli.id}
                  data-mx-cli-installed={cli.installed ? "yes" : "no"}
                  disabled={!cli.installed || busy !== null}
                  title={cli.resolved_path || `${cli.binary} not found on PATH`}
                  onClick={() => void launch(cli.id, cli.name)}
                >
                  <span className="mx-cli-top">
                    <strong>{cli.name}</strong>
                    <span className={`mx-pill ${cli.installed ? "is-pass" : ""}`}>
                      {cli.installed ? "Installed" : "Not on PATH"}
                    </span>
                  </span>
                  <span className="muted">{cli.description}</span>
                </button>
              ))}
          </div>
        </div>
      </div>
    </div>
  );
}

export function CommandRecipesDrawer({
  open,
  activePaneId,
  onClose,
  onRunRecipe,
}: {
  open: boolean;
  activePaneId: string | null;
  onClose: () => void;
  onRunRecipe: (command: string) => Promise<void>;
}) {
  const [query, setQuery] = useState("");
  const [recipes, setRecipes] = useState<CommandRecipe[]>([]);
  const [adding, setAdding] = useState(false);
  const [newTitle, setNewTitle] = useState("");
  const [newCmd, setNewCmd] = useState("");
  const [newCat, setNewCat] = useState("Custom");
  const [feedback, setFeedback] = useState<string | null>(null);

  const load = useCallback(async (q: string) => {
    const res = await fetch(`/v1/control/recipes?q=${encodeURIComponent(q)}`, { cache: "no-store" });
    if (!res.ok) return;
    const body = (await res.json()) as { recipes?: CommandRecipe[] };
    setRecipes(body.recipes ?? []);
  }, []);

  useEffect(() => {
    if (!open) return;
    const t = window.setTimeout(() => void load(query), 80);
    return () => window.clearTimeout(t);
  }, [open, query, load]);

  if (!open) return null;

  const handleSaveRecipe = async (e: FormEvent) => {
    e.preventDefault();
    if (!newTitle.trim() || !newCmd.trim()) return;
    const res = await fetch("/v1/control/recipes", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ title: newTitle.trim(), category: newCat.trim() || "Custom", command: newCmd.trim() }),
    });
    if (res.ok) {
      setNewTitle("");
      setNewCmd("");
      setAdding(false);
      void load(query);
    }
  };

  return (
    <div className="mx-modal-backdrop" data-mx-recipes="" onClick={onClose}>
      <div className="mx-modal mx-modal-wide" onClick={(e) => e.stopPropagation()}>
        <header className="mx-modal-head">
          <div>
            <strong>Command Recipes</strong>
            <span className="muted"> · Fixed auditable local commands (Ctrl+J)</span>
          </div>
          <div className="mx-head-actions">
            <button type="button" className="mx-btn" onClick={() => setAdding((v) => !v)}>
              {adding ? "Cancel" : "+ Custom Recipe"}
            </button>
            <button type="button" className="mx-btn" onClick={onClose}>
              Esc
            </button>
          </div>
        </header>
        <div className="mx-modal-body">
          <input
            autoFocus
            type="text"
            className="mx-search-input"
            data-mx-recipe-search=""
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search recipes by keyword (git, worktree, ports, disk, memory, rust, docker)…"
          />
          {!activePaneId ? (
            <p className="muted mx-note">
              No live terminal selected — clicking Insert &amp; Run will spawn a shell pane automatically.
            </p>
          ) : null}
          {feedback ? (
            <p className="mx-ok" data-mx-recipe-feedback="">
              {feedback}
            </p>
          ) : null}

          {adding ? (
            <form className="mx-recipe-add" onSubmit={(e) => void handleSaveRecipe(e)}>
              <input
                type="text"
                data-mx-recipe-new-title=""
                placeholder="Recipe title"
                value={newTitle}
                onChange={(e) => setNewTitle(e.target.value)}
              />
              <input
                type="text"
                data-mx-recipe-new-cat=""
                placeholder="Category"
                value={newCat}
                onChange={(e) => setNewCat(e.target.value)}
              />
              <input
                type="text"
                className="mono"
                data-mx-recipe-new-cmd=""
                placeholder="Shell command (e.g. cargo test --workspace)"
                value={newCmd}
                onChange={(e) => setNewCmd(e.target.value)}
              />
              <button type="submit" className="mx-btn-accent" data-mx-recipe-save="">
                Save Recipe
              </button>
            </form>
          ) : null}

          <div className="mx-recipe-list">
            {recipes.map((r) => (
              <div key={r.id} className="mx-recipe-row" data-mx-recipe={r.id}>
                <div className="mx-recipe-meta">
                  <div className="mx-recipe-title-line">
                    <span className="mx-pill">{r.category}</span>
                    <strong>{r.title}</strong>
                    <span className="muted">{r.description}</span>
                  </div>
                  <code className="mono mx-recipe-cmd">{r.command}</code>
                </div>
                <button
                  type="button"
                  className="mx-btn-pass"
                  data-mx-recipe-run={r.id}
                  onClick={() => {
                    void onRunRecipe(r.command).then(() => {
                      setFeedback(`Sent "${r.title}" to live terminal`);
                      window.setTimeout(() => setFeedback(null), 2200);
                    });
                  }}
                >
                  Insert &amp; Run
                </button>
              </div>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}

export function TokenMeterModal({
  open,
  tokens,
  onClose,
}: {
  open: boolean;
  tokens: TokenMeterData | null;
  onClose: () => void;
}) {
  if (!open) return null;
  return (
    <div className="mx-modal-backdrop" data-mx-tokens="" onClick={onClose}>
      <div className="mx-modal" onClick={(e) => e.stopPropagation()}>
        <header className="mx-modal-head">
          <div>
            <strong>Measured Token Meter</strong>
            <span className="muted"> · Real usage recorded by jarvisd LLM gateway</span>
          </div>
          <button type="button" className="mx-btn" onClick={onClose}>
            Esc
          </button>
        </header>
        <div className="mx-modal-body">
          <div className="mx-kpi-strip">
            <div className="mx-kpi">
              <span className="muted">5h Window</span>
              <strong className="mono">{(tokens?.window_5h_tokens ?? 0).toLocaleString()}</strong>
            </div>
            <div className="mx-kpi">
              <span className="muted">24h Window</span>
              <strong className="mono">{(tokens?.window_24h_tokens ?? 0).toLocaleString()}</strong>
            </div>
            <div className="mx-kpi">
              <span className="muted">7d Total</span>
              <strong className="mono">{(tokens?.window_7d_tokens ?? 0).toLocaleString()}</strong>
            </div>
            <div className="mx-kpi">
              <span className="muted">LLM Calls</span>
              <strong className="mono">{tokens?.total_calls ?? 0}</strong>
            </div>
            <div className="mx-kpi">
              <span className="muted">Secrets Scrubbed</span>
              <strong className="mono">{tokens?.total_scrubbed_secrets ?? 0}</strong>
            </div>
          </div>

          {!tokens || tokens.providers.length === 0 ? (
            <p className="muted mx-note">
              No LLM completions recorded yet. Connect a model in <a href="/models">Models &amp; LLMs</a> or run an Inline Edit / Composer turn to see measured usage here.
            </p>
          ) : (
            <table className="mx-table">
              <thead>
                <tr>
                  <th>Provider</th>
                  <th>Last Model</th>
                  <th>Calls</th>
                  <th>5h Tokens</th>
                  <th>Total Tokens</th>
                  <th>Avg Latency</th>
                </tr>
              </thead>
              <tbody>
                {tokens.providers.map((p) => (
                  <tr key={p.provider_id} data-mx-token-provider={p.provider_id}>
                    <td>
                      <strong>{p.provider_name}</strong> <span className="muted mono">{p.family}</span>
                    </td>
                    <td className="mono">{p.last_model}</td>
                    <td className="mono">{p.calls}</td>
                    <td className="mono">{p.window_5h_tokens.toLocaleString()}</td>
                    <td className="mono">{p.total_tokens.toLocaleString()}</td>
                    <td className="mono">{p.avg_latency_ms} ms</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>
    </div>
  );
}

export function RemoteAccessModal({
  open,
  panes,
  onClose,
}: {
  open: boolean;
  panes: Array<{ id: string; label: string }>;
  onClose: () => void;
}) {
  const [state, setState] = useState<RemoteAccessState | null>(null);
  const [label, setLabel] = useState("Mobile Companion");
  const [ttl, setTtl] = useState("30");

  const reload = useCallback(async () => {
    const res = await fetch("/v1/control/remote", { cache: "no-store" });
    if (res.ok) setState((await res.json()) as RemoteAccessState);
  }, []);

  useEffect(() => {
    if (open) void reload();
  }, [open, reload]);

  if (!open) return null;

  const handlePair = async (e: FormEvent) => {
    e.preventDefault();
    const res = await fetch("/v1/control/remote/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ label: label.trim() || "Companion", ttl_mins: Number(ttl) || 30 }),
    });
    if (res.ok) void reload();
  };

  const handleRevoke = async (code: string) => {
    await fetch(`/v1/control/remote/pair/${encodeURIComponent(code)}`, { method: "DELETE" });
    void reload();
  };

  const handleShareMode = async (paneId: string, mode: string) => {
    await fetch("/v1/control/remote/share", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ pane_id: paneId, mode, ttl_mins: 60 }),
    });
    void reload();
  };

  const shareMap = new Map((state?.pane_shares ?? []).map((s) => [s.pane_id, s.mode]));

  return (
    <div className="mx-modal-backdrop" data-mx-remote="" onClick={onClose}>
      <div className="mx-modal" onClick={(e) => e.stopPropagation()}>
        <header className="mx-modal-head">
          <div>
            <strong>Remote Access &amp; Pane Sharing</strong>
            <span className="muted"> · Off by default · Scoped View/Control + Instant Revoke</span>
          </div>
          <button type="button" className="mx-btn" onClick={onClose}>
            Esc
          </button>
        </header>
        <div className="mx-modal-body">
          <div className="mx-section-label">Host Network Interfaces</div>
          <div className="mx-chip-row">
            {(state?.addresses ?? []).map((a) => (
              <span key={`${a.kind}-${a.ip}`} className="mx-pill mono">
                {a.kind.toUpperCase()} · {a.ip}:{window.location.port || "7341"}
              </span>
            ))}
          </div>

          <div className="mx-section-label">6-Character Pairing Codes</div>
          <form className="mx-pair-form" onSubmit={(e) => void handlePair(e)}>
            <input
              type="text"
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              placeholder="Device label"
            />
            <select value={ttl} onChange={(e) => setTtl(e.target.value)}>
              <option value="15">15 min</option>
              <option value="60">1 hour</option>
              <option value="480">8 hours</option>
            </select>
            <button type="submit" className="mx-btn-accent" data-mx-pair-btn="">
              Generate Code
            </button>
          </form>

          {(state?.pairings ?? []).length > 0 ? (
            <div className="mx-pair-list">
              {state?.pairings.map((p) => (
                <div key={p.code} className="mx-pair-row" data-mx-pair-code={p.code}>
                  <code className="mono mx-code-big">{p.code}</code>
                  <span>{p.label}</span>
                  <button
                    type="button"
                    className="mx-btn"
                    data-mx-revoke-code={p.code}
                    onClick={() => void handleRevoke(p.code)}
                  >
                    Revoke
                  </button>
                </div>
              ))}
            </div>
          ) : (
            <p className="muted mx-note">No active pairing codes.</p>
          )}

          <div className="mx-section-label">Per-Pane Sharing Policy</div>
          {panes.length === 0 ? (
            <p className="muted mx-note">Spawn a live pane to configure sharing.</p>
          ) : (
            <div className="mx-share-list">
              {panes.map((pane) => {
                const mode = shareMap.get(pane.id) ?? "off";
                return (
                  <div key={pane.id} className="mx-share-row" data-mx-share-pane={pane.id}>
                    <span className="mono">{pane.label}</span>
                    <div className="mx-seg">
                      {(["off", "view", "control"] as const).map((m) => (
                        <button
                          key={m}
                          type="button"
                          className={mode === m ? "is-active" : ""}
                          data-mx-share-set={`${pane.id}:${m}`}
                          onClick={() => void handleShareMode(pane.id, m)}
                        >
                          {m === "off" ? "Off" : m === "view" ? "View only" : "Control"}
                        </button>
                      ))}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

export function ControlRoomBusPanel({
  open,
  panes,
  selectedPaneId,
  onMessagePosted,
}: {
  open: boolean;
  panes: Array<{ id: string; label: string }>;
  selectedPaneId: string | null;
  onMessagePosted?: () => void;
}) {
  const [messages, setMessages] = useState<RoomMessage[]>([]);
  const [target, setTarget] = useState("Everyone");
  const [mode, setMode] = useState<"probe" | "execute">("probe");
  const [body, setBody] = useState("");
  const [deliverToPty, setDeliverToPty] = useState(false);
  const [askLlm, setAskLlm] = useState(true);
  const [sending, setSending] = useState(false);

  const reload = useCallback(async () => {
    const res = await fetch("/v1/control/room", { cache: "no-store" });
    if (!res.ok) return;
    const data = (await res.json()) as { messages?: RoomMessage[] };
    setMessages(data.messages ?? []);
  }, []);

  useEffect(() => {
    if (!open) return;
    void reload();
    const t = window.setInterval(() => void reload(), 2500);
    return () => window.clearInterval(t);
  }, [open, reload]);

  if (!open) return null;

  const handleSend = async (e: FormEvent) => {
    e.preventDefault();
    if (!body.trim() || sending) return;
    setSending(true);
    try {
      const targetPane = panes.find((p) => p.label === target || p.id === target)?.id ?? selectedPaneId;
      const res = await fetch("/v1/control/room/messages", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          sender: "Operator",
          target,
          mode,
          body: body.trim(),
          pane_id: targetPane,
          deliver_to_pty: deliverToPty && Boolean(targetPane),
          ask_llm: askLlm,
        }),
      });
      if (res.ok) {
        setBody("");
        await reload();
        onMessagePosted?.();
      }
    } finally {
      setSending(false);
    }
  };

  return (
    <section className="mx-room-panel" data-mx-room="" aria-label="Control Room Agent Bus">
      <header className="mx-room-head">
        <div>
          <strong>Agent Control Room Bus</strong>
          <span className="muted"> · Multi-agent coordination (@mention · Probe / Execute)</span>
        </div>
        <a
          className="mx-btn"
          href="/v1/control/room/export.md"
          download="control-room-transcript.md"
          data-mx-room-export=""
        >
          Export .md
        </a>
      </header>
      <div className="mx-room-feed" data-mx-room-feed="">
        {messages.length === 0 ? (
          <p className="muted mx-note">
            Post a Probe or Execute message to coordinate live panes and connected AI coordinators.
          </p>
        ) : (
          messages.map((m) => (
            <article key={m.id} className="mx-room-msg" data-mx-room-msg={m.id}>
              <div className="mx-room-msg-head">
                <strong>{m.sender}</strong>
                <span className="muted">→ {m.target}</span>
                <span className={`mx-pill ${m.mode === "execute" ? "is-wait" : ""}`}>
                  {m.mode}
                </span>
                {m.harness_name ? <span className="mx-pill is-accent">{m.harness_name}</span> : null}
                {m.delivered_to_pty ? <span className="mx-pill is-pass">Sent to PTY</span> : null}
              </div>
              <p>{m.body}</p>
            </article>
          ))
        )}
      </div>
      <form className="mx-room-form" onSubmit={(e) => void handleSend(e)}>
        <div className="mx-room-controls">
          <select aria-label="Message target" value={target} onChange={(e) => setTarget(e.target.value)}>
            <option value="Everyone">@Everyone</option>
            {panes.map((p) => (
              <option key={p.id} value={p.label}>
                @{p.label}
              </option>
            ))}
          </select>
          <div className="mx-seg">
            <button
              type="button"
              className={mode === "probe" ? "is-active" : ""}
              onClick={() => setMode("probe")}
            >
              Probe
            </button>
            <button
              type="button"
              className={mode === "execute" ? "is-active" : ""}
              onClick={() => setMode("execute")}
            >
              Execute
            </button>
          </div>
          <label className="mx-check">
            <input
              type="checkbox"
              checked={deliverToPty}
              onChange={(e) => setDeliverToPty(e.target.checked)}
            />
            Inject PTY
          </label>
          <label className="mx-check">
            <input type="checkbox" checked={askLlm} onChange={(e) => setAskLlm(e.target.checked)} />
            AI Coordinator
          </label>
        </div>
        <div className="mx-room-input-row">
          <input
            type="text"
            data-mx-room-input=""
            value={body}
            onChange={(e) => setBody(e.target.value)}
            placeholder="Message the Control Room (e.g. Review auth diff before merge)…"
          />
          <button
            type="submit"
            className="mx-btn-accent"
            data-mx-room-send=""
            disabled={sending || !body.trim()}
          >
            {sending ? "Sending…" : "Post"}
          </button>
        </div>
      </form>
    </section>
  );
}

export function HostTelemetryHud({ telemetry }: { telemetry: HostTelemetry | null }) {
  if (!telemetry) return null;
  const ports = telemetry.listening_ports;
  const portTitle = ports.length > 0 ? `Listening TCP ports: ${ports.map((p) => `:${p}`).join(", ")}` : undefined;
  return (
    <footer className="mx-telemetry-hud mono" data-mx-telemetry="">
      <span>
        <strong>HOST</strong> {telemetry.cpu_cores}c · load {telemetry.load_1m.toFixed(2)}
      </span>
      <span>
        <strong>RAM</strong> {telemetry.mem_used_pct}% ({telemetry.mem_used_mb}/{telemetry.mem_total_mb} MB)
      </span>
      <span>
        <strong>DISK</strong> {telemetry.disk_used_pct}% ({telemetry.disk_avail_gb} GB free)
      </span>
      <span>
        <strong>UP</strong> {formatUptime(telemetry.uptime_secs)}
      </span>
      {ports.length > 0 ? (
        <span className="mx-ports-list" title={portTitle}>
          <strong>PORTS</strong> {ports.length} listening
        </span>
      ) : null}
    </footer>
  );
}
