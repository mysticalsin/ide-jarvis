import type { ReactNode } from "react";
import { applyLocale, type Locale, type MessageKey } from "../i18n/locale";
import { LocaleSwitch, useI18n } from "../i18n/I18n";
import { ThemeSwitch } from "../theme/ThemeSwitch";
import { MockBadge } from "./MockBadge";

const WORK = [
  { id: "board", href: "/board", label: "mode.board" },
  { id: "control", href: "/control", label: "mode.control" },
  { id: "factory", href: "/factory", label: "mode.factory" },
  { id: "registry", href: "/registry", label: "mode.registry" },
  { id: "lessons", href: "/lessons", label: "mode.lessons" },
  { id: "audit", href: "/audit", label: "mode.audit" },
  { id: "settings", href: "/settings", label: "mode.settings" },
] as const satisfies ReadonlyArray<{ id: string; href: string; label: MessageKey }>;

const EDITORS = [
  { id: "home", href: "/", label: "mode.benchmark" },
  { id: "codemirror", href: "/codemirror", label: "mode.codemirror" },
  { id: "monaco", href: "/monaco", label: "mode.monaco" },
] as const satisfies ReadonlyArray<{ id: string; href: string; label: MessageKey }>;

function modeHref(id: string, href: string, project: string, locale: Locale): string {
  const withProject =
    id === "board" || id === "control" || id === "factory" || id === "lessons" || id === "settings"
      ? `${href}?project=${encodeURIComponent(project)}`
      : href;
  return applyLocale(withProject, locale);
}

function ModeList({
  modes,
  active,
  project,
  locale,
  labelFor,
}: {
  modes: ReadonlyArray<{ id: string; href: string; label: MessageKey }>;
  active: string;
  project: string;
  locale: Locale;
  labelFor: (key: MessageKey) => string;
}) {
  return (
    <ul className="rail-nav">
      {modes.map((mode) => {
        const href = modeHref(mode.id, mode.href, project, locale);
        return (
          <li key={mode.id}>
            <a
              href={href}
              aria-current={active === mode.id ? "page" : undefined}
              data-control-room-entry={mode.id === "control" ? "" : undefined}
            >
              <span>{labelFor(mode.label)}</span>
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
  children,
}: {
  active: string;
  project: string;
  children: ReactNode;
}) {
  const { locale, t } = useI18n();
  return (
    <div className="app-shell" data-app-shell="">
      <nav className="rail" data-rail="" aria-label={t("shell.workspace")}>
        <div className="rail-brand">
          <span className="mark" aria-hidden="true" />
          <span>{t("shell.brand")}</span>
          <ThemeSwitch />
        </div>
        <p className="rail-label">{t("shell.project")}</p>
        <p className="rail-project" data-project={project}>
          {project}
        </p>
        <p className="rail-label">{t("shell.work")}</p>
        <ModeList modes={WORK} active={active} project={project} locale={locale} labelFor={t} />
        <p className="rail-label">{t("shell.editors")}</p>
        <ModeList modes={EDITORS} active={active} project={project} locale={locale} labelFor={t} />
        <LocaleSwitch />
      </nav>
      <div className="workspace">{children}</div>
    </div>
  );
}
