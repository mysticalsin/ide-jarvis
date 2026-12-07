import type { ReactNode } from "react";
import { ConnectedOfflineBanner } from "../link/OfflineBanner";
import { ThemeSwitch } from "../theme/ThemeSwitch";
import { MockBadge } from "./MockBadge";

const WORK = [
  { id: "board", href: "/board", label: "Board" },
  { id: "control", href: "/control", label: "Control Room" },
  { id: "factory", href: "/factory", label: "Factory" },
  { id: "registry", href: "/registry", label: "Runtime registry" },
  { id: "lessons", href: "/lessons", label: "Lessons" },
  { id: "audit", href: "/audit", label: "RBAC audit" },
  { id: "settings", href: "/settings", label: "Project settings" },
] as const;

const EDITORS = [
  { id: "home", href: "/", label: "Benchmark" },
  { id: "roster", href: "/roster", label: "Agent roster" },
  { id: "codemirror", href: "/codemirror", label: "CodeMirror 6" },
  { id: "monaco", href: "/monaco", label: "Monaco" },
  { id: "crash-bundle", href: "/crash-bundle", label: "Crash report" },
] as const;

function modeHref(id: string, href: string, project: string): string {
  if (id === "board" || id === "control" || id === "factory" || id === "lessons" || id === "settings" || id === "crash-bundle") {
    return `${href}?project=${encodeURIComponent(project)}`;
  }
  return href;
}

function ModeList({
  modes,
  active,
  project,
}: {
  modes: ReadonlyArray<{ id: string; href: string; label: string }>;
  active: string;
  project: string;
}) {
  return (
    <ul className="rail-nav">
      {modes.map((mode) => {
        const href = modeHref(mode.id, mode.href, project);
        return (
          <li key={mode.id}>
            <a
              href={href}
              aria-current={active === mode.id ? "page" : undefined}
              data-control-room-entry={mode.id === "control" ? "" : undefined}
            >
              <span>{mode.label}</span>
              {mode.id === "control" ? <MockBadge /> : null}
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
  children,
}: {
  active: string;
  project: string;
  link?: boolean;
  children: ReactNode;
}) {
  return (
    <div className="app-shell" data-app-shell="">
      <nav className="rail" data-rail="" aria-label="Workspace">
        <div className="rail-brand">
          <span className="mark" aria-hidden="true" />
          <span>Jarvis</span>
          <ThemeSwitch />
        </div>
        <p className="rail-label">Project</p>
        <p className="rail-project" data-project={project}>
          {project}
        </p>
        <p className="rail-label">Work</p>
        <ModeList modes={WORK} active={active} project={project} />
        <p className="rail-label">Editors</p>
        <ModeList modes={EDITORS} active={active} project={project} />
      </nav>
      <div className="workspace">
        {link ? <ConnectedOfflineBanner /> : null}
        {children}
      </div>
    </div>
  );
}
