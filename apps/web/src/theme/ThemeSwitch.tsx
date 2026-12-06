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
      onClick={toggle}
    >
      {appearance === "light" ? "Light" : "Dark"}
    </button>
  );
}
