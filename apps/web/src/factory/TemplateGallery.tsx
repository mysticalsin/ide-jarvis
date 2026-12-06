import { useEffect, useMemo, useState } from "react";

export interface GalleryNode {
  id: string;
  type: string;
  title: string;
  stage: number;
}

export interface GalleryEdge {
  from: string;
  to: string;
  when: "pass" | "fail";
}

export interface GalleryTemplate {
  id: string;
  name: string;
  version: number;
  summary: string;
  availability: "shipped" | "mock";
  note: string;
  nodes: GalleryNode[];
  edges: GalleryEdge[];
}

interface TemplateGalleryProps {
  search: string;
}

function projectFrom(search: string): string {
  return new URLSearchParams(search).get("project") || "jarvis";
}

function matches(template: GalleryTemplate, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  const haystack = [
    template.name,
    template.summary,
    template.id,
    ...template.nodes.flatMap((node) => [node.title, node.type, node.id]),
  ]
    .join("\n")
    .toLowerCase();
  return haystack.includes(needle);
}

export function TemplateGallery({ search }: TemplateGalleryProps) {
  const project = projectFrom(search);
  const [templates, setTemplates] = useState<GalleryTemplate[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    fetch("/v1/factory/templates", { cache: "no-store" })
      .then(async (response) => {
        const text = await response.text();
        if (!response.ok) throw new Error(text || response.statusText);
        return JSON.parse(text) as GalleryTemplate[];
      })
      .then((body) => {
        if (!cancelled) {
          setTemplates(body);
          setError(null);
          setSelectedId((current) => current ?? body[0]?.id ?? null);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setTemplates(null);
          setError(err instanceof Error ? err.message : "template gallery request failed");
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const visible = useMemo(
    () => (templates ?? []).filter((template) => matches(template, query)),
    [templates, query],
  );
  const selected =
    templates?.find((template) => template.id === selectedId) ??
    visible[0] ??
    null;

  return (
    <main className="factory-shell" data-template-gallery="">
      <aside className="factory-rail">
        <a className="factory-brand" href="/">
          Jarvis
        </a>
        <nav className="factory-nav" aria-label="Modes">
          <a href="/board">Board</a>
          <a href={`/factory?project=${encodeURIComponent(project)}`}>Factory</a>
          <a
            href={`/factory/templates?project=${encodeURIComponent(project)}`}
            aria-current="page"
          >
            Templates
          </a>
        </nav>
        <p className="muted" data-project={project}>
          {project}
        </p>
      </aside>
      <header className="factory-topbar">
        <h1>Template gallery</h1>
        <p className="muted">Five factory templates. Mock entries do not run.</p>
      </header>
      <section className="factory-canvas" aria-label="Template gallery">
        {error ? <p className="status">{error}</p> : null}
        <label className="template-search-label">
          Search templates
          <input
            className="template-search"
            data-template-search=""
            type="search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
        <div className="template-grid" data-visible-count={visible.length}>
          {visible.map((template) => (
            <button
              key={template.id}
              type="button"
              className="template-card"
              data-template-id={template.id}
              data-availability={template.availability}
              data-node-count={template.nodes.length}
              aria-pressed={selected?.id === template.id}
              onClick={() => setSelectedId(template.id)}
            >
              <span className="stage-label">{template.name}</span>
              {template.availability === "mock" ? (
                <span className="mock-label" data-mock-label="">
                  MOCK
                </span>
              ) : (
                <span className="stage-role">Shipped</span>
              )}
              <span className="muted">{template.nodes.length} nodes</span>
              <span className="muted">{template.summary}</span>
            </button>
          ))}
        </div>
        {templates && visible.length === 0 ? (
          <p className="muted" data-empty-gallery="">
            No templates match.
          </p>
        ) : null}
      </section>
      <aside className="factory-inspector" data-inspector="" aria-label="Template detail">
        {selected ? (
          <>
            {selected.availability === "mock" ? (
              <p className="mock-label" data-mock-label="">
                MOCK
              </p>
            ) : (
              <p className="stage-role">Shipped</p>
            )}
            <h2 data-selected-template={selected.id}>{selected.name}</h2>
            <p data-availability={selected.availability}>{selected.summary}</p>
            <p className="muted">{selected.note}</p>
            {selected.availability === "shipped" ? (
              <p>
                <a href={`/factory?project=${encodeURIComponent(project)}`}>
                  Open the live factory canvas
                </a>
              </p>
            ) : null}
            <ol className="template-nodes">
              {selected.nodes.map((node) => (
                <li key={node.id} data-gallery-node={node.id}>
                  <span>{node.title}</span>
                  <span className="muted">{node.type}</span>
                </li>
              ))}
            </ol>
            <ul className="edge-list" data-edges="">
              {selected.edges.map((edge) => (
                <li
                  key={`${edge.from}:${edge.to}:${edge.when}`}
                  data-from={edge.from}
                  data-to={edge.to}
                  data-kind={edge.when}
                >
                  {edge.from} → {edge.to}
                  <span className="muted"> {edge.when}</span>
                </li>
              ))}
            </ul>
          </>
        ) : (
          <p className="muted">Select a template.</p>
        )}
      </aside>
    </main>
  );
}
