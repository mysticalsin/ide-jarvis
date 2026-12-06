import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import {
  activationFor,
  buildCatalog,
  loadCatalog,
  loadingCatalog,
  mockBanner,
  paletteResults,
  type Catalog,
  type PaletteEntry,
  type PaletteKind,
} from "./catalog";

const GROUP_LABEL: Record<PaletteKind, string> = {
  card: "Cards",
  agent: "Agents",
  file: "Files",
  command: "Commands",
};

const GROUP_ORDER: PaletteKind[] = ["card", "agent", "file", "command"];

function presentOnPage(entry: PaletteEntry): { card: boolean; agent: boolean } {
  if (typeof document === "undefined") return { card: false, agent: false };
  const card = document.querySelector(`[data-card-id="${CSS.escape(entry.id)}"]`);
  const agent = document.querySelector(`[data-fleet-agent="${CSS.escape(entry.id)}"]`);
  return { card: card !== null, agent: agent !== null };
}

export function CommandPalette({ project, search }: { project: string; search: string }) {
  const forceMock = new URLSearchParams(search).get("palette") === "mock";
  const [catalog, setCatalog] = useState<Catalog>(() =>
    forceMock
      ? buildCatalog({ project, forceMock: true, cards: null, agents: null, files: null })
      : loadingCatalog(project),
  );
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [reveal, setReveal] = useState<PaletteEntry | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listId = useId();
  const results = useMemo(() => paletteResults(catalog.entries, query), [catalog.entries, query]);
  const index = results.length === 0 ? 0 : Math.min(active, results.length - 1);
  const current = results[index];
  const banner = mockBanner(catalog.mockGroups);

  useEffect(() => {
    let cancelled = false;
    if (forceMock) {
      void loadCatalog(project, { forceMock: true }).then((next) => {
        if (!cancelled) setCatalog(next);
      });
      return () => {
        cancelled = true;
      };
    }
    setCatalog(loadingCatalog(project));
    void loadCatalog(project, { forceMock: false }).then((next) => {
      if (!cancelled) setCatalog(next);
    });
    return () => {
      cancelled = true;
    };
  }, [forceMock, project]);

  useEffect(() => {
    function onToggle() {
      setOpen((value) => !value);
    }
    function onKey(event: KeyboardEvent) {
      if (event.repeat || event.altKey) return;
      if (event.key.toLowerCase() !== "k" || (!event.metaKey && !event.ctrlKey)) return;
      event.preventDefault();
      setOpen((value) => !value);
    }
    window.addEventListener("jarvis-palette-toggle", onToggle);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("jarvis-palette-toggle", onToggle);
      window.removeEventListener("keydown", onKey, true);
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActive(0);
    setReveal(null);
    const frame = window.requestAnimationFrame(() => inputRef.current?.focus());
    function onEscape(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      event.preventDefault();
      setOpen(false);
    }
    window.addEventListener("keydown", onEscape, true);
    return () => {
      window.cancelAnimationFrame(frame);
      window.removeEventListener("keydown", onEscape, true);
    };
  }, [open]);

  useEffect(() => {
    setActive(0);
  }, [query]);

  function activate(entry: PaletteEntry) {
    const next = activationFor(entry, presentOnPage(entry));
    if (next.action === "navigate") {
      window.location.assign(next.href);
      return;
    }
    if (next.action === "focus-card") {
      const node = document.querySelector(`[data-card-id="${CSS.escape(entry.id)}"]`);
      node?.scrollIntoView({ block: "nearest", inline: "nearest" });
      node?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
      setOpen(false);
      return;
    }
    if (next.action === "focus-agent") {
      document.querySelector(`[data-fleet-agent="${CSS.escape(entry.id)}"]`)?.scrollIntoView({ block: "nearest" });
      setOpen(false);
      return;
    }
    setReveal(entry);
  }

  function onPaletteKeyDown(event: ReactKeyboardEvent) {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive(Math.min(index + 1, Math.max(results.length - 1, 0)));
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive(Math.max(index - 1, 0));
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      if (current) activate(current);
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      setOpen(false);
      return;
    }
    if (event.key === "Tab") {
      event.preventDefault();
      inputRef.current?.focus();
    }
  }

  const statusText = catalog.status === "loading" ? "Loading cards and agents" : (banner ?? "Catalog ready");

  return (
    <>
      <p className="sr-only" data-palette-status={catalog.status} data-palette-mock={catalog.mockGroups.join(" ")}>
        {statusText}
      </p>
      {open ? (
        <div
          className="palette-backdrop"
          data-palette-backdrop=""
          onMouseDown={() => setOpen(false)}
        >
          <div
            className="palette"
            id="command-palette"
            data-command-palette=""
            role="dialog"
            aria-modal="true"
            aria-label="Command palette"
            onMouseDown={(event) => event.stopPropagation()}
            onKeyDown={onPaletteKeyDown}
          >
            <input
              ref={inputRef}
              data-palette-input=""
              role="combobox"
              aria-expanded="true"
              aria-controls={listId}
              aria-autocomplete="list"
              aria-activedescendant={current ? `palette-opt-${index}` : undefined}
              placeholder="Search cards, agents, and files"
              value={query}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setQuery(event.target.value)}
            />
            {catalog.status === "loading" ? (
              <p className="palette-banner" data-palette-banner="">
                Loading cards and agents
              </p>
            ) : banner ? (
              <p className="palette-banner palette-banner-mock" data-palette-banner="">
                {banner}
              </p>
            ) : null}
            {reveal ? (
              <p className="palette-reveal" data-palette-reveal={reveal.id} data-palette-reveal-kind={reveal.kind}>
                {reveal.source === "mock" ? "MOCK — not opened" : "Not opened"}
                <span>{reveal.kind === "file" ? reveal.detail : reveal.title}</span>
              </p>
            ) : null}
            {results.length === 0 ? (
              <p className="palette-empty" data-palette-empty="">
                No cards, agents, or files match.
              </p>
            ) : (
              <div role="listbox" id={listId} data-palette-results="" aria-label="Search results">
                {GROUP_ORDER.map((kind) => {
                  const rows = results.filter((entry) => entry.kind === kind);
                  if (rows.length === 0) return null;
                  return (
                    <div key={kind} data-palette-group={kind}>
                      <p className="palette-group">{GROUP_LABEL[kind]}</p>
                      {rows.map((entry) => {
                        const optionIndex = results.indexOf(entry);
                        const selected = optionIndex === index;
                        return (
                          <button
                            key={entry.id}
                            id={`palette-opt-${optionIndex}`}
                            type="button"
                            role="option"
                            className="palette-option"
                            data-palette-id={entry.id}
                            data-palette-kind={entry.kind}
                            data-palette-source={entry.source}
                            aria-selected={selected}
                            onMouseEnter={() => setActive(optionIndex)}
                            onClick={() => activate(entry)}
                          >
                            <span>{entry.title}</span>
                            <span className="palette-detail">{entry.detail}</span>
                          </button>
                        );
                      })}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      ) : null}
    </>
  );
}
