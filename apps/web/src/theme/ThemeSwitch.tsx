import { useState } from "react";
import { applyAstrocortexTheme, type AstrocortexAppearance } from "./astrocortex";
import { readStoredAppearance, writeStoredAppearance } from "./preference";

/**
 * Light/dark control. It only calls `applyAstrocortexTheme`, which paints the
 * existing AstroCortex role map. It does not introduce another palette.
 */
export function ThemeSwitch() {
  const [appearance, setAppearance] = useState<AstrocortexAppearance>(() => readStoredAppearance());

  function toggle() {
    const next: AstrocortexAppearance = appearance === "light" ? "dark" : "light";
    applyAstrocortexTheme(next);
    writeStoredAppearance(next);
    setAppearance(next);
  }

  const label = appearance === "light" ? "Theme light. Switch to dark." : "Theme dark. Switch to light.";

  return (
    <button
      type="button"
      className="theme-switch"
      data-theme-switch=""
      data-appearance={appearance}
      aria-pressed={appearance === "light"}
      aria-label={label}
      title={label}
      onClick={toggle}
    >
      {appearance === "light" ? (
        <svg
          viewBox="0 0 16 16"
          width="14"
          height="14"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.45"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <circle cx="8" cy="8" r="3" />
          <path d="M8 1.8v1.4M8 12.8v1.4M1.8 8h1.4M12.8 8h1.4M3.6 3.6l1 1M11.4 11.4l1 1M12.4 3.6l-1 1M4.6 11.4l-1 1" />
        </svg>
      ) : (
        <svg
          viewBox="0 0 16 16"
          width="14"
          height="14"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.45"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M13.2 9.8A5.4 5.4 0 0 1 6.2 2.8a5.4 5.4 0 1 0 7 7Z" />
        </svg>
      )}
      <span className="sr-only">{appearance === "light" ? "Light" : "Dark"}</span>
    </button>
  );
}
