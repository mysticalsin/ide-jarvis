import { useEffect, useState } from "react";

type CrashEntry = {
  event_id: string;
  card_id: string;
  seq: number;
  ts_ms: number;
  agent_id?: string;
  kind: string;
  reason: string;
};

type DaemonNote = {
  source: string;
  mock: boolean;
  ts_ms: number;
  message: string;
  location: string;
};

type CrashBundle = {
  format: string;
  mock: boolean;
  daemon_version: string;
  org_id: string;
  project_id: string;
  generated_at_ms: number;
  crashes: CrashEntry[];
  crashes_omitted: number;
  recent_events: unknown[];
  recent_limit: number;
  daemon_notes: DaemonNote[];
  redaction: { applied: boolean; replacement: string };
};

function scopeFromSearch(search: string): { org: string; project: string; preview: boolean } {
  const params = new URLSearchParams(search);
  return {
    org: params.get("org") || "local",
    project: params.get("project") || "jarvis",
    preview: params.get("preview") === "mock",
  };
}

function mockBundle(org: string, project: string): CrashBundle {
  return {
    format: "jarvis.crash_bundle.v1",
    mock: true,
    daemon_version: "MOCK",
    org_id: org,
    project_id: project,
    generated_at_ms: 0,
    crashes: [],
    crashes_omitted: 0,
    recent_events: [],
    recent_limit: 0,
    daemon_notes: [],
    redaction: { applied: true, replacement: "[redacted]" },
  };
}

function downloadBundle(bundle: CrashBundle) {
  const blob = new Blob([JSON.stringify(bundle, null, 2)], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = bundle.mock
    ? "jarvis-crash-bundle-MOCK.json"
    : `jarvis-crash-bundle-${bundle.project_id}.json`;
  link.click();
  URL.revokeObjectURL(url);
}

export function CrashBundlePage({ search }: { search: string }) {
  const { org, project, preview } = scopeFromSearch(search);
  const [bundle, setBundle] = useState<CrashBundle | null>(preview ? mockBundle(org, project) : null);
  const [status, setStatus] = useState<"loading" | "ready" | "mock">(preview ? "mock" : "loading");

  useEffect(() => {
    if (preview) {
      setBundle(mockBundle(org, project));
      setStatus("mock");
      return;
    }
    const controller = new AbortController();
    const path = `/v1/orgs/${encodeURIComponent(org)}/projects/${encodeURIComponent(project)}/crash-bundle`;
    setStatus("loading");
    fetch(path, { cache: "no-store", signal: controller.signal })
      .then(async (response) => {
        if (!response.ok) throw new Error(`status ${response.status}`);
        const body = (await response.json()) as CrashBundle;
        if (body.mock) throw new Error("daemon marked the bundle MOCK");
        setBundle(body);
        setStatus("ready");
      })
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === "AbortError") return;
        setBundle(mockBundle(org, project));
        setStatus("mock");
      });
    return () => controller.abort();
  }, [org, project, preview]);

  const shown = bundle ?? mockBundle(org, project);
  const mock = status === "mock";

  return (
    <main className="crash-page" data-page="crash-bundle" data-status={status} data-mock={mock ? "true" : "false"}>
      <div className="crash-body">
        <h1>Crash report</h1>
        {mock ? (
          <p className="crash-banner" data-mock-banner="">
            MOCK preview. No crash was recorded.
          </p>
        ) : (
          <p className="crash-banner">
            Exported from the event log for {shown.org_id}/{shown.project_id}. Daemon {shown.daemon_version}.
          </p>
        )}
        {status === "loading" ? <p className="status">Loading the crash bundle…</p> : null}
        {status !== "loading" && shown.crashes.length === 0 ? (
          <p data-empty="">No crashes recorded.</p>
        ) : null}
        {shown.crashes.length > 0 ? (
          <ul className="crash-list">
            {shown.crashes.map((crash) => (
              <li key={crash.event_id} data-crash-id={crash.event_id} data-crash-reason={crash.reason}>
                <span>
                  {crash.card_id} seq {crash.seq}
                </span>
                <span>{crash.reason}</span>
              </li>
            ))}
          </ul>
        ) : null}
        {shown.daemon_notes.length > 0 ? (
          <ul className="crash-list">
            {shown.daemon_notes.map((note) => (
              <li key={`${note.ts_ms}-${note.message}`} data-daemon-note={note.mock ? "mock" : "daemon"}>
                {note.mock ? "MOCK " : ""}
                {note.message}
              </li>
            ))}
          </ul>
        ) : null}
        <button type="button" data-export-crash-bundle="" disabled={status === "loading"} onClick={() => downloadBundle(shown)}>
          Download crash bundle
        </button>
      </div>
    </main>
  );
}
