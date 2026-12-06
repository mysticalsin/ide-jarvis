import { useEffect, useState } from "react";
import { loadSeen, unreadCount, type NotificationItem } from "./unread";

export function UnreadBadge({ project }: { project: string }) {
  const [count, setCount] = useState<number | null>(null);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/notifications`, {
          cache: "no-store",
        });
        if (!response.ok) {
          if (!cancelled) setCount(null);
          return;
        }
        const body = (await response.json()) as { notifications?: NotificationItem[] };
        const ids = (body.notifications ?? []).map((item) => item.id);
        if (!cancelled) setCount(unreadCount(ids, loadSeen(project, localStorage)));
      } catch {
        if (!cancelled) setCount(null);
      }
    }
    void load();
    const onSeen = () => {
      void load();
    };
    window.addEventListener("jarvis-notifications-seen", onSeen);
    window.addEventListener("storage", onSeen);
    return () => {
      cancelled = true;
      window.removeEventListener("jarvis-notifications-seen", onSeen);
      window.removeEventListener("storage", onSeen);
    };
  }, [project]);

  if (count == null) return null;
  return (
    <span className="unread-count" data-unread-count={count}>
      {count}
    </span>
  );
}
