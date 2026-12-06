import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { installDaemonBridge } from "./daemon";
import { ErrorBoundary } from "./ErrorBoundary";
import { applyAstrocortexTheme } from "./theme/astrocortex";
import { readStoredAppearance } from "./theme/preference";
import "./styles.css";

applyAstrocortexTheme("dark");
if (readStoredAppearance() === "light") {
  applyAstrocortexTheme("light");
}
markDesktopShell();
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

/** The Tauri shell, or `?shell=desktop`, opts into the Mac window chrome. */
function markDesktopShell() {
  const params = new URLSearchParams(window.location.search);
  const tauri = "__TAURI_INTERNALS__" in window;
  if (
    params.get("shell") === "desktop" ||
    tauri ||
    document.documentElement.dataset.shell === "desktop"
  ) {
    document.documentElement.dataset.shell = "desktop";
  }
}
