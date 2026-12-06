export type EditorId = "codemirror" | "monaco";

export type BenchConfig = {
  editor: EditorId;
  setup: string;
  language: string;
  theme: string;
  fontSizePx: number;
  cursor: "end";
};

export type JarvisBench = {
  ready: boolean;
  error?: string;
  editor: EditorId;
  config: BenchConfig;
  latenciesMs: number[];
  eventTimingMs: number[];
  getLineCount: () => number;
  getDocLength: () => number;
  getValue: () => string;
};

declare global {
  interface Window {
    __jarvisBench?: JarvisBench;
    __jarvisEventTimingError?: string;
  }
}

let installed = false;
let keyStart: number | null = null;
let recordedForKey = false;

function onKeyDown(event: KeyboardEvent): void {
  if (event.key.length !== 1 || event.metaKey || event.ctrlKey || event.altKey) return;
  keyStart = performance.now();
  recordedForKey = false;
}

function installKeystrokeProbe(): void {
  if (installed) return;
  installed = true;
  document.addEventListener("keydown", onKeyDown, true);
  try {
    const observer = new PerformanceObserver((list) => {
      const bench = window.__jarvisBench;
      if (!bench) return;
      for (const entry of list.getEntries()) {
        if (entry.entryType === "event" && entry.name === "keydown") {
          bench.eventTimingMs.push(entry.duration);
        }
      }
    });
    observer.observe({ type: "event", durationThreshold: 0 } as PerformanceObserverInit);
  } catch (error) {
    window.__jarvisEventTimingError = error instanceof Error ? error.message : String(error);
  }
}

export function noteDocumentChanged(): void {
  if (keyStart === null || recordedForKey) return;
  recordedForKey = true;
  const start = keyStart;
  requestAnimationFrame(() => {
    const channel = new MessageChannel();
    channel.port1.onmessage = () => {
      const bench = window.__jarvisBench;
      if (!bench) return;
      bench.latenciesMs.push(performance.now() - start);
    };
    channel.port2.postMessage(null);
  });
}

export function publishBench(
  config: BenchConfig,
  api: Pick<JarvisBench, "getLineCount" | "getDocLength" | "getValue">,
): void {
  installKeystrokeProbe();
  window.__jarvisBench = {
    ready: false,
    editor: config.editor,
    config,
    latenciesMs: [],
    eventTimingMs: [],
    getLineCount: api.getLineCount,
    getDocLength: api.getDocLength,
    getValue: api.getValue,
  };
}

export function markReady(): void {
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      const bench = window.__jarvisBench;
      if (!bench || bench.error) return;
      bench.ready = true;
    });
  });
}

export function publishFailure(config: BenchConfig, error: unknown): void {
  installKeystrokeProbe();
  const message = error instanceof Error ? error.message : String(error);
  window.__jarvisBench = {
    ready: false,
    error: message,
    editor: config.editor,
    config,
    latenciesMs: [],
    eventTimingMs: [],
    getLineCount: () => 0,
    getDocLength: () => 0,
    getValue: () => "",
  };
}
