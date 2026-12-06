import { useCallback, useEffect, useRef, useState } from "react";

export type EventStreamState = "connecting" | "open" | "closed";

/** `null` while the socket is up or still opening for the first time. */
export type DaemonBannerState = "offline" | "reconnecting" | null;

interface UseEventStreamOptions {
  streamBase: string | null;
  onOpen?: () => void;
  onMessage?: (data: string) => void;
}

/**
 * Subscribe to `GET /v1/events/stream`. A drop after the socket had opened,
 * or a failed open, surfaces as an offline banner. `reconnect` opens a new
 * socket; unmount closes do not count as a daemon drop.
 */
export function useEventStream({ streamBase, onOpen, onMessage }: UseEventStreamOptions): {
  stream: EventStreamState;
  banner: DaemonBannerState;
  failedAttempt: boolean;
  reconnect: () => void;
} {
  const [stream, setStream] = useState<EventStreamState>("connecting");
  const [banner, setBanner] = useState<DaemonBannerState>(null);
  const [failedAttempt, setFailedAttempt] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const onOpenRef = useRef(onOpen);
  const onMessageRef = useRef(onMessage);
  onOpenRef.current = onOpen;
  onMessageRef.current = onMessage;

  useEffect(() => {
    let alive = true;
    let socket: WebSocket | null = null;
    const isReconnect = attempt > 0;
    setStream("connecting");
    const markOffline = () => {
      setStream("closed");
      setBanner("offline");
      if (isReconnect) setFailedAttempt(true);
    };
    const timer = window.setTimeout(() => {
      if (!alive) return;
      try {
        socket = new WebSocket(eventStreamUrl(streamBase));
      } catch {
        markOffline();
        return;
      }
      socket.onopen = () => {
        if (!alive) return;
        setStream("open");
        setBanner(null);
        setFailedAttempt(false);
        onOpenRef.current?.();
      };
      socket.onclose = () => {
        if (!alive) return;
        markOffline();
      };
      socket.onmessage = (message) => {
        if (!alive) return;
        const text = typeof message.data === "string" ? message.data : "";
        onMessageRef.current?.(text);
      };
    }, 0);
    return () => {
      alive = false;
      window.clearTimeout(timer);
      socket?.close();
    };
  }, [streamBase, attempt]);

  const reconnect = useCallback(() => {
    setFailedAttempt(false);
    setBanner("reconnecting");
    setStream("connecting");
    setAttempt((current) => current + 1);
  }, []);

  return { stream, banner, failedAttempt, reconnect };
}

export function eventStreamUrl(streamBase: string | null): string {
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  if (streamBase) return `${streamBase.replace(/\/$/, "")}/v1/events/stream`;
  return `${protocol}//${window.location.host}/v1/events/stream`;
}
