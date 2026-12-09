import { useEffect, useRef, useState } from "react";
import { navigateSpa } from "../chrome/Shell";
import { formatShortcut } from "../palette/catalog";

interface StudioTopbarProps {
  title: string;
  project: string;
  inboxCount?: number;
  onNewTask?: () => void;
  onNewProject?: () => void;
}

export function StudioTopbar({
  title,
  project,
  inboxCount = 0,
  onNewTask,
  onNewProject,
}: StudioTopbarProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (event: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(event.target as Node)) {
        setMenuOpen(false);
      }
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setMenuOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [menuOpen]);

  return (
    <header className="topbar studio-topbar" data-topbar="">
      <div className="studio-topbar-crumb">
        <h1>{title}</h1>
      </div>
      <div className="studio-topbar-right">
        <button
          type="button"
          className="studio-search-trigger"
          data-studio-search=""
          onClick={() => window.dispatchEvent(new CustomEvent("jarvis-open-palette"))}
        >
          <svg
            viewBox="0 0 16 16"
            width="13"
            height="13"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
            aria-hidden="true"
          >
            <circle cx="7" cy="7" r="4.5" />
            <path d="m10.5 10.5 3 3" />
          </svg>
          <span>Search or jump to…</span>
          <kbd>{formatShortcut("Mod+K")}</kbd>
        </button>

        <button
          type="button"
          className="studio-icon-btn"
          data-studio-bell=""
          title={inboxCount > 0 ? `${inboxCount} items in Inbox` : "Open Inbox"}
          aria-label="Open Inbox"
          onClick={() => navigateSpa(`/inbox?project=${encodeURIComponent(project)}`)}
        >
          <svg
            viewBox="0 0 16 16"
            width="14"
            height="14"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.4"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
          >
            <path d="M4.2 6.5a3.8 3.8 0 0 1 7.6 0c0 3 1.2 4.2 1.7 4.7H2.5c.5-.5 1.7-1.7 1.7-4.7Z" />
            <path d="M6.6 13.2a1.5 1.5 0 0 0 2.8 0" />
          </svg>
          {inboxCount > 0 ? <span className="studio-bell-dot" aria-hidden="true" /> : null}
        </button>

        <div className="studio-new-wrap" ref={menuRef}>
          <button
            type="button"
            className="studio-new-btn"
            data-studio-new-menu=""
            aria-expanded={menuOpen}
            onClick={() => setMenuOpen((v) => !v)}
          >
            <span>+ New</span>
            <svg
              viewBox="0 0 12 12"
              width="10"
              height="10"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="m3 4.5 3 3 3-3" />
            </svg>
          </button>
          {menuOpen ? (
            <div className="studio-new-popover" role="menu" data-studio-new-popover="">
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setMenuOpen(false);
                  if (onNewTask) onNewTask();
                  else navigateSpa(`/tasks?project=${encodeURIComponent(project)}&new=1`);
                }}
              >
                <strong>New task / idea</strong>
                <span className="muted">Capture a card on any project board</span>
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setMenuOpen(false);
                  navigateSpa(`/threads?project=${encodeURIComponent(project)}`);
                }}
              >
                <strong>New agent thread</strong>
                <span className="muted">Launch a thread-first coding session</span>
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setMenuOpen(false);
                  if (onNewProject) onNewProject();
                  else navigateSpa(`/overview?project=${encodeURIComponent(project)}&newProject=1`);
                }}
              >
                <strong>New project</strong>
                <span className="muted">Register a new project workspace</span>
              </button>
            </div>
          ) : null}
        </div>
      </div>
    </header>
  );
}
