import { useEffect, useRef, useState } from "react";

export interface SearchHit {
  source: "board" | "event";
  project_id: string;
  card_id: string;
  lane?: string;
  title?: string;
  event_id?: string;
  seq?: number;
  kind?: string;
  snippet: string;
}

interface SearchResponse {
  hits: SearchHit[];
  truncated?: boolean;
}

interface GlobalSearchProps {
  project: string;
  onSelect: (cardId: string) => void;
  onMatches: (cardIds: string[], active: boolean) => void;
}

export function GlobalSearch({ project, onSelect, onMatches }: GlobalSearchProps) {
  const [query, setQuery] = useState("");
  const [allProjects, setAllProjects] = useState(false);
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [truncated, setTruncated] = useState(false);
  const [live, setLive] = useState(false);
  const [shownQuery, setShownQuery] = useState("");
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const report = useRef(onMatches);
  report.current = onMatches;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target;
      const typing =
        target instanceof HTMLElement &&
        Boolean(target.closest("input, textarea, select, [contenteditable='true']"));
      const shiftModSearch =
        event.shiftKey &&
        (event.metaKey || event.ctrlKey) &&
        (event.key.toLowerCase() === "k" || event.key.toLowerCase() === "f");
      const slash = event.key === "/" && !event.metaKey && !event.ctrlKey && !event.altKey && !typing;
      if (!shiftModSearch && !slash) return;
      event.preventDefault();
      inputRef.current?.focus();
      inputRef.current?.select();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits([]);
      setTruncated(false);
      setLive(false);
      setShownQuery("");
      setError(null);
      report.current([], false);
      return;
    }
    const ctrl = new AbortController();
    const timer = window.setTimeout(() => {
      const url = allProjects
        ? `/v1/search?q=${encodeURIComponent(q)}`
        : `/v1/projects/${encodeURIComponent(project)}/search?q=${encodeURIComponent(q)}`;
      void fetch(url, { cache: "no-store", signal: ctrl.signal })
        .then(async (response) => {
          if (!response.ok) throw new Error(`search failed: ${response.status}`);
          return (await response.json()) as SearchResponse;
        })
        .then((body) => {
          const next = body.hits ?? [];
          setHits(next);
          setTruncated(Boolean(body.truncated));
          setLive(true);
          setShownQuery(q);
          setError(null);
          report.current(
            next.filter((hit) => hit.project_id === project).map((hit) => hit.card_id),
            true,
          );
        })
        .catch((err: unknown) => {
          if (err instanceof DOMException && err.name === "AbortError") return;
          setHits([]);
          setTruncated(false);
          setLive(false);
          setShownQuery("");
          setError(err instanceof Error ? err.message : "search failed");
          report.current([], false);
        });
    }, 150);
    return () => {
      window.clearTimeout(timer);
      ctrl.abort();
    };
  }, [allProjects, project, query]);

  return (
    <div className="global-search" data-global-search="" data-search-scope={allProjects ? "all" : "project"}>
      <label className="global-search-label">
        <svg
          className="global-search-icon"
          viewBox="0 0 16 16"
          width="12"
          height="12"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          aria-hidden="true"
        >
          <circle cx="7" cy="7" r="4.5" />
          <path d="m10.5 10.5 3 3" />
        </svg>
        <span className="sr-only">Search board and events</span>
        <input
          ref={inputRef}
          type="search"
          data-global-search-input=""
          value={query}
          placeholder="Search cards, lanes, events…"
          aria-label="Search board and events"
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              setQuery("");
              event.currentTarget.blur();
            }
          }}
        />
        <span className="global-search-hint" aria-hidden="true">/</span>
      </label>
      <label className={allProjects ? "global-search-all global-search-all-on" : "global-search-all"} title="Search across all projects">
        <input
          type="checkbox"
          data-search-all-projects=""
          checked={allProjects}
          onChange={(event) => setAllProjects(event.target.checked)}
        />
        <span>All</span>
      </label>
      {error ? (
        <p className="search-hits banner banner-fail" data-search-error="">
          {error}
        </p>
      ) : null}
      {query.trim() && !error ? (
        <div
          className="search-hits"
          data-search-results=""
          data-search-live={live ? "yes" : "no"}
          data-search-query={shownQuery}
        >
          {hits.length === 0 ? <p className="muted">No matches</p> : null}
          {hits.map((hit) => (
            <button
              key={`${hit.source}:${hit.project_id}:${hit.card_id}:${hit.event_id ?? ""}:${hit.seq ?? ""}`}
              type="button"
              className="search-hit"
              data-search-hit=""
              data-search-source={hit.source}
              data-search-card={hit.card_id}
              data-search-project={hit.project_id}
              data-search-event={hit.event_id ?? ""}
              data-search-lane={hit.lane ?? ""}
              onClick={() => {
                if (hit.project_id === project) {
                  onSelect(hit.card_id);
                  return;
                }
                const params = new URLSearchParams(window.location.search);
                params.set("project", hit.project_id);
                window.location.assign(`/board?${params.toString()}`);
              }}
            >
              <span className="search-source">{hit.source === "board" ? "Board" : "Event"}</span>
              <span className="search-hit-title">{hit.title || hit.card_id}</span>
              {hit.lane ? <span className="muted">{hit.lane}</span> : null}
              {hit.project_id !== project ? <span className="muted">{hit.project_id}</span> : null}
              <span className="search-snippet">{hit.snippet}</span>
            </button>
          ))}
          {truncated ? <p className="muted">Showing the first 50 matches</p> : null}
        </div>
      ) : null}
    </div>
  );
}
