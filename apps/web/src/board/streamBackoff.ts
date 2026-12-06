/** Reconnect schedule for the board event stream. Delays are deterministic so a drop recovers on a known cadence. */

export const STREAM_BACKOFF_INITIAL_MS = 250;
export const STREAM_BACKOFF_MAX_MS = 8_000;

export type StreamPhase = "connecting" | "open" | "reconnecting";

export interface StreamAttempt {
  attempt: number;
  backoffMs: number | null;
}

export interface EventSocket {
  close(): void;
  onopen: ((event?: unknown) => void) | null;
  onclose: ((event?: unknown) => void) | null;
  onerror: ((event?: unknown) => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
}

export interface StreamClock {
  set(delayMs: number, fn: () => void): unknown;
  clear(handle: unknown): void;
}

export interface EventStreamOptions {
  url: string;
  connect?: (url: string) => EventSocket;
  clock?: StreamClock;
  onPhase?: (phase: StreamPhase, detail: StreamAttempt) => void;
  /** Fired on every successful open, including the first and each reconnect. */
  onOpen?: () => void;
  onMessage?: (data: string) => void;
}

const defaultClock: StreamClock = {
  set(delayMs, fn) {
    return setTimeout(fn, delayMs);
  },
  clear(handle) {
    clearTimeout(handle as ReturnType<typeof setTimeout>);
  },
};

/**
 * Delay before the next dial. `failures` is how many unexpected drops have happened since the last open, starting at 1.
 * The sequence is 250, 500, 1000, 2000, 4000, then 8000ms.
 */
export function reconnectDelayMs(failures: number): number {
  if (!Number.isInteger(failures) || failures < 1) {
    throw new Error("reconnect failures start at 1");
  }
  let delay = STREAM_BACKOFF_INITIAL_MS;
  for (let step = 1; step < failures; step += 1) {
    if (delay >= STREAM_BACKOFF_MAX_MS) return STREAM_BACKOFF_MAX_MS;
    delay *= 2;
  }
  return Math.min(delay, STREAM_BACKOFF_MAX_MS);
}

function browserSocket(url: string): EventSocket {
  return new WebSocket(url) as unknown as EventSocket;
}

/** Open the board event stream and dial again after an unexpected close. The returned function stops the session. */
export function connectEventStream(options: EventStreamOptions): () => void {
  const connect = options.connect ?? browserSocket;
  const clock = options.clock ?? defaultClock;
  let stopped = false;
  let failures = 0;
  let timer: unknown = null;
  let socket: EventSocket | null = null;

  const report = (phase: StreamPhase, detail: StreamAttempt) => {
    options.onPhase?.(phase, detail);
  };

  const clearTimer = () => {
    if (timer != null) {
      clock.clear(timer);
      timer = null;
    }
  };

  const schedule = () => {
    if (stopped) return;
    const delay = reconnectDelayMs(failures);
    report("reconnecting", { attempt: failures, backoffMs: delay });
    timer = clock.set(delay, () => {
      timer = null;
      dial();
    });
  };

  const dial = () => {
    if (stopped) return;
    let current: EventSocket;
    try {
      current = connect(options.url);
    } catch {
      failures += 1;
      schedule();
      return;
    }
    socket = current;
    let settled = false;
    const drop = () => {
      if (stopped || socket !== current || settled) return;
      settled = true;
      failures += 1;
      schedule();
    };
    current.onopen = () => {
      if (stopped || socket !== current) return;
      failures = 0;
      report("open", { attempt: 0, backoffMs: null });
      options.onOpen?.();
    };
    current.onmessage = (event) => {
      if (stopped || socket !== current) return;
      const data = event.data;
      options.onMessage?.(typeof data === "string" ? data : "");
    };
    current.onerror = () => {
      if (stopped || socket !== current || settled) return;
      try {
        current.close();
      } catch {
        // The socket is already unusable. The drop below still schedules a retry.
      }
      drop();
    };
    current.onclose = () => {
      drop();
    };
  };

  report("connecting", { attempt: 0, backoffMs: null });
  dial();

  return () => {
    stopped = true;
    clearTimer();
    const current = socket;
    socket = null;
    try {
      current?.close();
    } catch {
      // Closing a dead socket is the end of the session.
    }
  };
}
