import type { Terminal } from "@xterm/xterm";
import { THEME_EVENT, currentAppearance, terminalPalette } from "./toggle";

/** Repaint an xterm when the chrome theme changes. */
export function bindTerminalTheme(term: Terminal): () => void {
  const paint = () => {
    term.options.theme = terminalPalette(currentAppearance());
  };
  paint();
  window.addEventListener(THEME_EVENT, paint);
  return () => window.removeEventListener(THEME_EVENT, paint);
}
