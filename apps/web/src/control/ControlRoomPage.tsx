import { useCallback, useEffect, useState, type FormEvent } from "react";

interface SshHostRow {
  id: string;
  label: string;
  user: string;
  hostname: string;
  port: number;
  kind: string;
  card_id: string | null;
  connection: string;
  spawned: boolean;
}

interface PortConflict {
  port: number;
  sessions: string[];
  suggested_port: number | null;
}

interface ShellView {
  owner: string;
  card_id: string;
  cwd: string;
  spawned: boolean;
  allowed: boolean;
}

interface ProcessView {
  command: string;
  rss_bytes: number;
  cpu_ticks: number;
  cwd: string;
  exited: boolean;
  listening_ports: number[];
  pid: number;
}

interface Summary {
  retention_secs: number;
  retention_days: number;
  ssh_attach: string;
  hosts: SshHostRow[];
  conflicts: PortConflict[];
  shells: ShellView[];
  processes: ProcessView[];
}

interface ApiResult {
  status: number;
  body: Record<string, unknown>;
}

async function send(path: string, method: string, payload?: unknown): Promise<ApiResult> {
  const response = await fetch(path, {
    method,
    headers: payload === undefined ? undefined : { "content-type": "application/json" },
    body: payload === undefined ? undefined : JSON.stringify(payload),
  });
  const text = await response.text();
  if (!text) return { status: response.status, body: {} };
  try {
    return { status: response.status, body: JSON.parse(text) as Record<string, unknown> };
  } catch {
    return { status: response.status, body: { error: text } };
  }
}

function textOf(body: Record<string, unknown>, key: string): string {
  const value = body[key];
  return typeof value === "string" ? value : "";
}

