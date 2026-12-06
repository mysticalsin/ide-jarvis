import { useEffect, useState } from "react";
import { THEME_EVENT, applyThemeChoice, currentAppearance, nextTheme, type ThemeChoice } from "./toggle";

export function ThemeToggle() {
  const [theme, setTheme] = useState<ThemeChoice>(() => currentAppearance());

  useEffect(() => {
    const onTheme = (event: Event) => {
      const detail = (event as CustomEvent<ThemeChoice>).detail;
      if (detail === "light" || detail === "dark") setTheme(detail);
    };
    window.addEventListener(THEME_EVENT, onTheme);
    return () => window.removeEventListener(THEME_EVENT, onTheme);
  }, []);

  const label = theme === "light" ? "Switch to dark theme" : "Switch to light theme";

  return (
    <button
      type="button"
      className="theme-toggle"
      data-theme-toggle=""
      data-appearance={theme}
      aria-label={label}
      onClick={() => applyThemeChoice(nextTheme(theme), true)}
    >
      {theme === "light" ? "Light" : "Dark"}
    </button>
  );
}
