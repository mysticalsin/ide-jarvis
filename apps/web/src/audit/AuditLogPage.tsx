import { useEffect, useState } from "react";

type AuditEntry = {
  id: string;
  org_id: string;
  ts_ms: number;
  actor_kind: string;
  actor_id: string;
  action: string;
  body: string;
};

type AuditLog = {
  label: string;
  source: string;
  coverage: string;
  checks_applied: boolean;
  multi_org_rbac: boolean;
  org_id: string;
  note: string;
  entries: AuditEntry[];
};

const STUB_LABEL = "MOCK";

export function AuditLogPage() {
  const [log, setLog] = useState<AuditLog | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | "unavailable">("loading");
  const [error, setError] = useState("");

  useEffect(() => {
    const controller = new AbortController();
    void (async () => {
      try {
        const response = await fetch("/v1/enterprise/audit", {
          cache: "no-store",
          signal: controller.signal,
        });
        if (!response.ok) {
          setStatus("unavailable");
          setError("Audit log unavailable");
          return;
        }
        const payload = (await response.json()) as AuditLog;
        if (payload.label !== STUB_LABEL || payload.source !== "audit_entries") {
          setStatus("unavailable");
          setError("Audit log response is missing the stored-row label");
          return;
        }
        setLog(payload);
        setStatus("ready");
        setError("");
      } catch (err) {
        if (controller.signal.aborted) return;
        setStatus("unavailable");
        setError(err instanceof Error ? err.message : "Audit log unavailable");
      }
    })();
    return () => controller.abort();
  }, []);

  const entries = log?.entries ?? [];

  return (
    <main
      className="audit-log-page"
      data-page="rbac-audit"
      data-status={status}
      data-audit-label={STUB_LABEL}
      data-org={log?.org_id ?? ""}
      data-coverage={log?.coverage ?? ""}
      data-source={log?.source ?? ""}
    >
      <header className="registry-bar">
        <div>
          <h1>RBAC audit</h1>
          <p className="audit-mock" data-mock-label="">
            {STUB_LABEL}
          </p>
          <p className="muted" data-audit-note="">
            {log?.note ?? "Stored audit_entries from jarvisd."}
          </p>
        </div>
        <a href="/">Home</a>
      </header>
      {error ? (
        <p className="registry-error" data-audit-error="">
          {error}
        </p>
      ) : null}
      <section className="settings-section">
        <h2>Stored rows</h2>
        {status === "ready" && entries.length === 0 ? (
          <p className="settings-empty" data-audit-empty="">
            No stored audit rows.
          </p>
        ) : null}
        {entries.map((row) => (
          <article
            key={row.id}
            className="settings-row"
            data-audit-row=""
            data-audit-id={row.id}
            data-action={row.action}
            data-actor-kind={row.actor_kind}
            data-actor-id={row.actor_id}
          >
            <div>
              <h3>{row.action}</h3>
              <p className="mono">
                {row.actor_kind} {row.actor_id}
              </p>
              <p className="mono" data-audit-body="">
                {row.body}
              </p>
            </div>
            <time dateTime={new Date(row.ts_ms).toISOString()} data-time={row.ts_ms}>
              {row.ts_ms}
            </time>
          </article>
        ))}
      </section>
    </main>
  );
}
