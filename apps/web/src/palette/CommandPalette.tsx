import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { RAIL_DESTINATIONS } from "../chrome/Shell";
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

/** Omnibar v2: typed result groups after the commands. */
type OmniKind = "route" | "file" | "symbol" | "thread";

interface OmniItem {
  kind: OmniKind;
  id: string;
  title: string;
  detail: string;
  href: string;
}

type PaletteItem = { kind: "command"; command: Command } | OmniItem;

interface RemoteResults {
  query: string;
  status: "idle" | "loading" | "done";
  files: OmniItem[];
  symbols: OmniItem[];
  threads: OmniItem[];
}

const EMPTY_REMOTE: RemoteResults = { query: "", status: "idle", files: [], symbols: [], threads: [] };
const SEARCH_DEBOUNCE_MS = 150;
const MIN_REMOTE_QUERY = 2;
const GROUP_LIMIT = 6;
const OMNI_GROUPS: ReadonlyArray<{ kind: OmniKind; label: string }> = [
  { kind: "route", label: "Routes" },
  { kind: "file", label: "Files" },
  { kind: "symbol", label: "Symbols" },
  { kind: "thread", label: "Threads" },
];

/** Rail routes that no navigate command already covers. */
const OMNI_ROUTES = RAIL_DESTINATIONS.filter(
  (route) => !COMMANDS.some((command) => command.effect === "navigate" && command.href === route.href),
);

function matchRoutes(query: string): OmniItem[] {
  const needle = query.trim().toLowerCase();
  return OMNI_ROUTES.filter(
    (route) => !needle || route.label.toLowerCase().includes(needle) || route.href.toLowerCase().includes(needle),
  ).map((route) => ({ kind: "route", id: route.id, title: route.label, detail: route.href, href: route.href }));
}

function codeHref(project: string, path: string): string {
  const params = new URLSearchParams();
  params.set("project", project);
  params.set("file", path);
  return `/code?${params.toString()}`;
}

