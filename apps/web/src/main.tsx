import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { installDaemonBridge } from "./daemon";
import { ErrorBoundary } from "./ErrorBoundary";
import { applyAstrocortexTheme } from "./theme/astrocortex";
import "./styles.css";

applyAstrocortexTheme("dark");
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
