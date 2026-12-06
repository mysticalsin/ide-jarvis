import { useEffect, useState } from "react";
import {
  loadSeen,
  MOCK_NOTIFICATIONS,
  saveSeen,
  unreadCount,
  type NotificationItem,
} from "./unread";

type Status = "loading" | "ready" | "unavailable";
type Filter = "all" | "unread";

function persist(project: string, seen: Set<string>) {
  saveSeen(project, seen, localStorage);
  window.dispatchEvent(new CustomEvent("jarvis-notifications-seen", { detail: { project } }));
}

export function NotificationsPage({ search }: { search: string }) {
  const params = new URLSearchParams(search);
  const project = params.get("project") || "jarvis";
  const mock = params.get("mock") === "1";
  const [items, setItems] = useState<NotificationItem[]>(() => (mock ? MOCK_NOTIFICATIONS : []));
  const [status, setStatus] = useState<Status>(mock ? "ready" : "loading");
  const [filter, setFilter] = useState<Filter>("all");
  const [seen, setSeen] = useState<Set<string>>(() => loadSeen(project, localStorage));

  useEffect(() => {
    setSeen(loadSeen(project, localStorage));
  }, [project]);

  useEffect(() => {
    if (mock) {
      setItems(MOCK_NOTIFICATIONS);
      setStatus("ready");
      return;
    }
    const controller = new AbortController();
    setStatus("loading");
    void (async () => {
      try {
        const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/notifications`, {
          cache: "no-store",
          signal: controller.signal,
        });
        if (!response.ok) {
          setStatus("unavailable");
          setItems([]);
          return;
        }
        const body = (await response.json()) as { notifications?: NotificationItem[] };
        setItems(body.notifications ?? []);
        setStatus("ready");
      } catch (error) {
        if (error instanceof DOMException && error.name === "AbortError") return;
        setStatus("unavailable");
        setItems([]);
      }
    })();
    return () => controller.abort();
  }, [mock, project]);

  const unread = unreadCount(
    items.map((item) => item.id),
    seen,
  );
  const visible = items.filter((item) => filter === "all" || !seen.has(item.id));

  function markOne(id: string) {
    const next = new Set(seen);
    next.add(id);
    setSeen(next);
    persist(project, next);
  }

  function markAll() {
    const next = new Set(seen);
    for (const item of items) next.add(item.id);
    setSeen(next);
    persist(project, next);
  }

  const empty =
    filter === "unread"
      ? "No unread notifications."
      : mock
        ? "No sample rows."
        : "No notifications in the event log.";

  return (
    <main
      className="notifications"
      data-page="notifications"
      data-status={status}
      data-source={mock ? "mock" : "event_log"}
      data-read-state="browser"
    >
      <header className="topbar" data-topbar="">
        <h1>Notifications</h1>
        <p className="status" data-page-unread={unread}>
          {unread} unread
        </p>
        <button type="button" data-filter="all" aria-pressed={filter === "all"} onClick={() => setFilter("all")}>
          All
        </button>
        <button
          type="button"
          data-filter="unread"
          aria-pressed={filter === "unread"}
          onClick={() => setFilter("unread")}
        >
          Unread
        </button>
        <button type="button" data-mark-all-read="" disabled={unread === 0} onClick={markAll}>
          Mark all read
        </button>
      </header>
      {mock ? (
        <p className="banner banner-mock" data-mock-banner="">
          MOCK. These rows are not from the event log.
        </p>
      ) : (
        <p className="banner" data-log-banner="">
          From the event log. Unread is kept in this browser and is not an event.
        </p>
      )}
      {status === "loading" ? <p className="status">Loading notifications…</p> : null}
      {status === "unavailable" ? <p className="status">Notifications unavailable</p> : null}
      {status === "ready" && visible.length === 0 ? (
        <p className="status" data-empty="">
          {empty}
        </p>
      ) : null}
      <ul className="notification-list" data-notification-list="">
        {status === "ready"
          ? visible.map((item) => {
              const isUnread = !seen.has(item.id);
              return (
                <li
                  key={item.id}
                  className="note-row"
                  data-notification={item.id}
                  data-event-type={item.event_type}
                  data-tone={item.tone}
                  data-card={item.card_id}
                  data-unread={isUnread ? "yes" : "no"}
                >
                  <div>
                    <p className="note-title">{item.title}</p>
                    <p className="note-detail">{item.detail}</p>
                    <p className="note-meta">
                      {item.card_id} · {item.event_type}
                      {item.agent_id ? ` · ${item.agent_id}` : ""} · ts {item.ts_ms}
                    </p>
                  </div>
                  {isUnread ? (
                    <button type="button" data-mark-read={item.id} onClick={() => markOne(item.id)}>
                      Mark read
                    </button>
                  ) : (
                    <span data-read={item.id}>Read</span>
                  )}
                </li>
              );
            })
          : null}
      </ul>
    </main>
  );
}