async function searchDaemon(query: string, project: string, signal: AbortSignal): Promise<RemoteResults> {
  const p = encodeURIComponent(project);
  const q = encodeURIComponent(query);
  const getJson = async <T,>(url: string): Promise<T | null> => {
    const response = await fetch(url, { signal, cache: "no-store" });
    return response.ok ? ((await response.json()) as T) : null;
  };
  const [tree, symbols, threads] = await Promise.allSettled([
    getJson<{ entries?: Array<{ path: string; name: string; is_dir: boolean }> }>(`/v1/code/tree?project=${p}&q=${q}`),
    getJson<{ symbols?: Array<{ name: string; kind: string; path: string; line: number }> }>(
      `/v1/code/symbols?project=${p}&q=${q}&limit=${GROUP_LIMIT}`,
    ),
    getJson<{ threads?: Array<{ id: string; title: string; status?: string }> }>(`/v1/code/threads?project=${p}`),
  ]);
  const needle = query.toLowerCase();
  return {
    query,
    status: "done",
    files:
      tree.status === "fulfilled" && tree.value?.entries
        ? tree.value.entries
            .filter((entry) => !entry.is_dir)
            .slice(0, GROUP_LIMIT)
            .map((entry) => ({
              kind: "file" as const,
              id: entry.path,
              title: entry.name,
              detail: entry.path,
              href: codeHref(project, entry.path),
            }))
        : [],
    symbols:
      symbols.status === "fulfilled" && symbols.value?.symbols
        ? symbols.value.symbols.slice(0, GROUP_LIMIT).map((symbol) => ({
            kind: "symbol" as const,
            id: `${symbol.path}:${symbol.line}:${symbol.name}`,
            title: symbol.name,
            detail: `${symbol.kind} · ${symbol.path}:${symbol.line}`,
            href: codeHref(project, symbol.path),
          }))
        : [],
    threads:
      threads.status === "fulfilled" && threads.value?.threads
        ? threads.value.threads
            .filter((thread) => thread.title.toLowerCase().includes(needle))
            .slice(0, GROUP_LIMIT)
            .map((thread) => ({
              kind: "thread" as const,
              id: thread.id,
              title: thread.title,
              detail: thread.status ?? "thread",
              href: `/threads?project=${p}&thread=${encodeURIComponent(thread.id)}`,
            }))
        : [],
  };
}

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
  const [remote, setRemote] = useState<RemoteResults>(EMPTY_REMOTE);
  const searchTimer = useRef<number | null>(null);
  const searchAbort = useRef<AbortController | null>(null);
  const filtered = useMemo(() => filterCommands(COMMANDS, query), [query]);
  const routes = useMemo(() => matchRoutes(query), [query]);
  const live = remote.query === query.trim() ? remote : EMPTY_REMOTE;
  const items = useMemo<PaletteItem[]>(
    () => [
      ...filtered.map((command) => ({ kind: "command" as const, command })),
      ...routes,
      ...live.files,
      ...live.symbols,
      ...live.threads,
    ],
    [filtered, routes, live],
  );
  const pending = COMMANDS.find((command) => command.id === pendingId) ?? null;
  const index = items.length === 0 ? 0 : ((selected % items.length) + items.length) % items.length;

  useEffect(() => {
    if (surface !== "palette") return;
    document
      .querySelector<HTMLElement>("[data-palette-list] [aria-selected='true']")
      ?.scrollIntoView({ block: "nearest" });
  }, [surface, index, items]);

  const cancelSearch = useCallback(() => {
    if (searchTimer.current !== null) {
      window.clearTimeout(searchTimer.current);
      searchTimer.current = null;
    }
    searchAbort.current?.abort();
    searchAbort.current = null;
  }, []);

  // Debounced daemon search for Files / Symbols / Threads. Runs only when the query
  // changes, never while a one-way door confirmation is showing.
  useEffect(() => {
    cancelSearch();
    const needle = query.trim();
    if (surface !== "palette" || needle.length < MIN_REMOTE_QUERY) {
      setRemote(EMPTY_REMOTE);
      return;
    }
    setRemote({ ...EMPTY_REMOTE, query: needle, status: "loading" });
    searchTimer.current = window.setTimeout(() => {
      searchTimer.current = null;
      const controller = new AbortController();
      searchAbort.current = controller;
      void searchDaemon(needle, project, controller.signal)
        .then((next) => {
          if (!controller.signal.aborted) setRemote(next);
        })
        .catch(() => {
          if (!controller.signal.aborted) setRemote({ ...EMPTY_REMOTE, query: needle, status: "done" });
        });
    }, SEARCH_DEBOUNCE_MS);
    return cancelSearch;
  }, [query, surface, project, cancelSearch]);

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
          setSelected(items.length === 0 ? 0 : (index + 1) % items.length);
          return;
        }
        if (event.key === "ArrowUp") {
          event.preventDefault();
          setSelected(items.length === 0 ? 0 : (index - 1 + items.length) % items.length);
          return;
        }
        if (event.key === "Enter") {
          event.preventDefault();
          const item = items[index];
          if (item) runItem(item);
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
  }, [surface, pending, items, index, project, search]);

  function runItem(item: PaletteItem) {
    if (item.kind === "command") {
      void run(item.command, false);
      return;
    }
    cancelSearch();
    setSurface(null);
    window.location.assign(item.kind === "route" ? withSearch(item.href, project, search) : item.href);
  }

  async function run(command: Command, confirmed: boolean) {
    cancelSearch();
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
                  placeholder="Search commands, routes, files, symbols, threads"
                  aria-label="Search commands"
                  aria-controls="command-palette-list"
                  onChange={(event) => {
                    setQuery(event.target.value);
                    setSelected(0);
                    setResult(null);
                  }}
                />
                <ul id="command-palette-list" className="palette-list" role="listbox" data-palette-list="">
                  <li className="palette-group" role="presentation" data-omni-group="command">
                    Commands
                  </li>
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
                  {OMNI_GROUPS.map((group) => {
                    const groupItems =
                      group.kind === "route"
                        ? routes
                        : group.kind === "file"
                          ? live.files
                          : group.kind === "symbol"
                            ? live.symbols
                            : live.threads;
                    const loading = group.kind === "file" && live.status === "loading";
                    if (groupItems.length === 0 && !loading) return null;
                    return (
                      <li key={group.kind} className="palette-group-block" role="presentation">
                        <div className="palette-group" data-omni-group={group.kind}>
                          {group.label}
                          {loading ? <span className="palette-group-status">Searching…</span> : null}
                        </div>
                        <ul role="group" aria-label={group.label}>
                          {groupItems.map((item) => {
                            const row = items.indexOf(item);
                            return (
                              <li key={`${item.kind}:${item.id}`}>
                                <div
                                  role="option"
                                  id={`omni-${item.kind}-${row}`}
                                  data-omni-kind={item.kind}
                                  data-omni-id={item.id}
                                  aria-selected={row === index}
                                  className="palette-row"
                                  onMouseEnter={() => setSelected(row)}
                                  onClick={() => runItem(item)}
                                >
                                  <span className="palette-omni-title">{item.title}</span>
                                  <span className="palette-meta palette-omni-detail">{item.detail}</span>
                                </div>
                              </li>
                            );
                          })}
                        </ul>
                      </li>
                    );
                  })}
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
