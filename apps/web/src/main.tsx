import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { applyAstrocortexTheme } from "./theme/astrocortex";
import "./styles.css";

applyAstrocortexTheme("dark");
installDaemonBridge();

const root = document.getElementById("root");
if (!root) throw new Error("Missing #root");

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

declare global {
  interface Window {
    __JARVIS_DAEMON__?: string;
  }
}

/** Desktop shell sets `__JARVIS_DAEMON__` so the bundled client can reach jarvisd. */
function installDaemonBridge() {
  const fromQuery = new URLSearchParams(window.location.search).get("daemon");
  const daemon = (fromQuery || window.__JARVIS_DAEMON__ || "").replace(/\/$/, "");
  if (!daemon) return;
  const wsBase = daemon.replace(/^http/i, "ws");
  const origFetch = window.fetch.bind(window);
  window.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
    if (typeof input === "string" && input.startsWith("/v1")) {
      return origFetch(daemon + input, init);
    }
    return origFetch(input, init);
  };
  const NativeWebSocket = window.WebSocket;
  const bridged = function BridgedWebSocket(
    this: WebSocket,
    url: string | URL,
    protocols?: string | string[],
  ) {
    const text = String(url);
    let next = text;
    if (text.startsWith("/v1")) {
      next = wsBase + text;
    } else {
      try {
        const parsed = new URL(text, window.location.href);
        if (parsed.pathname.startsWith("/v1")) {
          next = wsBase + parsed.pathname + parsed.search;
        }
      } catch {
        next = text;
      }
    }
    if (protocols === undefined) return new NativeWebSocket(next);
    return new NativeWebSocket(next, protocols);
  };
  bridged.prototype = NativeWebSocket.prototype;
  window.WebSocket = bridged as unknown as typeof WebSocket;
}
