import { useMemo, useState, type KeyboardEvent } from "react";
import { nextIndex } from "../a11y/keys";
import { filterSessions, MOCK_SESSIONS, sessionStateLabel, type MockSession } from "./fixture";

export function ControlPage({ search }: { search: string }) {
  const project = new URLSearchParams(search).get("project") || "jarvis";
  const [query, setQuery] = useState("");
  const [waitingOnly, setWaitingOnly] = useState(false);
  const [index, setIndex] = useState(0);
  const visible = useMemo(() => filterSessions(MOCK_SESSIONS, query, waitingOnly), [query, waitingOnly]);
  const selectedIndex = visible.length === 0 ? 0 : Math.min(index, visible.length - 1);
  const selected = visible[selectedIndex] ?? null;

  function move(next: number) {
    setIndex(next);
    const id = visible[next]?.id;
    if (!id) return;
    window.requestAnimationFrame(() => {
      document.querySelector<HTMLElement>(`[data-session="${CSS.escape(id)}"]`)?.focus();
    });
  }

  return (
    <main id="main" tabIndex={-1} className="room-page" data-control-room="">
      <header className="topbar" data-topbar="">
        <h1>Control Room</h1>
        <p className="stream" data-project={project}>
          {project}
        </p>
      </header>
      <p className="mock-banner" data-mock="control">
        MOCK fixture. No PTY is attached.
      </p>
      <div className="room-body">
        <div className="room-tools">
          <label>
            Search scrollback
            <input
              data-session-search=""
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                setIndex(0);
              }}
            />
          </label>
          <button
            type="button"
            data-waiting-only=""
            aria-pressed={waitingOnly}
            onClick={() => {
              setWaitingOnly((current) => !current);
              setIndex(0);
            }}
          >
            Waiting for input
          </button>
        </div>
        <section aria-labelledby="session-list-heading">
          <h2 id="session-list-heading">Sessions</h2>
          {visible.length === 0 ? <p data-session-empty="">No sessions match.</p> : null}
          <ul
            className="session-list"
            role="listbox"
            aria-label="Terminal sessions"
            data-session-list=""
          >
            {visible.map((session, sessionIndex) => (
              <SessionOption
                key={session.id}
                session={session}
                selected={session.id === selected?.id}
                onSelect={() => setIndex(sessionIndex)}
                onKeyDown={(event) => {
                  const next = nextIndex(sessionIndex, visible.length, event.key);
                  if (next == null) return;
                  event.preventDefault();
                  move(next);
                }}
              />
            ))}
          </ul>
        </section>
        <section className="session-detail" aria-labelledby="session-detail-heading" data-session-detail="">
          <h2 id="session-detail-heading">{selected ? selected.card : "No session"}</h2>
          {selected ? (
            <>
              <p>
                {selected.project} · {selected.agent} · {selected.owner} · {sessionStateLabel(selected.state)}
              </p>
              <p className="mock-banner" data-mock="scrollback">
                MOCK scrollback
              </p>
              <pre data-scrollback={selected.id}>{selected.scrollback}</pre>
            </>
          ) : (
            <p>No sessions match.</p>
          )}
        </section>
      </div>
    </main>
  );
}

function SessionOption({
  session,
  selected,
  onSelect,
  onKeyDown,
}: {
  session: MockSession;
  selected: boolean;
  onSelect: () => void;
  onKeyDown: (event: KeyboardEvent<HTMLLIElement>) => void;
}) {
  return (
    <li
      role="option"
      aria-selected={selected}
      data-session={session.id}
      data-state={session.state}
      tabIndex={selected ? 0 : -1}
      onClick={onSelect}
      onKeyDown={onKeyDown}
    >
      <span>{session.project}</span>
      <span>{session.card}</span>
      <span>{session.agent}</span>
      <span>{session.owner}</span>
      <span>{sessionStateLabel(session.state)}</span>
    </li>
  );
}
