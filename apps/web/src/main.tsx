import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { installDaemonBridge } from "./daemon";
import { ErrorBoundary } from "./ErrorBoundary";
import { I18nProvider } from "./i18n/I18n";
import { applyAstrocortexTheme } from "./theme/astrocortex";
import { readStoredAppearance } from "./theme/preference";
import "./styles.css";

applyAstrocortexTheme("dark");
if (readStoredAppearance() === "light") {
  applyAstrocortexTheme("light");
}
installDaemonBridge(import.meta.env.VITE_JARVISD_URL);

const root = document.getElementById("root");
if (!root) throw new Error("Missing #root");

createRoot(root).render(
  <StrictMode>
    <I18nProvider>
      <ErrorBoundary>
        <App />
      </ErrorBoundary>
    </I18nProvider>
  </StrictMode>,
);
