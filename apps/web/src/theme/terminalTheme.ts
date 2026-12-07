import type { ITheme, Terminal } from "@xterm/xterm";

function token(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

export function readTerminalTheme(): ITheme {
  return {
    background: token("--bg") || undefined,
    foreground: token("--ink") || undefined,
    cursor: token("--accent") || undefined,
    cursorAccent: token("--bg") || undefined,
    selectionBackground: token("--line") || undefined,
    green: token("--pass") || undefined,
    red: token("--fail") || undefined,
    yellow: token("--wait") || undefined,
    blue: token("--accent") || undefined,
    cyan: token("--accent-hot") || undefined,
  };
}

/** Sync an xterm instance with the live AstroCortex dark/light CSS variables. */
export function attachTerminalTheme(term: Terminal): () => void {
  const apply = () => {
    term.options.theme = readTerminalTheme();
  };
  apply();
  const observer = new MutationObserver(apply);
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "style"],
  });
  return () => observer.disconnect();
}
