import { useEffect, useMemo, useRef, useState } from "react";
import {
  COMMANDS,
  filterCommands,
  formatShortcut,
  isTypingTarget,
  locationPath,
  planCommand,
  shortcutMatches,
  withSearch,
  type Command,
} from "./catalog.ts";

type Surface = "palette" | "hotkeys" | null;

interface Result {
  kind: "MOCK" | "need-card" | "error" | "accepted";
  text: string;
}

const PENDING_KEY = "jarvis-pending-command";

/** Dispatch commands handled app-wide (not only on the board). */
const GLOBAL_DISPATCH: Record<string, string> = {
  "welcome.open": "jarvis-open-welcome",
};

export function CommandPalette({ project, search }: { project: string; search: string }) {
  const [surface, setSurface] = useState<Surface>(null);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const [pendingId, setPendingId] = useState<string | null>(null);
  const [result, setResult] = useState<Result | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const confirmRef = useRef<HTMLButtonElement>(null);
  const filtered = useMemo(() => filterCommands(COMMANDS, query), [query]);
  const pending = COMMANDS.find((command) => command.id === pendingId) ?? null;
  const index = filtered.length === 0 ? 0 : ((selected % filtered.length) + filtered.length) % filtered.length;

  useEffect(() => {
    if (surface !== "palette") return;
    if (pending) confirmRef.current?.focus();
    else inputRef.current?.focus();
  }, [surface, pending]);

  useEffect(() => {
    const onOpen = () => {
      setSurface("palette");
      setQuery("");
      setSelected(0);
      setPendingId(null);
      setResult(null);
    };
    window.addEventListener("jarvis-open-palette", onOpen);
    return () => window.removeEventListener("jarvis-open-palette", onOpen);
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.altKey || event.repeat || event.isComposing) return;
      const paletteShortcut = COMMANDS.find((command) => command.id === "palette.open")?.shortcut;
      const hotkeyShortcut = COMMANDS.find((command) => command.id === "hotkeys.show")?.shortcut;
      if (shortcutMatches(paletteShortcut, event)) {
        event.preventDefault();
        event.stopPropagation();
        setSurface((current) => (current === "palette" ? null : "palette"));
        setQuery("");
        setSelected(0);
        setPendingId(null);
        setResult(null);
        return;
      }
      if (shortcutMatches(hotkeyShortcut, event)) {
        event.preventDefault();
        event.stopPropagation();
        setSurface((current) => (current === "hotkeys" ? null : "hotkeys"));
        setPendingId(null);
        setResult(null);
        return;
      }
      if (surface === "palette") {
        if (event.key === "Escape") {
          event.preventDefault();
          setSurface(null);
          return;
        }
        if (pending) {
          if (event.key === "Enter") {
            event.preventDefault();
            void run(pending, true);
          }
          return;
        }
        if (event.key === "ArrowDown") {
          event.preventDefault();
          setSelected((current) => (filtered.length === 0 ? 0 : (current + 1) % filtered.length));
          return;
        }
        if (event.key === "ArrowUp") {
          event.preventDefault();
          setSelected((current) =>
            filtered.length === 0 ? 0 : (current - 1 + filtered.length) % filtered.length,
          );
          return;
        }
        if (event.key === "Enter") {
          event.preventDefault();
          const command = filtered[index];
          if (command) void run(command, false);
          return;
        }
        return;
      }
      if (surface === "hotkeys") {
        if (event.key === "Escape") {
          event.preventDefault();
          setSurface(null);
        }
        return;
      }
      if (isTypingTarget(event.target)) return;
      const command = COMMANDS.find((item) => shortcutMatches(item.shortcut, event));
      if (!command) return;
      event.preventDefault();
      void run(command, false);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [surface, pending, filtered, index, project, search]);

  async function run(command: Command, confirmed: boolean) {
    const plan = planCommand(command, confirmed, selectedCardId());
    if (plan.type === "confirm") {
      setSurface("palette");
      setPendingId(command.id);
      setResult(null);
      return;
    }
    if (plan.type === "mock") {
      setSurface("palette");
      setPendingId(null);
      setResult({ kind: "MOCK", text: `MOCK — this build does not run ${command.title}` });
      return;
    }
    if (plan.type === "need-card") {
      setSurface("palette");
      setPendingId(null);
      setResult({ kind: "need-card", text: "select a card on the board" });
      return;
    }
    if (plan.type === "palette") {
      setSurface("palette");
      setPendingId(null);
      setResult(null);
      return;
    }
    if (plan.type === "hotkeys") {
      setSurface("hotkeys");
      setPendingId(null);
      setResult(null);
      return;
    }
    if (plan.type === "navigate") {
      window.location.assign(withSearch(plan.href, project, search));
      return;
    }
    if (plan.type === "dispatch") {
      const globalEvent = GLOBAL_DISPATCH[command.id];
      if (globalEvent) {
        setSurface(null);
        window.dispatchEvent(new CustomEvent(globalEvent));
        return;
      }
      const path = locationPath(window.location.pathname, window.location.hash);
      if (path.endsWith("/board")) {
        window.dispatchEvent(new CustomEvent("jarvis-command", { detail: { id: command.id } }));
        setSurface(null);
        return;
      }
      sessionStorage.setItem(PENDING_KEY, command.id);
      window.location.assign(withSearch("/board", project, search));
      return;
    }
    const cardId = selectedCardId();
    if (!cardId) {
      setResult({ kind: "need-card", text: "select a card on the board" });
      setPendingId(null);
      return;
    }
    const posted = await postOneWay(command, project, cardId);
    setPendingId(null);
    setSurface("palette");
    if (posted.ok) setResult({ kind: "accepted", text: posted.message });
    else if (posted.message.includes("MOCK")) setResult({ kind: "MOCK", text: posted.message });
    else setResult({ kind: "error", text: posted.message });
  }

  function openPalette() {
    setSurface("palette");
    setQuery("");
    setSelected(0);
    setPendingId(null);
    setResult(null);
  }

  return (
    <>
      <div className="palette-launcher">
        <button type="button" data-command-launcher onClick={openPalette}>
          Commands <kbd>{formatShortcut("Mod+K")}</kbd>
        </button>
        <button
          type="button"
          data-hotkey-launcher
          onClick={() => {
            setSurface("hotkeys");
            setPendingId(null);
            setResult(null);
          }}
        >
          Hotkeys <kbd>{formatShortcut("Mod+/")}</kbd>
        </button>
      </div>
      {surface === "palette" ? (
        <div
          className="palette-backdrop"
          data-command-palette=""
          onMouseDown={(event) => {
            if (event.target === event.currentTarget) setSurface(null);
          }}
        >
          <div
            className="palette-panel"
            role="dialog"
            aria-modal="true"
            aria-label="Command palette"
            onMouseDown={(event) => event.stopPropagation()}
          >
            {pending ? (
              <div className="palette-confirm" data-palette-confirm={pending.id}>
                <p>
                  One-way door. Confirm {pending.title}?
                  {pending.availability === "mock" ? <span data-mock="">MOCK</span> : null}
                </p>
                <div className="palette-confirm-actions">
                  <button ref={confirmRef} type="button" data-palette-confirm-yes="" onClick={() => void run(pending, true)}>
                    Confirm
                  </button>
                  <button
                    type="button"
                    data-palette-cancel=""
                    onClick={() => {
                      setPendingId(null);
                      setResult(null);
                    }}
                  >
                    Cancel
                  </button>
                </div>
              </div>
            ) : (
              <>
                <input
                  ref={inputRef}
                  className="palette-query"
                  data-palette-query=""
                  value={query}
                  placeholder="Search commands"
                  aria-label="Search commands"
                  aria-controls="command-palette-list"
                  onChange={(event) => {
                    setQuery(event.target.value);
                    setSelected(0);
                    setResult(null);
                  }}
                />
                <ul id="command-palette-list" className="palette-list" role="listbox" data-palette-list="">
                  {filtered.length === 0 ? <li className="palette-empty">No commands</li> : null}
                  {filtered.map((command, row) => (
                    <li key={command.id}>
                      <div
                        role="option"
                        id={`command-${command.id}`}
                        data-command-id={command.id}
                        data-availability={command.availability}
                        data-one-way={command.one_way_door ? "yes" : "no"}
                        aria-selected={row === index}
                        className="palette-row"
                        onMouseEnter={() => setSelected(row)}
                        onClick={() => void run(command, false)}
                      >
                        <span>{command.title}</span>
                        <span className="palette-meta">
                          {command.shortcut ? <kbd>{formatShortcut(command.shortcut)}</kbd> : null}
                          {command.availability === "mock" ? <span data-mock="">MOCK</span> : null}
                        </span>
                      </div>
                    </li>
                  ))}
                </ul>
              </>
            )}
            {result ? (
              <p className="palette-result" data-palette-result={result.kind} aria-live="polite">
                {result.text}
              </p>
            ) : null}
            <div className="palette-footer">
              <p className="palette-note">MOCK means this build does not run that command.</p>
              <span className="palette-keys" aria-hidden="true">
                ↑↓ navigate · ↵ run · esc close
              </span>
            </div>
          </div>
        </div>
      ) : null}
      {surface === "hotkeys" ? (
        <div
          className="palette-backdrop"
          data-hotkey-hub=""
          onMouseDown={(event) => {
            if (event.target === event.currentTarget) setSurface(null);
          }}
        >
          <div className="palette-panel" role="dialog" aria-modal="true" aria-label="Hotkey hub">
            <h2>Hotkey hub</h2>
            <p data-voice-status="not-connected">
              Voice is not connected. Spoken phrases resolve to these command ids when a pipeline is on.
            </p>
            <ul className="hotkey-list">
              {COMMANDS.map((command) => (
                <li
                  key={command.id}
                  data-command-id={command.id}
                  data-shortcut={command.shortcut ?? ""}
                  data-mode-index={command.mode_index}
                >
                  <kbd>{command.shortcut ? formatShortcut(command.shortcut) : "—"}</kbd>
                  <span>{command.title}</span>
                  {command.availability === "mock" ? <span data-mock="">MOCK</span> : null}
                </li>
              ))}
            </ul>
            <button type="button" onClick={() => setSurface(null)}>
              Close
            </button>
          </div>
        </div>
      ) : null}
    </>
  );
}

function selectedCardId(): string | null {
  const node = document.querySelector<HTMLElement>('[data-selected="yes"]');
  const id = node?.getAttribute("data-card-id");
  return id && id.length > 0 ? id : null;
}

async function postOneWay(
  command: Command,
  project: string,
  cardId: string,
): Promise<{ ok: boolean; message: string }> {
  try {
    if (command.id === "merge.approve") {
      const response = await fetch(`/v1/cards/${encodeURIComponent(cardId)}/merge`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ project_id: project, by: "tony" }),
      });
      const text = await response.text();
      return {
        ok: response.ok,
        message: response.ok ? "request accepted" : text || "merge request failed",
      };
    }
    if (command.id === "card.drop") {
      const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/commands`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          org_id: "amaris",
          action: "drop",
          card_id: cardId,
          reason: "dropped from the command palette",
        }),
      });
      const text = await response.text();
      return { ok: response.ok, message: response.ok ? "request accepted" : text || "drop failed" };
    }
  } catch (err) {
    return { ok: false, message: err instanceof Error ? err.message : "request failed" };
  }
  return { ok: false, message: "MOCK" };
}
