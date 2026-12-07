/** Client link to jarvisd. Reconnect probes `GET /v1/health` and reopens the stream. It does not post events. */

export type LinkPhase = "checking" | "online" | "offline" | "reconnecting";
export type StreamPhase = "unknown" | "open" | "closed";
export type HealthPhase = "unknown" | "ok" | "down";

export interface LinkState {
  phase: LinkPhase;
  reason: string;
  epoch: number;
  probing: boolean;
  stream: StreamPhase;
  health: HealthPhase;
}

export type LinkEvent =
  | { type: "probe_started" }
  | { type: "health_ok" }
  | { type: "health_failed"; reason: string }
  | { type: "stream_open" }
  | { type: "stream_closed" }
  | { type: "reconnect" };

export type HealthProbe = { ok: true } | { ok: false; reason: string };

type FetchLike = (
  input: string,
  init?: { cache?: RequestCache; signal?: AbortSignal },
) => Promise<Response>;

export const OFFLINE_TITLE = "Offline mode";
export const EVENT_STREAM_CLOSED = "event stream closed";
export const LAST_BOARD_PROJECTION = "Last board projection";
export const NO_BOARD_PROJECTION = "No board projection yet";

export function initialLink(): LinkState {
  return {
    phase: "checking",
    reason: "",
    epoch: 0,
    probing: false,
    stream: "unknown",
    health: "unknown",
  };
}

export function reduceLink(state: LinkState, event: LinkEvent): LinkState {
  switch (event.type) {
    case "probe_started":
      if (state.probing) return state;
      if (state.phase === "offline") return { ...state, probing: true, phase: "reconnecting" };
      return { ...state, probing: true };
    case "reconnect":
      if (state.probing) return state;
      return {
        ...state,
        probing: true,
        phase: "reconnecting",
        epoch: state.epoch + 1,
        stream: "unknown",
      };
    case "health_ok": {
      const next: LinkState = { ...state, probing: false, health: "ok" };
      if (next.stream === "closed") return { ...next, phase: "offline", reason: EVENT_STREAM_CLOSED };
      return { ...next, phase: "online", reason: "" };
    }
    case "health_failed":
      return {
        ...state,
        probing: false,
        health: "down",
        phase: "offline",
        reason: event.reason,
      };
    case "stream_open":
      if (state.health === "ok" && state.phase !== "reconnecting") {
        return { ...state, stream: "open", phase: "online", reason: "" };
      }
      return { ...state, stream: "open" };
    case "stream_closed":
      if (state.health === "down" || state.phase === "checking" || state.phase === "reconnecting") {
        return { ...state, stream: "closed" };
      }
      return { ...state, stream: "closed", phase: "offline", reason: EVENT_STREAM_CLOSED };
    default: {
      const neverEvent: never = event;
      return neverEvent;
    }
  }
}

export function offlineBannerText(state: LinkState): { title: string; detail: string } | null {
  if (state.phase !== "offline" && state.phase !== "reconnecting") return null;
  return { title: OFFLINE_TITLE, detail: state.reason || "daemon unreachable" };
}

export function reconnectLabel(state: LinkState): string {
  return state.probing ? "Reconnecting…" : "Reconnect";
}

export async function probeHealth(fetchImpl: FetchLike = fetch): Promise<HealthProbe> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 2000);
  try {
    const response = await fetchImpl("/v1/health", { cache: "no-store", signal: controller.signal });
    if (!response.ok) return { ok: false, reason: `health ${response.status}` };
    let body: { status?: string; version?: string };
    try {
      body = (await response.json()) as { status?: string; version?: string };
    } catch {
      return { ok: false, reason: "health response was not ok" };
    }
    if (body.status !== "ok" || typeof body.version !== "string" || body.version.length === 0) {
      return { ok: false, reason: "health response was not ok" };
    }
    return { ok: true };
  } catch (err) {
    const name = err instanceof Error ? err.name : "";
    if (name === "AbortError" || name === "TimeoutError") return { ok: false, reason: "health timed out" };
    const message = err instanceof Error ? err.message : "";
    return { ok: false, reason: message || "health request failed" };
  } finally {
    clearTimeout(timer);
  }
}
