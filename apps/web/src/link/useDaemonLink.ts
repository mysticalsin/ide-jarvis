import { useCallback, useEffect, useRef, useState } from "react";
import { initialLink, probeHealth, reduceLink, type LinkEvent, type LinkState } from "./daemonLink";

export interface DaemonLink {
  state: LinkState;
  epoch: number;
  reconnect: () => void;
  noteStreamOpen: () => void;
  noteStreamClosed: () => void;
}

function apply(current: LinkState, event: LinkEvent): LinkState {
  const next = reduceLink(current, event);
  if (
    next.phase === current.phase &&
    next.reason === current.reason &&
    next.epoch === current.epoch &&
    next.probing === current.probing &&
    next.stream === current.stream &&
    next.health === current.health
  ) {
    return current;
  }
  return next;
}

export function useDaemonLink(): DaemonLink {
  const [state, setState] = useState<LinkState>(initialLink);
  const stateRef = useRef(state);
  stateRef.current = state;
  const gen = useRef(0);
  const probingRef = useRef(false);

  const runProbe = useCallback(async (kind: "poll" | "reconnect") => {
    if (probingRef.current) return;
    probingRef.current = true;
    const mine = ++gen.current;
    const quiet = kind === "poll" && stateRef.current.phase === "online";
    if (!quiet) {
      setState((current) => apply(current, kind === "reconnect" ? { type: "reconnect" } : { type: "probe_started" }));
    }
    const result = await probeHealth();
    if (mine !== gen.current) return;
    probingRef.current = false;
    if (quiet && result.ok) return;
    setState((current) =>
      apply(current, result.ok ? { type: "health_ok" } : { type: "health_failed", reason: result.reason }),
    );
  }, []);

  const reconnect = useCallback(() => {
    void runProbe("reconnect");
  }, [runProbe]);

  const noteStreamOpen = useCallback(() => {
    setState((current) => apply(current, { type: "stream_open" }));
  }, []);

  const noteStreamClosed = useCallback(() => {
    setState((current) => apply(current, { type: "stream_closed" }));
  }, []);

  useEffect(() => {
    void runProbe("poll");
    const timer = window.setInterval(() => {
      const phase = stateRef.current.phase;
      if (phase === "offline" || phase === "reconnecting") return;
      void runProbe("poll");
    }, 2000);
    return () => {
      window.clearInterval(timer);
      gen.current += 1;
      probingRef.current = false;
    };
  }, [runProbe]);

  return { state, epoch: state.epoch, reconnect, noteStreamOpen, noteStreamClosed };
}
