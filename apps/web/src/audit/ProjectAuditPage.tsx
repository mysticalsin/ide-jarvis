import { useCallback, useEffect, useState } from "react";

type AuditRow = {
  id: string;
  ts_ms: number;
  org_id: string;
  project_id: string;
  card_id: string;
  actor: string;
  category: string;
  action: string;
  summary: string;
  source: string;
};

type AuditDocument = {
  project_id: string;
  orgs: string[];
  categories: string[];
  rows: AuditRow[];
  counts: Record<string, number>;
  gaps: string[];
};

const FILTERS = [
  "all",
  "approval",
  "merge",
  "deploy",
  "secret_access",
  "permission_change",
  "plugin_install",
] as const;

type Filter = (typeof FILTERS)[number];

const LABELS: Record<string, string> = {
  all: "All",
  approval: "Approval",
  merge: "Merge",
  deploy: "Deploy",
  secret_access: "Secret access",
  permission_change: "Permission change",
  plugin_install: "Plugin install",
  recorded: "Recorded",
};

function label(category: string): string {
  return LABELS[category] ?? category;
}

export function ProjectAuditPage({ search }: { search: string }) {
  const project = new URLSearchParams(search).get("project") || "jarvis";
  const [log, setLog] = useState<AuditDocument | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | "unavailable">("loading");
  const [filter, setFilter] = useState<Filter>("all");

  const load = useCallback(async () => {
    try {
      const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/audit`, {
        cache: "no-store",
      });
      if (!response.ok) {
        setStatus("unavailable");
        return;
      }
      setLog((await response.json()) as AuditDocument);
      setStatus("ready");
    } catch {
      setStatus("unavailable");
    }
  }, [project]);

  useEffect(() => {
    void load();
  }, [load]);

  const rows =
    log?.rows.filter((row) => filter === "all" || row.category === filter) ?? [];

  return (
    <main className="audit-log" data-page="audit-log" data-audit-status={status} data-project={project}>
      <header className="audit-log-bar">
        <div>
          <h1>Audit log</h1>
          <p className="muted">
            Approvals, merges, deploys, and enterprise audit rows for {project}. This page reads the
            log.
          </p>
        </div>
        <button type="button" data-audit-refresh="" onClick={() => void load()}>
          Refresh
        </button>
      </header>

      {status === "loading" ? <p className="muted">Loading audit log…</p> : null}
      {status === "unavailable" ? (
        <p className="audit-log-error" data-audit-error="">
          Audit log unavailable
        </p>
      ) : null}

      {log ? (
        <>
          <div className="audit-filters" role="toolbar" aria-label="Audit categories">
            {FILTERS.map((category) => {
              const count = category === "all" ? log.rows.length : (log.counts[category] ?? 0);
              return (
                <button
                  key={category}
                  type="button"
                  data-audit-filter={category}
                  data-count={count}
                  aria-pressed={filter === category}
                  onClick={() => setFilter(category)}
                >
                  {label(category)} {count}
                </button>
              );
            })}
          </div>

          {log.gaps.map((gap) => (
            <p key={gap} className="audit-gap" data-audit-gap={gap} data-mock="MOCK">
              MOCK. {label(gap)} stays empty until the log records one.
            </p>
          ))}

          <section className="audit-rows" aria-label="Audit rows">
            {rows.length === 0 ? <p className="muted">No rows in this category.</p> : null}
            {rows.map((row) => (
              <article
                key={row.id}
                className="audit-row"
                data-audit-row={row.id}
                data-category={row.category}
                data-action={row.action}
                data-source={row.source}
                data-card={row.card_id}
                data-org={row.org_id}
                data-time={row.ts_ms}
                data-actor={row.actor}
              >
                <p className="audit-row-title">
                  <span>{label(row.category)}</span>
                  <span className="mono">{row.action}</span>
                </p>
                <p>{row.summary}</p>
                <p className="muted mono">
                  {row.ts_ms} · {row.actor || row.source}
                  {row.card_id ? ` · ${row.card_id}` : ""} · {row.org_id} · {row.source}
                </p>
              </article>
            ))}
          </section>
        </>
      ) : null}
    </main>
  );
}
