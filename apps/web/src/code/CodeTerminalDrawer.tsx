import { useCallback, useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { attachTerminalTheme, readTerminalTheme } from "../theme/terminalTheme";

interface Props {
  project: string;
  workspaceRoot: string;
  open: boolean;
  onClose: () => void;
  externalTerminalId?: string | null;
  externalLabel?: string | null;
}

export function CodeTerminalDrawer({
  project,
  workspaceRoot,
  open,
  onClose,
  externalTerminalId,
  externalLabel,
}: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const [terminalId, setTerminalId] = useState<string | null>(null);
  const [shellLabel, setShellLabel] = useState<string>("");
  const [status, setStatus] = useState<"idle" | "spawning" | "connected" | "closed" | "error">("idle");
  const [error, setError] = useState<string | null>(null);
  const [spawnEpoch, setSpawnEpoch] = useState(0);
  const [preferLocal, setPreferLocal] = useState(false);

  useEffect(() => {
    if (externalTerminalId) {
      setPreferLocal(false);
    }
  }, [externalTerminalId]);

  const spawnShell = useCallback(async () => {
    setStatus("spawning");
    setError(null);
    try {
      const response = await fetch("/v1/code/terminal", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: workspaceRoot || null,
          cols: 112,
          rows: 14,
        }),
      });
      const body = await response.json();
      if (!response.ok) {
        throw new Error(body?.error || `terminal spawn failed (${response.status})`);
      }
      setTerminalId(body.terminal_id);
      setShellLabel(body.shell || "shell");
    } catch (err) {
      setStatus("error");
      setError(err instanceof Error ? err.message : "Could not start terminal");
    }
  }, [project, workspaceRoot]);

  // Attach external VM PTY if supplied, else spawn workspace shell when opened
  useEffect(() => {
    if (!open) return;
    if (externalTerminalId && !preferLocal) {
      setError(null);
      setStatus("spawning");
      setTerminalId(externalTerminalId);
      setShellLabel(externalLabel || "VM shell");
      return;
    }
    setTerminalId(null);
    void spawnShell();
  }, [open, workspaceRoot, spawnEpoch, spawnShell, externalTerminalId, externalLabel, preferLocal]);

  useEffect(() => {
    if (!open || !terminalId || !hostRef.current) return;
    const node = hostRef.current;
    node.innerHTML = "";
    const term = new Terminal({
      convertEol: false,
      fontFamily: 'ui-monospace, "SF Mono", Menlo, monospace',
      fontSize: 12.5,
      lineHeight: 1.35,
      cursorBlink: true,
      theme: readTerminalTheme(),
      rows: 12,
    });
    term.open(node);
    const detachTheme = attachTerminalTheme(term);

    const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    const socket = new WebSocket(
      `${protocol}//${window.location.host}/v1/terminals/${encodeURIComponent(terminalId)}/attach`,
    );
    socket.binaryType = "arraybuffer";
    socket.onopen = () => {
      setStatus("connected");
      term.focus();
    };
    socket.onmessage = (message) => {
      if (message.data instanceof ArrayBuffer) {
        term.write(new Uint8Array(message.data));
      } else if (typeof message.data === "string") {
        term.write(message.data);
      }
    };
    socket.onerror = () => {
      setStatus("error");
      setError("PTY WebSocket connection failed");
    };
    socket.onclose = () => {
      setStatus((prev) => (prev === "error" ? prev : "closed"));
    };

    const sub = term.onData((data) => {
      if (socket.readyState === WebSocket.OPEN) {
        socket.send(data);
      }
    });

    return () => {
      sub.dispose();
      detachTheme();
      socket.close();
      term.dispose();
    };
  }, [open, terminalId]);

  if (!open) return null;

  return (
    <section className="code-terminal-drawer" data-code-terminal="" aria-label="Integrated terminal">
      <header className="code-terminal-bar">
        <div className="code-terminal-meta">
          <span
            className={`code-term-dot ${status === "connected" ? "is-live" : status === "error" ? "is-err" : ""}`}
            aria-hidden="true"
          />
          <strong>Terminal</strong>
          {shellLabel ? <span className="mono muted">{shellLabel}</span> : null}
          {workspaceRoot ? (
            <span className="mono muted code-term-cwd" title={workspaceRoot}>
              {workspaceRoot}
            </span>
          ) : null}
          {terminalId ? (
            <span className="mono muted" data-code-terminal-id={terminalId}>
              #{terminalId.slice(0, 8)}
            </span>
          ) : null}
        </div>
        <div className="code-terminal-actions">
          <button
            type="button"
            className="code-mini-btn"
            onClick={() => {
              setPreferLocal(true);
              setSpawnEpoch((n) => n + 1);
            }}
            title="Start a fresh shell in this workspace"
          >
            New shell
          </button>
          <button type="button" className="code-mini-btn" onClick={onClose} title="Hide terminal (Ctrl+`)">
            Hide
          </button>
        </div>
      </header>
      {error ? <p className="code-term-err">{error}</p> : null}
      <div ref={hostRef} className="code-terminal-host" data-code-terminal-status={status} />
    </section>
  );
}
