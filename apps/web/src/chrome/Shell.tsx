import type { ReactNode } from "react";
import { ThemeSwitch } from "../theme/ThemeSwitch";

const MODES = [
  { id: "home", href: "/", label: "Benchmark" },
  { id: "board", href: "/board", label: "Board" },
  { id: "factory", href: "/factory", label: "Factory" },
  { id: "registry", href: "/registry", label: "Runtime registry" },
  { id: "codemirror", href: "/codemirror", label: "CodeMirror 6" },
  { id: "monaco", href: "/monaco", label: "Monaco" },
] as const;

export function AppShell({
  active,
  project,
  children,
}: {
  active: string;
  project: string;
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
        <p className="rail-label">Modes</p>
        <ul className="rail-nav">
          {MODES.map((mode) => {
            const href =
              mode.id === "factory" ? `/factory?project=${encodeURIComponent(project)}` : mode.href;
            return (
              <li key={mode.id}>
                <a href={href} aria-current={active === mode.id ? "page" : undefined}>
                  {mode.label}
                </a>
              </li>
            );
          })}
        </ul>
      </nav>
      <div className="workspace">{children}</div>
    </div>
  );
}
