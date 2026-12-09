import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ConnectedOfflineBanner } from "../link/OfflineBanner";
import { WelcomeNudge } from "../onboarding/WelcomeFlow";
import { formatShortcut } from "../palette/catalog";
import { projectTone } from "../studio_workspace/types";
import { BrandMark, ProjectGlyph, SubviewGlyph } from "../studio_workspace/StudioIcons";
import { ThemeSwitch } from "../theme/ThemeSwitch";

export interface RailThread {
  id: string;
  title: string;
  lane: string;
  agent: string | null;
  needsInput: boolean;
  blocked: boolean;
}

interface ProjectEntry {
  id: string;
  name: string;
}

interface NavItem {
  id: string;
  href: string;
  label: string;
  shortcut?: string;
  icon: IconName;
  controlEntry?: boolean;
  badge?: number;
  badgeTone?: "wait" | "muted";
}

type IconName =
  | "overview"
  | "inbox"
  | "tasks"
  | "activity"
  | "threads"
  | "board"
  | "code"
  | "factory"
  | "fleet"
  | "terminal"
  | "roster"
  | "models"
  | "studio"
  | "lessons"
  | "universe"
  | "brain"
  | "registry"
  | "audit"
  | "settings"
  | "crash"
  | "benchmark";

export function navigateSpa(href: string) {
  if (typeof window === "undefined") return;
  if (window.location.hash.startsWith("#/")) {
    window.location.assign(href);
    return;
  }
  window.history.pushState(null, "", href);
  window.dispatchEvent(new PopStateEvent("popstate"));
}

/** Calm studio top navigation: Home overview, Inbox approvals, My Tasks, and live Activity. */
const STUDIO_TOP: readonly NavItem[] = [
  { id: "overview", href: "/overview", label: "Home", icon: "overview" },
  { id: "inbox", href: "/inbox", label: "Inbox", icon: "inbox" },
  { id: "tasks", href: "/tasks", label: "My Tasks", icon: "tasks" },
  { id: "activity", href: "/activity", label: "Activity", icon: "activity" },
];

/** Always-visible rail items: the six places most sessions live. */
const PRIMARY: readonly NavItem[] = [
  { id: "threads", href: "/threads", label: "Threads", icon: "threads" },
  { id: "code", href: "/code", label: "Code", shortcut: "Mod+1", icon: "code" },
  { id: "board", href: "/board", label: "Board", shortcut: "Mod+2", icon: "board" },
  { id: "factory", href: "/factory", label: "Factory", shortcut: "Mod+3", icon: "factory" },
  {
    id: "control-room",
    href: "/control-room",
    label: "Control Room",
    shortcut: "Mod+4",
    icon: "terminal",
    controlEntry: true,
  },
  { id: "models", href: "/models", label: "Models & LLMs", icon: "models" },
];

/** Project sub-views shown under the active project in the sidebar tree. */
const PROJECT_SUBVIEWS: ReadonlyArray<{ id: string; label: string }> = [
  { id: "overview", label: "Overview" },
  { id: "board", label: "Board" },
  { id: "list", label: "List" },
  { id: "table", label: "Table" },
  { id: "timeline", label: "Timeline" },
  { id: "files", label: "Files" },
];

/** Secondary items, grouped under the "More" disclosure. */
const MORE_WORKSPACE: readonly NavItem[] = [
  { id: "fleet", href: "/fleet", label: "Fleet & Autopilot", icon: "fleet" },
  { id: "roster", href: "/roster", label: "Agent roster", icon: "roster" },
];

const INTELLIGENCE: readonly NavItem[] = [
  { id: "studio", href: "/studio", label: "Harness Studio", shortcut: "Mod+6", icon: "studio" },
  { id: "lessons", href: "/lessons", label: "Lessons", icon: "lessons" },
];

const SKY_MODES: readonly NavItem[] = [
  { id: "universe", href: "/universe?universe=1", label: "Universe & Brain", shortcut: "Mod+7", icon: "universe" },
];

const PLATFORM: readonly NavItem[] = [
  { id: "registry", href: "/registry", label: "Runtime registry", icon: "registry" },
  { id: "audit", href: "/audit", label: "RBAC audit", icon: "audit" },
  { id: "settings", href: "/settings", label: "Project settings", icon: "settings" },
  { id: "crash-bundle", href: "/crash-bundle", label: "Diagnostics", icon: "crash" },
  { id: "benchmark", href: "/benchmark", label: "Benchmark", icon: "benchmark" },
];