export function ControlRoomPage() {
  const [summary, setSummary] = useState<Summary | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [label, setLabel] = useState("build box");
  const [user, setUser] = useState("dev");
  const [hostname, setHostname] = useState("shell.example");
  const [hostPort, setHostPort] = useState("22");
  const [hostCard, setHostCard] = useState("c1");
  const [kind, setKind] = useState("ssh");
  const [attach, setAttach] = useState<ApiResult | null>(null);
  const [shellOwner, setShellOwner] = useState("agent");
  const [shellCard, setShellCard] = useState("c1");
  const [shellProject, setShellProject] = useState("jarvis");
  const [shellCwd, setShellCwd] = useState("");
  const [shellWorkspace, setShellWorkspace] = useState("");
  const [shellResult, setShellResult] = useState<ApiResult | null>(null);
  const [claimSession, setClaimSession] = useState("lane-a");
  const [claimPort, setClaimPort] = useState("4000");
  const [scrollSession, setScrollSession] = useState("s1");
  const [scrollText, setScrollText] = useState("");
  const [scrollQuery, setScrollQuery] = useState("");
  const [scrollLines, setScrollLines] = useState<string[]>([]);
  const [inspectSession, setInspectSession] = useState("live");
  const [inspectPid, setInspectPid] = useState("");
  const [inspectWorkspace, setInspectWorkspace] = useState("");
  const [inspectCard, setInspectCard] = useState("c1");
  const [process, setProcess] = useState<ProcessView | null>(null);

  const reload = useCallback(async () => {
    const response = await fetch("/v1/control/summary");
    if (!response.ok) {
      setError(await response.text());
      return;
    }
    setSummary((await response.json()) as Summary);
    setError(null);
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  async function onRegister(event: FormEvent) {
    event.preventDefault();
    const result = await send("/v1/control/ssh/hosts", "POST", {
      label,
      user,
      hostname,
      port: Number(hostPort),
      kind,
      card_id: hostCard,
    });
    if (result.status !== 201) {
      setError(textOf(result.body, "error") || `register failed (${result.status})`);
      return;
    }
    await reload();
  }

  async function onAttach(host: SshHostRow) {
    const result = await send(`/v1/control/ssh/hosts/${host.id}/attach`, "POST", {
      owner: "agent",
      card_id: host.card_id ?? hostCard,
    });
    setAttach(result);
  }

  async function onPlace(event: FormEvent) {
    event.preventDefault();
    const result = await send("/v1/control/shells", "POST", {
      owner: shellOwner,
      card_id: shellCard,
      project_id: shellProject,
      cwd: shellCwd,
      workspace_root: shellWorkspace,
    });
    setShellResult(result);
    if (result.status === 201) await reload();
  }

  async function onClaim(event: FormEvent) {
    event.preventDefault();
    const result = await send("/v1/control/ports/claim", "POST", {
      session_id: claimSession,
      port: Number(claimPort),
    });
    if (result.status !== 200) {
      setError(textOf(result.body, "error") || `claim failed (${result.status})`);
      return;
    }
    await reload();
  }

  async function onRetain(event: FormEvent) {
    event.preventDefault();
    const result = await send(`/v1/control/scrollback/${scrollSession}`, "POST", { text: scrollText });
    if (result.status !== 201) {
      setError(textOf(result.body, "error") || `retain failed (${result.status})`);
      return;
    }
    await onSearch();
  }

  async function onSearch(event?: FormEvent) {
    event?.preventDefault();
    const params = new URLSearchParams({ q: scrollQuery });
    const result = await send(`/v1/control/scrollback/${scrollSession}?${params.toString()}`, "GET");
    const lines = Array.isArray(result.body.lines) ? result.body.lines : [];
    setScrollLines(
      lines.map((line) => {
        if (line && typeof line === "object" && "text" in line) {
          const value = (line as { text?: unknown }).text;
          return typeof value === "string" ? value : "";
        }
        return "";
      }),
    );
  }

  async function onInspect(event: FormEvent) {
    event.preventDefault();
    const result = await send(`/v1/control/sessions/${inspectSession}/inspect`, "POST", {
      pid: Number(inspectPid),
      workspace_root: inspectWorkspace,
      card_id: inspectCard,
      project_id: shellProject,
    });
    if (result.status !== 200) {
      setProcess(null);
      setError(textOf(result.body, "error") || `inspect failed (${result.status})`);
      return;
    }
    const measured = result.body.process;
    if (measured && typeof measured === "object") {
      setProcess(measured as ProcessView);
      setError(null);
    }
    await reload();
  }

  const retentionDays = summary?.retention_days ?? 0;
  const transport = summary?.ssh_attach ?? "";

  return (
    <section className="control-extensions" data-control-extensions>
      <header>
        <a href="/board">Board</a>
        <h1>Control Room</h1>
        <p data-retention-days={retentionDays}>
          Scrollback retention: {retentionDays} days ({summary?.retention_secs ?? 0} seconds)
        </p>
        <p data-ssh-transport={transport}>
          Live SSH sessions are <span className="mock-badge">{transport}</span>. Host records are stored on this machine.
        </p>
      </header>
      <p data-control-note="">
        SSH hosts, process measurements, port conflicts, and retained scrollback. The terminal wall above is the live session surface. SSH attach is MOCK.
      </p>
      {error ? (
        <p className="status" role="alert">
          {error}
        </p>
      ) : null}
      <div className="control-grid">
        <section className="panel">
          <h2>SSH hosts</h2>
          <form onSubmit={(event) => void onRegister(event)}>
            <label>
              Label
              <input data-host-label value={label} onChange={(event) => setLabel(event.target.value)} />
            </label>
            <label>
              User
              <input data-host-user value={user} onChange={(event) => setUser(event.target.value)} />
            </label>
            <label>
              Hostname
              <input data-host-name value={hostname} onChange={(event) => setHostname(event.target.value)} />
            </label>
            <label>
              Port
              <input data-host-port value={hostPort} onChange={(event) => setHostPort(event.target.value)} />
            </label>
            <label>
              Card
              <input data-host-card value={hostCard} onChange={(event) => setHostCard(event.target.value)} />
            </label>
            <label>
              Kind
              <select data-host-kind value={kind} onChange={(event) => setKind(event.target.value)}>
                <option value="ssh">ssh</option>
                <option value="workspace_vm">workspace_vm</option>
              </select>
            </label>
            <button type="submit" data-register-host>
              Register host
            </button>
          </form>
          <ul data-ssh-hosts>
            {(summary?.hosts ?? []).map((host) => (
              <li key={host.id} data-host-id={host.id} data-kind={host.kind}>
                {host.label} {host.user}@{host.hostname}:{host.port}
                <span className="mock-badge" data-connection={host.connection}>
                  {host.connection}
                </span>
                <button type="button" data-attach={host.id} onClick={() => void onAttach(host)}>
                  Attach
                </button>
              </li>
            ))}
          </ul>
          {attach ? (
            <p
              data-attach-result
              data-attach-status={attach.status}
              data-spawned={typeof attach.body.spawned === "boolean" ? String(attach.body.spawned) : undefined}
            >
              {attach.body.connection === "MOCK" ? <span className="mock-badge">MOCK</span> : null}
              {textOf(attach.body, "error") || textOf(attach.body, "reason")}
            </p>
          ) : null}
        </section>

        <section className="panel">
          <h2>Process inspector</h2>
          <form onSubmit={(event) => void onInspect(event)}>
            <label>
              Session
              <input data-inspect-session value={inspectSession} onChange={(event) => setInspectSession(event.target.value)} />
            </label>
            <label>
              PID
              <input data-pid value={inspectPid} onChange={(event) => setInspectPid(event.target.value)} />
            </label>
            <label>
              Workspace
              <input
                data-inspect-workspace
                value={inspectWorkspace}
                onChange={(event) => setInspectWorkspace(event.target.value)}
              />
            </label>
            <label>
              Card
              <input data-inspect-card value={inspectCard} onChange={(event) => setInspectCard(event.target.value)} />
            </label>
            <button type="submit" data-measure>
              Measure
            </button>
          </form>
          {process ? (
            <div data-process>
              <p data-command>{process.command}</p>
              <p data-rss>{process.rss_bytes}</p>
              <p data-cpu-ticks>{process.cpu_ticks}</p>
              <p data-cwd>{process.cwd}</p>
              <p data-exited>{String(process.exited)}</p>
              <p data-ports>{process.listening_ports.join(",") || "none"}</p>
            </div>
          ) : (
            <p data-empty="process">No process measured yet.</p>
          )}
        </section>

        <section className="panel">
          <h2>Port conflicts</h2>
          <form onSubmit={(event) => void onClaim(event)}>
            <label>
              Session
              <input data-claim-session value={claimSession} onChange={(event) => setClaimSession(event.target.value)} />
            </label>
            <label>
              Port
              <input data-claim-port value={claimPort} onChange={(event) => setClaimPort(event.target.value)} />
            </label>
            <button type="submit" data-claim>
              Claim port
            </button>
          </form>
          <ul data-conflicts>
            {(summary?.conflicts ?? []).map((conflict) => (
              <li key={conflict.port} data-port={conflict.port} data-suggested={conflict.suggested_port ?? ""}>
                {conflict.port}: {conflict.sessions.join(", ")}
                {conflict.suggested_port == null ? "" : ` next free ${conflict.suggested_port}`}
              </li>
            ))}
          </ul>
        </section>

        <section className="panel">
          <h2>Scrollback search</h2>
          <form onSubmit={(event) => void onRetain(event)}>
            <label>
              Session
              <input data-scroll-session value={scrollSession} onChange={(event) => setScrollSession(event.target.value)} />
            </label>
            <label>
              Line
              <input data-scroll-text value={scrollText} onChange={(event) => setScrollText(event.target.value)} />
            </label>
            <button type="submit" data-retain>
              Retain line
            </button>
          </form>
          <form onSubmit={(event) => void onSearch(event)}>
            <label>
              Query
              <input data-scroll-query value={scrollQuery} onChange={(event) => setScrollQuery(event.target.value)} />
            </label>
            <button type="submit" data-search>
              Search
            </button>
          </form>
          <ul data-scrollback>
            {scrollLines.map((line, index) => (
              <li key={`${line}-${index}`}>{line}</li>
            ))}
          </ul>
        </section>

        <section className="panel">
          <h2>Shell placement</h2>
          <form onSubmit={(event) => void onPlace(event)}>
            <label>
              Owner
              <select data-shell-owner value={shellOwner} onChange={(event) => setShellOwner(event.target.value)}>
                <option value="agent">agent</option>
                <option value="human">human</option>
              </select>
            </label>
            <label>
              Project
              <input data-shell-project value={shellProject} onChange={(event) => setShellProject(event.target.value)} />
            </label>
            <label>
              Card
              <input data-shell-card value={shellCard} onChange={(event) => setShellCard(event.target.value)} />
            </label>
            <label>
              Workspace
              <input
                data-shell-workspace
                value={shellWorkspace}
                onChange={(event) => setShellWorkspace(event.target.value)}
              />
            </label>
            <label>
              Cwd
              <input data-shell-cwd value={shellCwd} onChange={(event) => setShellCwd(event.target.value)} />
            </label>
            <button type="submit" data-place-shell>
              Record placement
            </button>
          </form>
          {shellResult ? (
            <p
              data-shell-result
              data-spawned={typeof shellResult.body.spawned === "boolean" ? String(shellResult.body.spawned) : undefined}
            >
              {textOf(shellResult.body, "error") || `recorded spawned ${String(shellResult.body.spawned)}`}
            </p>
          ) : null}
          <ul data-shells>
            {(summary?.shells ?? []).map((shell) => (
              <li key={`${shell.owner}-${shell.card_id}`}>
                {shell.owner} {shell.card_id} spawned {String(shell.spawned)}
              </li>
            ))}
          </ul>
        </section>
      </div>
    </section>
  );
}
