import { useCallback, useEffect, useState } from "react";
import { isMockRoster, MOCK_ROSTER, parseRoster, type Roster, type RosterSession } from "./model";

type Status = "loading" | "ready" | "unavailable";

export function RosterPage({ search }: { search: string }) {
  const fixture = new URLSearchParams(search).get("fixture") === "mock";
  const [status, setStatus] = useState<Status>(fixture ? "ready" : "loading");
  const [roster, setRoster] = useState<Roster | null>(fixture ? MOCK_ROSTER : null);

  const load = useCallback(async () => {
    if (fixture) {
      setRoster(MOCK_ROSTER);
      setStatus("ready");
      return;
    }
    try {
      const response = await fetch("/v1/roster", { cache: "no-store" });
      if (!response.ok) {
        setRoster(null);
        setStatus("unavailable");
        return;
      }
      const parsed = parseRoster(await response.json());
      if (!parsed) {
        setRoster(null);
        setStatus("unavailable");
        return;
      }
      setRoster(parsed);
      setStatus("ready");
    } catch {
      setRoster(null);
      setStatus("unavailable");
    }
  }, [fixture]);

  useEffect(() => {
    void load();
    if (fixture) return;
    const timer = window.setInterval(() => void load(), 2000);
    return () => window.clearInterval(timer);
  }, [fixture, load]);

  const faked = roster !== null && isMockRoster(roster);

  return (
    <main
      className="agent-roster"
      data-page="agent-roster"
      data-status={status}
      data-source={roster?.source ?? ""}
    >
      <header className="agent-roster-bar">
        <div>
          <h1>Agent roster</h1>
          <p className="muted">Registered agents and PTY sessions owned by jarvisd.</p>
        </div>
        <button type="button" data-action="refresh" onClick={() => void load()}>
          Refresh
        </button>
      </header>
      {faked ? (
        <p className="agent-roster-mock" data-mock="yes">
          MOCK
        </p>
      ) : null}
      {status === "loading" ? <p className="status">Loading roster…</p> : null}
      {status === "unavailable" ? (
        <p className="registry-error" data-roster-error="">
          Roster unavailable. jarvisd did not answer, so this page lists no agents.
        </p>
      ) : null}
      {status === "ready" && roster ? <RosterLists roster={roster} /> : null}
    </main>
  );
}

function RosterLists({ roster }: { roster: Roster }) {
  return (
    <>
      <section className="settings-section" data-section="agents" aria-label="Registered agents">
        <h2>Registered agents</h2>
        {roster.agents.length === 0 ? <p className="settings-empty">No registered agents.</p> : null}
        {roster.agents.map((agent) => (
          <article
            key={agent.id}
            className="settings-row"
            data-agent-id={agent.id}
            data-family={agent.family}
            data-active={agent.active ? "true" : "false"}
          >
            <div>
              <h3>{agent.id}</h3>
              <p className="mono">{agent.family}</p>
            </div>
            <span className={agent.active ? "badge badge-pass" : "badge"}>
              {agent.active ? "Active" : "No session"}
            </span>
          </article>
        ))}
      </section>
      <section className="settings-section" data-section="sessions" aria-label="Sessions">
        <h2>Sessions</h2>
        {roster.sessions.length === 0 ? (
          <p className="settings-empty" data-empty-sessions="">
            No sessions.
          </p>
        ) : null}
        {roster.sessions.map((session) => (
          <SessionRow key={session.terminal_id} session={session} />
        ))}
      </section>
    </>
  );
}

function sessionLabel(session: RosterSession): string {
  if (session.needs_input) return "Needs input";
  if (session.running) return "Running";
  return "Exited";
}

function sessionBadgeClass(session: RosterSession): string {
  if (session.needs_input) return "badge badge-wait";
  if (session.running) return "badge badge-pass";
  return "badge";
}

function SessionRow({ session }: { session: RosterSession }) {
  return (
    <article
      className="settings-row"
      data-terminal-id={session.terminal_id}
      data-agent-id={session.agent_id ?? ""}
      data-card-id={session.card_id ?? ""}
      data-project-id={session.project_id ?? ""}
      data-owner={session.owner}
      data-running={session.running ? "true" : "false"}
      data-needs-input={session.needs_input ? "true" : "false"}
    >
      <div>
        <h3 className="mono">{session.terminal_id}</h3>
        <p className="mono">
          {session.agent_id ?? "unbound"} · {session.card_id ?? "no card"} · {session.owner}
        </p>
      </div>
      <span className={sessionBadgeClass(session)}>
        {sessionLabel(session)}
      </span>
    </article>
  );
}