/** Every rail destination except the flag-gated Universe; the omnibar's Routes group reads this. */
export const RAIL_DESTINATIONS: ReadonlyArray<{ id: string; href: string; label: string }> = [
  ...STUDIO_TOP,
  ...PRIMARY,
  ...MORE_WORKSPACE,
  ...INTELLIGENCE,
  ...PLATFORM,
].map(({ id, href, label }) => ({ id, href, label }));

const RAIL_MORE_KEY = "jarvis.rail.more";

/** Routes that live under "More"; when one is active the disclosure auto-expands. */
const MORE_ROUTES = new Set<string>([
  ...MORE_WORKSPACE.map((item) => item.id),
  ...INTELLIGENCE.map((item) => item.id),
  ...SKY_MODES.map((item) => item.id),
  "brain",
  ...PLATFORM.map((item) => item.id),
]);

function readMoreOpen(): boolean {
  try {
    return window.localStorage.getItem(RAIL_MORE_KEY) === "open";
  } catch {
    return false;
  }
}

function writeMoreOpen(open: boolean) {
  try {
    window.localStorage.setItem(RAIL_MORE_KEY, open ? "open" : "closed");
  } catch {
    // Storage can be unavailable; the disclosure still works for this page.
  }
}

const PROJECT_ROUTES = new Set([
  "overview",
  "inbox",
  "tasks",
  "activity",
  "threads",
  "code",
  "board",
  "fleet",
  "factory",
  "roster",
  "models",
  "studio",
  "lessons",
  "settings",
  "crash-bundle",
]);

const THREAD_PRIORITY: Record<string, number> = {
  needs_you: 0,
  working: 1,
  review: 2,
  qa: 3,
  ready_to_merge: 4,
  ready: 5,
  specced: 6,
  ideas: 7,
};

function threadsStorageKey(project: string): string {
  return `jarvis.rail.threads.${project}`;
}

function readCachedThreads(project: string): RailThread[] {
  try {
    const raw = window.sessionStorage.getItem(threadsStorageKey(project));
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    return Array.isArray(parsed) ? (parsed as RailThread[]) : [];
  } catch {
    return [];
  }
}

function writeCachedThreads(project: string, threads: RailThread[]) {
  try {
    window.sessionStorage.setItem(threadsStorageKey(project), JSON.stringify(threads));
  } catch {
    // Session storage can be unavailable in private browsing contexts.
  }
}

function threadDotTone(thread: RailThread): "wait" | "fail" | "accent" | "pass" | "muted" {
  if (thread.blocked) return "fail";
  if (thread.needsInput || thread.lane === "needs_you" || thread.lane === "qa") return "wait";
  if (thread.lane === "working" || thread.lane === "review") return "accent";
  if (thread.lane === "ready_to_merge" || thread.lane === "merged" || thread.lane === "shipped") return "pass";
  return "muted";
}

function modeHref(item: NavItem, project: string): string {
  if (PROJECT_ROUTES.has(item.id)) {
    return `${item.href}?project=${encodeURIComponent(project)}`;
  }
  return item.href;
}

