import { useEffect, useState } from "react";
import { mockNotifications } from "./fixture";

interface NotificationItem {
  id: string;
  event_id: string;
  card_id: string;
  title: string;
  agent_id?: string;
  kind: "needs_you" | "blocked" | "gate_failed" | "ci_failed";
  gate?: string;
  sentence: string;
  ts_ms: number;
}

interface NotificationDocument {
  status: string;
  surface: string;
  voice: string;
  spoken: boolean;
  project_id: string;
  event_count: number;
  notifications: NotificationItem[];
}

const KIND_LABEL: Record<NotificationItem["kind"], string> = {
  needs_you: "Needs you",
  blocked: "Blocked",
  gate_failed: "Gate failed",
  ci_failed: "CI failed",
};

export function NotificationCenter({ search }: { search: string }) {
  const project = new URLSearchParams(search).get("project") || "jarvis";
  const [projection, setProjection] = useState<NotificationDocument | null>(null);
  const [daemon, setDaemon] = useState<"loading" | "ok" | "unreachable">("loading");
  const [showMock, setShowMock] = useState(false);
  const [dismissResult, setDismissResult] = useState<{ id: string; status: string; error: string } | null>(
    null,
  );

  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      try {
        const response = await fetch(
          `/v1/projects/${encodeURIComponent(project)}/notifications?t=${Date.now()}`,
          { cache: "no-store" },
        );
        if (!response.ok) {
          if (!cancelled) {
            setDaemon("unreachable");
            setProjection(null);
          }
          return;
        }
        const payload = (await response.json()) as NotificationDocument;
        if (!cancelled) {
          setProjection(payload);
          setDaemon("ok");
        }
      } catch {
        if (!cancelled) {
          setDaemon("unreachable");
          setProjection(null);
        }
      }
    };
    void load();
    const timer = window.setInterval(() => void load(), 1000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [project]);

  async function dismiss(item: NotificationItem) {
    try {
      const response = await fetch(
        `/v1/projects/${encodeURIComponent(project)}/notifications/${encodeURIComponent(item.id)}/dismiss`,
        { method: "POST", cache: "no-store" },
      );
      const payload = (await response.json()) as { status?: string; error?: string };
      setDismissResult({
        id: item.id,
        status: payload.status ?? String(response.status),
        error: payload.error ?? `dismiss returned ${response.status}`,
      });
    } catch {
      setDismissResult({
        id: item.id,
        status: "unreachable",
        error: "daemon unreachable",
      });
    }
  }

  const items = projection?.notifications ?? [];

  return (
    <main className="notify-page" data-notification-center="" data-project={project}>
      <header className="topbar" data-topbar="">
        <h1>Notifications</h1>
        <a href={`/board?project=${encodeURIComponent(project)}`}>Board</a>
        <p className="stream" data-event-count={projection?.event_count ?? ""}>
          {projection ? `Projected from ${projection.event_count} events` : "Projection"}
        </p>
      </header>
      <p className="banner banner-stub" data-banner="stub">
        STUB. Open items are a projection of the event log. Voice is off. Dismiss does not write the
        log.
      </p>
      <div
        className="notify-meta"
        data-status={projection?.status ?? "loading"}
        data-voice={projection?.voice ?? ""}
        data-spoken={projection ? String(projection.spoken) : ""}
        data-surface={projection?.surface ?? ""}
        data-daemon={daemon}
        data-open-count={daemon === "ok" ? items.length : ""}
      >
        {daemon === "loading" ? <p>Loading the projection…</p> : null}
        {daemon === "unreachable" ? <p data-daemon-message="">daemon unreachable</p> : null}
        {daemon === "ok" && items.length === 0 ? <p data-empty="">No open notifications.</p> : null}
      </div>
      <ul className="notify-list" data-live-list="">
        {items.map((item) => (
          <li key={item.id} data-item={item.id} data-kind={item.kind} data-event-id={item.event_id}>
            <p className="notify-kind">{KIND_LABEL[item.kind]}</p>
            <p className="notify-sentence" data-sentence="">
              {item.sentence}
            </p>
            <p className="muted">
              {item.card_id}
              {item.agent_id ? ` · ${item.agent_id}` : ""}
              {` · event ${item.event_id}`}
            </p>
            <button type="button" data-dismiss={item.id} onClick={() => void dismiss(item)}>
              Dismiss
            </button>
            {dismissResult?.id === item.id ? (
              <p data-dismiss-result={dismissResult.status}>{dismissResult.error}</p>
            ) : null}
          </li>
        ))}
      </ul>
      <div className="notify-mock-bar">
        <button
          type="button"
          data-mock-toggle=""
          aria-pressed={showMock}
          onClick={() => setShowMock((open) => !open)}
        >
          {showMock ? "Hide MOCK preview" : "Show MOCK preview"}
        </button>
      </div>
      {showMock ? (
        <section data-mock-list="" data-banner="mock">
          <p>MOCK fixture · STUB · not a live event</p>
          <ul>
            {mockNotifications.map((item) => (
              <li key={item.id} data-mock-item={item.id} data-kind={item.kind}>
                <p>{item.label}</p>
                <p data-mock-sentence="">{item.sentence}</p>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
    </main>
  );
}
