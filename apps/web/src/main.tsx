import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { installDaemonBridge } from "./daemon";
import { ErrorBoundary } from "./ErrorBoundary";
import { applyAstrocortexTheme } from "./theme/astrocortex";
import { readStoredAppearance } from "./theme/preference";
import { applyThemeChoice, bootTheme } from "./theme/toggle";
import "./styles.css";

applyAstrocortexTheme("dark");
// PR toggle storage (`jarvis.theme`) paints first, including terminal attrs.
// A stored light appearance from preference.ts wins if both keys disagree.
bootTheme();
if (readStoredAppearance() === "light") {
  applyAstrocortexTheme("light");
  applyThemeChoice("light", false);
}
installDaemonBridge(import.meta.env.VITE_JARVISD_URL);

const root = document.getElementById("root");
if (!root) throw new Error("Missing #root");

createRoot(root).render(
  <StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </StrictMode>,
);
