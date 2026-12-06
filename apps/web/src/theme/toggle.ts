/**
 * Theme choice for the web client.
 *
 * Dark is the default. Light uses the same DESIGN_SYSTEM.md roles.
 * The painted choice is stored on this origin and announced so nested
 * surfaces (hover tokens, terminals) follow one switch.
 */

import { applyAstrocortexTheme, astrocortexColors, type AstrocortexAppearance } from "./astrocortex";

export const THEME_STORAGE_KEY = "jarvis.theme";
export const THEME_EVENT = "jarvis-theme";

export type ThemeChoice = AstrocortexAppearance;

export type TerminalPalette = {
  background: string;
  foreground: string;
  cursor: string;
  selectionBackground: string;
};

export function nextTheme(choice: ThemeChoice): ThemeChoice {
  return choice === "dark" ? "light" : "dark";
}

export function readStoredTheme(storage: { getItem(key: string): string | null } | null): ThemeChoice {
  const value = storage?.getItem(THEME_STORAGE_KEY);
  return value === "light" ? "light" : "dark";
}

export function currentAppearance(): ThemeChoice {
  if (typeof document === "undefined") return "dark";
  return document.documentElement.dataset.theme === "light" ? "light" : "dark";
}

/** xterm colors from the design-system table. Light foreground is ink. */
export function terminalPalette(choice: ThemeChoice): TerminalPalette {
  const colors = astrocortexColors(choice);
  return {
    background: colors.bg,
    foreground: colors.ink,
    cursor: colors.accent,
    selectionBackground: colors.line,
  };
}

function safeStorage(): Storage | null {
  try {
    if (typeof localStorage === "undefined") return null;
    return localStorage;
  } catch {
    return null;
  }
}

export function applyThemeChoice(choice: ThemeChoice, persist: boolean): void {
  applyAstrocortexTheme(choice);
  if (typeof document !== "undefined") {
    const palette = terminalPalette(choice);
    const root = document.documentElement;
    root.dataset.terminalBg = palette.background;
    root.dataset.terminalFg = palette.foreground;
    root.dataset.terminalCursor = palette.cursor;
    root.dataset.terminalSelection = palette.selectionBackground;
  }
  if (persist) {
    try {
      safeStorage()?.setItem(THEME_STORAGE_KEY, choice);
    } catch {
      // Private mode leaves the painted theme in place for this view.
    }
  }
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(THEME_EVENT, { detail: choice }));
  }
}

/** Apply the stored choice. Missing storage stays on the dark default. */
export function bootTheme(): ThemeChoice {
  const choice = readStoredTheme(safeStorage());
  applyThemeChoice(choice, false);
  return choice;
}