function NavIcon({ name }: { name: IconName }) {
  return (
    <svg
      className="rail-icon"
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
      {name === "overview" ? (
        <>
          <path d="M2.5 7.4 8 2.6l5.5 4.8" />
          <path d="M4 6.4v6.6a.8.8 0 0 0 .8.8h6.4a.8.8 0 0 0 .8-.8V6.4" />
        </>
      ) : name === "inbox" ? (
        <>
          <path d="M2.4 9.2 3.8 3.5h8.4l1.4 5.7v3.6a1 1 0 0 1-1 1H3.4a1 1 0 0 1-1-1V9.2Z" />
          <path d="M2.4 9.2h3.3l1.1 1.7h2.4l1.1-1.7h3.3" />
        </>
      ) : name === "tasks" ? (
        <>
          <circle cx="8" cy="8" r="5.6" />
          <path d="m5.5 8.1 1.7 1.7 3.4-3.6" />
        </>
      ) : name === "activity" ? (
        <path d="M2 8.5h2.4l1.6-4.2 2.4 7.4 1.8-4.2 1.2 1h2.6" />
      ) : name === "threads" ? (
        <>
          <path d="M2.5 4.2A1.7 1.7 0 0 1 4.2 2.5h7.6a1.7 1.7 0 0 1 1.7 1.7v5.6a1.7 1.7 0 0 1-1.7 1.7H6.5L3.2 14v-2.5h-.7a1.7 1.7 0 0 1-1.7-1.7V4.2Z" />
          <path d="M5.2 6h5.6M5.2 8.4h3.6" />
        </>
      ) : name === "board" ? (
        <>
          <rect x="2" y="2.5" width="3.2" height="11" rx="0.8" />
          <rect x="6.4" y="2.5" width="3.2" height="7.5" rx="0.8" />
          <rect x="10.8" y="2.5" width="3.2" height="9.5" rx="0.8" />
        </>
      ) : name === "code" ? (
        <>
          <path d="M5.5 4.5 2 8l3.5 3.5" />
          <path d="M10.5 4.5 14 8l-3.5 3.5" />
          <path d="M9 3 7 13" />
        </>
      ) : name === "factory" ? (
        <>
          <circle cx="3.5" cy="8" r="1.8" />
          <circle cx="12.5" cy="4.5" r="1.8" />
          <circle cx="12.5" cy="11.5" r="1.8" />
          <path d="M5.3 7.4 10.7 5.1M5.3 8.6 10.7 10.9" />
        </>
      ) : name === "fleet" ? (
        <>
          <path d="M8 2.2 13.8 5.2 8 8.2 2.2 5.2 8 2.2Z" />
          <path d="m2.2 8.2 5.8 3 5.8-3" />
          <path d="m2.2 11.2 5.8 3 5.8-3" />
        </>
      ) : name === "terminal" ? (
        <>
          <rect x="1.8" y="2.5" width="12.4" height="11" rx="1.5" />
          <path d="M4.5 6.2 6.8 8 4.5 9.8M8.2 9.8h3.2" />
        </>
      ) : name === "roster" ? (
        <>
          <circle cx="6" cy="5.5" r="2.2" />
          <path d="M2.2 13c.4-2.1 1.9-3.3 3.8-3.3s3.4 1.2 3.8 3.3" />
          <circle cx="11.4" cy="6.2" r="1.6" />
          <path d="M10.8 9.9c1.4.2 2.5 1.2 2.9 3.1" />
        </>
      ) : name === "models" ? (
        <>
          <rect x="4.5" y="4.5" width="7" height="7" rx="1.2" />
          <path d="M6.5 2v2.5M9.5 2v2.5M6.5 11.5V14M9.5 11.5V14M2 6.5h2.5M2 9.5h2.5M11.5 6.5H14M11.5 9.5H14" />
        </>
      ) : name === "studio" ? (
        <>
          <path d="M3 4.5h10M3 8h10M3 11.5h10" />
          <circle cx="6" cy="4.5" r="1.3" fill="var(--bg)" />
          <circle cx="10.5" cy="8" r="1.3" fill="var(--bg)" />
          <circle cx="7.5" cy="11.5" r="1.3" fill="var(--bg)" />
        </>
      ) : name === "lessons" ? (
        <>
          <path d="M2.5 3.2h4.2c1 0 1.3.5 1.3 1.3v8.7c-.4-.6-1-.9-1.8-.9H2.5V3.2Z" />
          <path d="M13.5 3.2H9.3c-1 0-1.3.5-1.3 1.3v8.7c.4-.6 1-.9 1.8-.9h3.7V3.2Z" />
        </>
      ) : name === "universe" ? (
        <>
          <circle cx="8" cy="8" r="2" />
          <ellipse cx="8" cy="8" rx="6" ry="2.6" transform="rotate(-24 8 8)" />
        </>
      ) : name === "brain" ? (
        <>
          <path d="M8 3.2a2.6 2.6 0 0 0-4.8 1.5 2.4 2.4 0 0 0-.6 4.4 2.5 2.5 0 0 0 2.7 3.7H8V3.2Z" />
          <path d="M8 3.2a2.6 2.6 0 0 1 4.8 1.5 2.4 2.4 0 0 1 .6 4.4 2.5 2.5 0 0 1-2.7 3.7H8V3.2Z" />
        </>
      ) : name === "registry" ? (
        <>
          <path d="M8 2 13.5 5v6L8 14 2.5 11V5L8 2Z" />
          <path d="M2.5 5 8 8l5.5-3M8 8v6" />
        </>
      ) : name === "audit" ? (
        <>
          <path d="M8 2 13 4.2v3.6c0 3.1-2 5.2-5 6.2-3-1-5-3.1-5-6.2V4.2L8 2Z" />
          <path d="m6 8 1.4 1.5L10.3 6.5" />
        </>
      ) : name === "settings" ? (
        <>
          <circle cx="8" cy="8" r="2.2" />
          <path d="M8 2v1.5M8 12.5V14M2 8h1.5M12.5 8H14M3.8 3.8l1 1M11.2 11.2l1 1M12.2 3.8l-1 1M4.8 11.2l-1 1" />
        </>
      ) : name === "crash" ? (
        <>
          <path d="M8 2.2 14 13H2L8 2.2Z" />
          <path d="M8 6.5v3M8 11.3v.2" />
        </>
      ) : (
        <>
          <path d="M2.5 12.5V8.5M6.2 12.5V5.5M9.8 12.5V7M13.5 12.5V3.5" />
        </>
      )}
    </svg>
  );
}

