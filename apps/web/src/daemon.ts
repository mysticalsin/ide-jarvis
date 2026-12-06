export type DaemonSource = "query" | "desktop" | "env" | "same-origin";

export interface DaemonTarget {
  /** Absolute jarvisd base with no trailing slash, or empty for same-origin `/v1`. */
  base: string;
  source: DaemonSource;
}

declare global {
  interface Window {
    __JARVIS_DAEMON__?: string;
  }
}

/**
 * Resolve where the client sends `/v1`.
 * Query `daemon` wins, then the desktop shell's `window.__JARVIS_DAEMON__`,
 * then `VITE_JARVISD_URL` baked at build time. Anything else stays on this origin.
 */
export function resolveDaemonTarget(
  search: string,
  desktop: string | undefined,
  envUrl: string | undefined,
): DaemonTarget {
  const params = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
  const candidates: Array<[DaemonSource, string | null]> = [
    ["query", params.get("daemon")],
    ["desktop", desktop ?? null],
    ["env", envUrl ?? null],
  ];
  for (const [source, raw] of candidates) {
    const base = normalizeDaemonBase(raw);
    if (base) return { base, source };
  }
  return { base: "", source: "same-origin" };
}

export function daemonWebSocketBase(base: string): string {
  return base.replace(/^http/i, "ws");
}

export function installDaemonBridge(envUrl: string | undefined): void {
  const target = resolveDaemonTarget(window.location.search, window.__JARVIS_DAEMON__, envUrl);
  document.documentElement.dataset.jarvisdSource = target.source;
  if (target.base) document.documentElement.dataset.jarvisd = target.base;
  else delete document.documentElement.dataset.jarvisd;
  if (!target.base) return;

  const daemon = target.base;
  const wsBase = daemonWebSocketBase(daemon);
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

function normalizeDaemonBase(raw: string | null): string | null {
  if (raw == null) return null;
  const trimmed = raw.trim().replace(/\/$/, "");
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
    return trimmed;
  } catch {
    return null;
  }
}
