import type { ReactNode } from "react";
import { ConnectedOfflineBanner } from "../link/OfflineBanner";
import { formatShortcut } from "../palette/catalog";
import { ThemeSwitch } from "../theme/ThemeSwitch";

interface NavItem {
  id: string;
  href: string;
  label: string;
  shortcut?: string;
  icon: IconName;
  controlEntry?: boolean;
}

type IconName =
  | "board"
  | "code"
  | "factory"
  | "terminal"
  | "roster"
  | "studio"
  | "lessons"
  | "universe"
  | "brain"
  | "registry"
  | "audit"
  | "settings"
  | "crash"
  | "benchmark";

const WORKSPACE: readonly NavItem[] = [
  { id: "board", href: "/board", label: "Board", shortcut: "Mod+2", icon: "board" },
  { id: "codemirror", href: "/codemirror", label: "Code", shortcut: "Mod+1", icon: "code" },
  { id: "factory", href: "/factory", label: "Factory", shortcut: "Mod+3", icon: "factory" },
  {
    id: "control-room",
    href: "/control-room",
    label: "Control Room",
    shortcut: "Mod+4",
    icon: "terminal",
    controlEntry: true,
  },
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

const PROJECT_ROUTES = new Set([
  "board",
  "factory",
  "studio",
  "lessons",
  "settings",
  "crash-bundle",
]);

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
      {name === "board" ? (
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
          (mode.id === "codemirror" && active === "monaco") ||
          (mode.id === "control-room" && active === "control") ||
          (mode.id === "universe" && active === "brain");
        return (
          <li key={mode.id}>
            <a
              href={href}
              aria-current={isCurrent ? "page" : undefined}
              data-control-room-entry={mode.controlEntry ? "" : undefined}
            >
              <span className="rail-item-main">
                <NavIcon name={mode.icon} />
                <span>{mode.label}</span>
              </span>
              {mode.shortcut ? <kbd className="rail-kbd">{formatShortcut(mode.shortcut)}</kbd> : null}
            </a>
          </li>
        );
      })}
    </ul>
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

  return (
    <div className="app-shell" data-app-shell="">
      <nav className="rail" data-rail="" aria-label="Workspace">
        <div className="rail-brand">
          <a href="/" className="rail-brand-link" aria-label="Jarvis IDE Home">
            <span className="mark" aria-hidden="true" />
            <span className="rail-brand-title">Jarvis</span>
            <span className="rail-brand-tag">IDE</span>
          </a>
          <ThemeSwitch />
        </div>
        <div className="rail-context">
          <p className="rail-label">Project</p>
          <p className="rail-project" data-project={project}>
            <span className="rail-project-dot" aria-hidden="true" />
            <span>{project}</span>
          </p>
          <button
            type="button"
            className="rail-command-btn"
            onClick={() => window.dispatchEvent(new CustomEvent("jarvis-open-palette"))}
          >
            <span>Command palette…</span>
            <kbd>{formatShortcut("Mod+K")}</kbd>
          </button>
        </div>
        <div className="rail-scroll">
          <p className="rail-label">Workspace</p>
          <ModeList modes={WORKSPACE} active={active} project={project} />
          <p className="rail-label">Intelligence</p>
          <ModeList modes={intelligenceItems} active={active} project={project} />
          <p className="rail-label">Platform</p>
          <ModeList modes={PLATFORM} active={active} project={project} />
        </div>
      </nav>
      <div className="workspace">
        {link ? <ConnectedOfflineBanner /> : null}
        {children}
      </div>
    </div>
  );
}