function ModeList({
  modes,
  active,
  project,
}: {
  modes: ReadonlyArray<NavItem>;
  active: string;
  project: string;
}) {
  return (
    <ul className="rail-nav">
      {modes.map((mode) => {
        const href = modeHref(mode, project);
        const isCurrent =
          active === mode.id ||
          (mode.id === "code" && (active === "codemirror" || active === "monaco")) ||
          (mode.id === "control-room" && active === "control") ||
          (mode.id === "universe" && active === "brain");
        return (
          <li key={mode.id}>
            <a
              href={href}
              title={mode.label}
              aria-current={isCurrent ? "page" : undefined}
              data-control-room-entry={mode.controlEntry ? "" : undefined}
              onClick={(event) => {
                if (
                  event.metaKey ||
                  event.ctrlKey ||
                  event.shiftKey ||
                  event.altKey ||
                  event.button !== 0
                ) {
                  return;
                }
                event.preventDefault();
                navigateSpa(href);
              }}
            >
              <span className="rail-item-main">
                <NavIcon name={mode.icon} />
                <span className="rail-item-label">{mode.label}</span>
              </span>
              {mode.badge && mode.badge > 0 ? (
                <span
                  className={
                    mode.badgeTone === "wait" ? "rail-count-pill is-wait" : "rail-count-pill"
                  }
                  data-rail-badge={mode.id}
                >
                  {mode.badge}
                </span>
              ) : mode.shortcut ? (
                <kbd className="rail-kbd">{formatShortcut(mode.shortcut)}</kbd>
              ) : null}
            </a>
          </li>
        );
      })}
    </ul>
  );
}

function ProjectSwitcher({ project, active }: { project: string; active: string }) {
  const [open, setOpen] = useState(false);
  const [projects, setProjects] = useState<ProjectEntry[]>([{ id: project, name: project }]);
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState("");
  const [createError, setCreateError] = useState<string | null>(null);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    void fetch("/v1/projects", { cache: "no-store" })
      .then(async (response) => {
        if (!response.ok) return;
        const body = (await response.json()) as { projects?: ProjectEntry[] };
        if (cancelled) return;
        const list = body.projects ?? [];
        const hasCurrent = list.some((entry) => entry.id === project);
        setProjects(hasCurrent ? list : [{ id: project, name: project }, ...list]);
      })
      .catch(() => {
        if (!cancelled) setProjects([{ id: project, name: project }]);
      });
    const onPointerDown = (event: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(event.target as Node)) {
        setOpen(false);
        setCreating(false);
        setCreateError(null);
      }
    };
    window.addEventListener("mousedown", onPointerDown);
    return () => {
      cancelled = true;
      window.removeEventListener("mousedown", onPointerDown);
    };
  }, [open, project]);

  function switchProject(nextId: string) {
    setOpen(false);
    setCreating(false);
    const params = new URLSearchParams(window.location.search);
    params.set("project", nextId);
    const basePath = active === "home" || active === "board" ? "/board" : window.location.pathname;
    window.location.assign(`${basePath}?${params.toString()}`);
  }

  async function onCreate(event: FormEvent) {
    event.preventDefault();
    const trimmed = newName.trim();
    if (!trimmed) return;
    const slug = trimmed
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "");
    if (!slug) {
      setCreateError("Use letters or numbers in the project name.");
      return;
    }
    try {
      const response = await fetch("/v1/projects", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ id: slug, name: trimmed }),
      });
      const body = (await response.json().catch(() => ({}))) as { error?: string; id?: string };
      if (!response.ok) {
        setCreateError(body.error ?? `create failed (${response.status})`);
        return;
      }
      setCreateError(null);
      setNewName("");
      switchProject(body.id ?? slug);
    } catch (err) {
      setCreateError(err instanceof Error ? err.message : "Could not reach daemon");
    }
  }

  return (
    <div className="rail-project-wrap" ref={wrapRef}>
      <div className="rail-project-row">
        <button
          type="button"
          className="rail-project-trigger"
          data-project={project}
          data-project-switcher=""
          aria-expanded={open}
          onClick={() => setOpen((current) => !current)}
          title="Switch or create project"
        >
          <span className="rail-project-dot" aria-hidden="true" />
          <span className="rail-project-name">{project}</span>
          <svg
            className="rail-chevron"
            viewBox="0 0 12 12"
            width="11"
            height="11"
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
        <button
          type="button"
          className="rail-quick-add"
          data-rail-new-idea=""
          title="New idea (N)"
          aria-label="New idea"
          onClick={() => {
            if (active === "board" || active === "home") {
              window.dispatchEvent(new CustomEvent("jarvis-command", { detail: { id: "idea.new" } }));
              return;
            }
            sessionStorage.setItem("jarvis-pending-command", "idea.new");
            window.location.assign(`/board?project=${encodeURIComponent(project)}`);
          }}
        >
          +
        </button>
      </div>
      {open ? (
        <div className="project-popover" data-project-menu="">
          <ul className="project-list">
            {projects.map((entry) => (
              <li key={entry.id}>
                <button
                  type="button"
                  className={entry.id === project ? "project-option project-option-active" : "project-option"}
                  data-project-option={entry.id}
                  onClick={() => switchProject(entry.id)}
                >
                  <span className="rail-project-dot" aria-hidden="true" />
                  <span>{entry.name || entry.id}</span>
                  {entry.name && entry.name !== entry.id ? <span className="mono">{entry.id}</span> : null}
                </button>
              </li>
            ))}
          </ul>
          {creating ? (
            <form className="project-create-form" onSubmit={(event) => void onCreate(event)}>
              <input
                data-new-project-name=""
                value={newName}
                placeholder="Project name…"
                aria-label="New project name"
                autoFocus
                onChange={(event) => setNewName(event.target.value)}
              />
              <div className="project-create-actions">
                <button type="submit" className="btn-accent">
                  Create
                </button>
                <button type="button" onClick={() => setCreating(false)}>
                  Cancel
                </button>
              </div>
              {createError ? <p className="project-create-error">{createError}</p> : null}
            </form>
          ) : (
            <button
              type="button"
              className="project-new-btn"
              data-open-new-project=""
              onClick={() => setCreating(true)}
            >
              + New project
            </button>
          )}
        </div>
      ) : null}
    </div>
  );
}

export function AppShell({
  active,
  project,
  link = true,
  universeEnabled = false,
  children,
}: {
  active: string;
  project: string;
  link?: boolean;
  universeEnabled?: boolean;
  children: ReactNode;
}) {
  const intelligenceItems = universeEnabled ? [...INTELLIGENCE, ...SKY_MODES] : INTELLIGENCE;
  const activeInMore = MORE_ROUTES.has(active);
  const [moreOpen, setMoreOpen] = useState<boolean>(() => activeInMore || readMoreOpen());
  const [threads, setThreads] = useState<RailThread[]>(() => readCachedThreads(project));
  const [activeCardId, setActiveCardId] = useState<string | null>(null);
  const [railCollapsed, setRailCollapsed] = useState(false);
  const [studioProjects, setStudioProjects] = useState<Array<{ id: string; name: string; needs_you: number }>>(() => [
    { id: project, name: project, needs_you: 0 },
  ]);
  const [studioCounts, setStudioCounts] = useState<{ inbox: number; openTasks: number; needsYou: number }>({
    inbox: 0,
    openTasks: 0,
    needsYou: 0,
  });
  const [expandedProject, setExpandedProject] = useState<string>(project);
  const [activeBoardView, setActiveBoardView] = useState<string>(() => {
    if (typeof window === "undefined") return "board";
    return new URLSearchParams(window.location.search).get("view") || "board";
  });

  useEffect(() => {
    setThreads(readCachedThreads(project));
    setExpandedProject(project);
  }, [project]);

  useEffect(() => {
    const syncView = () => {
      setActiveBoardView(new URLSearchParams(window.location.search).get("view") || "board");
    };
    syncView();
    window.addEventListener("popstate", syncView);
    window.addEventListener("jarvis-board-view", syncView);
    return () => {
      window.removeEventListener("popstate", syncView);
      window.removeEventListener("jarvis-board-view", syncView);
    };
  }, [active, project]);

  useEffect(() => {
    if (
      active === "benchmark" ||
      active === "codemirror" ||
      active === "monaco" ||
      active === "control"
    ) {
      return;
    }
    let cancelled = false;
    const loadRailStudio = () => {
      void fetch("/v1/studio/workspace?limit=1", { cache: "no-store" })
        .then(async (res) => {
          if (!res.ok || cancelled) return;
          const body = (await res.json()) as {
            summary?: { inbox_count?: number; open_tasks?: number; needs_you?: number };
            projects?: Array<{ id: string; name: string; needs_you?: number }>;
          };
          if (cancelled) return;
          setStudioCounts({
            inbox: body.summary?.inbox_count ?? 0,
            openTasks: body.summary?.open_tasks ?? 0,
            needsYou: body.summary?.needs_you ?? 0,
          });
          const list = (body.projects ?? []).map((p) => ({
            id: p.id,
            name: p.name || p.id,
            needs_you: p.needs_you ?? 0,
          }));
          if (!list.some((p) => p.id === project)) {
            list.unshift({ id: project, name: project, needs_you: 0 });
          }
          setStudioProjects(list);
        })
        .catch(() => {
          // Daemon may not be running in static Vite-only tests.
        });
    };
    loadRailStudio();
    const onRefresh = () => loadRailStudio();
    window.addEventListener("jarvis-studio-refresh", onRefresh);
    return () => {
      cancelled = true;
      window.removeEventListener("jarvis-studio-refresh", onRefresh);
    };
  }, [active, project]);

  useEffect(() => {
    // Keep the current page's link visible: a route inside "More" opens the disclosure.
    if (activeInMore) setMoreOpen(true);
  }, [activeInMore]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (mod && !event.shiftKey && !event.altKey && event.key === "\\") {
        event.preventDefault();
        setRailCollapsed((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    const onSync = (event: Event) => {
      const detail = (
        event as CustomEvent<{ project?: string; selected?: string | null; threads?: RailThread[] }>
      ).detail;
      if (!detail || detail.project !== project) return;
      if (Array.isArray(detail.threads)) {
        setThreads(detail.threads);
        writeCachedThreads(project, detail.threads);
      }
      if ("selected" in detail) {
        setActiveCardId(detail.selected ?? null);
      }
    };
    window.addEventListener("jarvis-board-threads", onSync);
    return () => window.removeEventListener("jarvis-board-threads", onSync);
  }, [project]);

  const orderedThreads = [...threads]
    .filter((thread) => thread.lane !== "merged" && thread.lane !== "shipped" && thread.lane !== "learned" && thread.lane !== "dropped")
    .sort((left, right) => {
      const lp = THREAD_PRIORITY[left.lane] ?? 99;
      const rp = THREAD_PRIORITY[right.lane] ?? 99;
      if (lp !== rp) return lp - rp;
      return left.title.localeCompare(right.title);
    });
  const visibleThreads = orderedThreads.slice(0, 7);
  const needsCount = orderedThreads.filter((thread) => thread.lane === "needs_you").length;
  const isStudioRoute =
    active === "overview" || active === "inbox" || active === "tasks" || active === "activity";
  const showBoardCardsInRail =
    !isStudioRoute && active !== "threads" && (visibleThreads.length > 0 || active === "board" || active === "home");

  const studioTopItems: NavItem[] = STUDIO_TOP.map((item) => {
    if (item.id === "inbox") {
      const count = Math.max(studioCounts.inbox, needsCount);
      return {
        ...item,
        badge: count > 0 ? count : undefined,
        badgeTone: studioCounts.needsYou > 0 || needsCount > 0 ? "wait" : "muted",
      };
    }
    if (item.id === "tasks") {
      return {
        ...item,
        badge: studioCounts.openTasks > 0 ? studioCounts.openTasks : undefined,
        badgeTone: "muted",
      };
    }
    return item;
  });

  return (
    <div
      className={`app-shell ${railCollapsed ? "is-rail-collapsed" : ""}`}
      data-app-shell=""
      data-rail-collapsed={railCollapsed ? "yes" : "no"}
    >
      <nav className="rail" data-rail="" aria-label="Workspace">
        <div className="rail-brand">
          <a
            href="/"
            className="rail-brand-link"
            aria-label="Jarvis IDE Home"
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
              e.preventDefault();
              navigateSpa("/");
            }}
          >
            <BrandMark />
            <span className="rail-brand-title">Jarvis</span>
          </a>
          <div className="rail-brand-actions">
            <ThemeSwitch />
            <button
              type="button"
              className="rail-collapse-btn"
              data-rail-collapse=""
              title={railCollapsed ? "Expand sidebar (Ctrl+\\)" : "Collapse sidebar (Ctrl+\\)"}
              aria-label={railCollapsed ? "Expand sidebar" : "Collapse sidebar"}
              onClick={() => setRailCollapsed((v) => !v)}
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
                <rect x="2" y="2.5" width="12" height="11" rx="2" />
                <path d="M5.8 2.5v11" />
              </svg>
            </button>
          </div>
        </div>
        <div className={`rail-context ${isStudioRoute ? "is-compact" : ""}`}>
          <ProjectSwitcher project={project} active={active} />
          {!isStudioRoute ? (
            <button
              type="button"
              className="rail-command-btn"
              onClick={() => window.dispatchEvent(new CustomEvent("jarvis-open-palette"))}
            >
              <span className="rail-command-label">
                <svg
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
                <span>Search or jump…</span>
              </span>
              <kbd>{formatShortcut("Mod+K")}</kbd>
            </button>
          ) : null}
          <WelcomeNudge />
        </div>
        <div className="rail-scroll">
          <div className="rail-studio-top" data-rail-studio-nav="">
            <ModeList modes={studioTopItems} active={active} project={project} />
          </div>

          <p className="rail-label">Workspace</p>
          <ModeList modes={PRIMARY} active={active} project={project} />

          <div className="rail-section-head">
            <p className="rail-label">Projects</p>
            <button
              type="button"
              className="rail-mini-add"
              title="New project"
              aria-label="New project"
              onClick={() => navigateSpa(`/overview?project=${encodeURIComponent(project)}&newProject=1`)}
            >
              +
            </button>
          </div>
          <ul className="rail-projects-tree" data-rail-projects="">
            {studioProjects.slice(0, 8).map((entry) => {
              const isOpen = expandedProject === entry.id;
              const tone = projectTone(entry.id);
              return (
                <li key={entry.id} className="rail-project-branch" data-rail-project={entry.id}>
                  <button
                    type="button"
                    className={
                      entry.id === project
                        ? "rail-project-branch-btn is-current"
                        : "rail-project-branch-btn"
                    }
                    aria-expanded={isOpen}
                    onClick={() => {
                      if (entry.id !== project) {
                        setExpandedProject(entry.id);
                        navigateSpa(`/board?project=${encodeURIComponent(entry.id)}&view=overview`);
                      } else {
                        setExpandedProject((curr) => (curr === entry.id ? "" : entry.id));
                      }
                    }}
                  >
                    <span className="rail-item-main">
                      <span className={`rail-proj-tile studio-proj-tile-${tone}`} aria-hidden="true">
                        <ProjectGlyph tone={tone} size={11} />
                      </span>
                      <span className="rail-item-label">{entry.name}</span>
                    </span>
                    {entry.needs_you > 0 ? (
                      <span className="rail-count-pill is-wait">{entry.needs_you}</span>
                    ) : (
                      <span className={`rail-proj-status-dot studio-proj-dot-${tone}`} aria-hidden="true" />
                    )}
                  </button>
                  {isOpen ? (
                    <ul className="rail-project-subviews" data-rail-project-views={entry.id}>
                      {PROJECT_SUBVIEWS.map((view) => {
                        const href = `/board?project=${encodeURIComponent(entry.id)}&view=${view.id}`;
                        const isActiveSub =
                          (active === "board" || active === "home") &&
                          entry.id === project &&
                          activeBoardView === view.id;
                        return (
                          <li key={view.id}>
                            <a
                              href={href}
                              className={isActiveSub ? "rail-subview is-active" : "rail-subview"}
                              data-rail-subview={`${entry.id}:${view.id}`}
                              onClick={(e) => {
                                if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) {
                                  return;
                                }
                                e.preventDefault();
                                navigateSpa(href);
                              }}
                            >
                              <SubviewGlyph view={view.id} />
                              <span>{view.label}</span>
                            </a>
                          </li>
                        );
                      })}
                    </ul>
                  ) : null}
                </li>
              );
            })}
          </ul>

          {showBoardCardsInRail ? (
            <>
              <div className="rail-section-head">
                <p className="rail-label">Active Cards</p>
                {needsCount > 0 ? (
                  <span className="rail-badge rail-badge-wait" title={`${needsCount} waiting on you`}>
                    {needsCount} waiting
                  </span>
                ) : orderedThreads.length > 0 ? (
                  <span className="rail-badge">{orderedThreads.length}</span>
                ) : null}
              </div>
              {visibleThreads.length === 0 ? (
                <p className="rail-empty-threads">Press N to capture an idea</p>
              ) : (
                <ul className="rail-threads" data-rail-threads="">
                  {visibleThreads.map((thread) => {
                    const href = `/board/cards/${encodeURIComponent(thread.id)}?project=${encodeURIComponent(project)}`;
                    const isSelected = (active === "board" || active === "home") && activeCardId === thread.id;
                    const tone = threadDotTone(thread);
                    return (
                      <li key={thread.id}>
                        <a
                          href={href}
                          className={isSelected ? "rail-thread rail-thread-active" : "rail-thread"}
                          data-rail-thread={thread.id}
                          data-thread-tone={tone}
                          title={`${thread.title}${thread.agent ? ` · ${thread.agent}` : ""}`}
                          onClick={(event) => {
                            if (
                              event.metaKey ||
                              event.ctrlKey ||
                              event.shiftKey ||
                              event.altKey ||
                              event.button !== 0
                            ) {
                              return;
                            }
                            if (active === "board" || active === "home") {
                              event.preventDefault();
                              window.dispatchEvent(
                                new CustomEvent("jarvis-select-card", { detail: { cardId: thread.id } }),
                              );
                            } else if (active === "code") {
                              event.preventDefault();
                              window.dispatchEvent(
                                new CustomEvent("jarvis-code-select-card", { detail: { cardId: thread.id } }),
                              );
                            }
                          }}
                        >
                          <span className={`thread-dot thread-dot-${tone}`} aria-hidden="true" />
                          <span className="rail-thread-title">{thread.title}</span>
                          {thread.agent ? <span className="rail-thread-agent">{thread.agent}</span> : null}
                        </a>
                      </li>
                    );
                  })}
                </ul>
              )}
            </>
          ) : null}

          <button
            type="button"
            className="rail-more-btn"
            data-rail-more=""
            aria-expanded={moreOpen}
            aria-controls="rail-more-list"
            onClick={() => {
              setMoreOpen((current) => {
                writeMoreOpen(!current);
                return !current;
              });
            }}
          >
            <span className="rail-item-main">
              <svg
                className="rail-icon rail-more-chevron"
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
                <path d="m6 4 4 4-4 4" />
              </svg>
              <span className="rail-item-label">More</span>
            </span>
            {activeInMore && !moreOpen ? <span className="rail-badge">1 open</span> : null}
          </button>
          <div id="rail-more-list" className="rail-more-list" data-rail-more-list="" hidden={!moreOpen}>
            <p className="rail-label">Workspace</p>
            <ModeList modes={MORE_WORKSPACE} active={active} project={project} />
            <p className="rail-label">Intelligence</p>
            <ModeList modes={intelligenceItems} active={active} project={project} />
            <p className="rail-label">Platform</p>
            <ModeList modes={PLATFORM} active={active} project={project} />
          </div>
        </div>
      </nav>
      <div className="workspace">
        {link ? <ConnectedOfflineBanner /> : null}
        {children}
      </div>
    </div>
  );
}
