import * as monaco from "monaco-editor/editor/editor.api";
import editorWorker from "monaco-editor/editor/editor.worker?worker";
import { useEffect, useRef, useState } from "react";
import { benchmarkDocument } from "../document";
import { markReady, noteDocumentChanged, publishBench, publishFailure } from "../measure";
import type { BenchConfig } from "../measure";

const config: BenchConfig = {
  editor: "monaco",
  setup: "monaco.editor.create defaults plus the options below",
  language: "plaintext",
  theme: "vs-dark",
  fontSizePx: 14,
  cursor: "end",
};

type Props = {
  lineCount: number;
};

function installEnvironment(): void {
  globalThis.MonacoEnvironment = {
    getWorker(_workerId: string, _label: string) {
      return new editorWorker();
    },
  };
}

export function MonacoPane({ lineCount }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const [status, setStatus] = useState("Opening the file…");
  const [phase, setPhase] = useState<"opening" | "ready" | "error">("opening");

  useEffect(() => {
    const parent = hostRef.current;
    if (parent === null) return undefined;
    let editor: monaco.editor.IStandaloneCodeEditor | undefined;
    let cancelled = false;

    const handle = window.setTimeout(() => {
      if (cancelled) return;
      try {
        if (parent.clientHeight < 100) {
          throw new Error(`editor host height is ${parent.clientHeight}px`);
        }
        installEnvironment();
        const doc = benchmarkDocument(lineCount);
        editor = monaco.editor.create(parent, {
          value: doc,
          language: "plaintext",
          theme: "vs-dark",
          fontSize: 14,
          fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace",
          scrollBeyondLastLine: false,
        });
        editor.layout();
        const instance = editor;
        const model = instance.getModel();
        if (model === null) throw new Error("Monaco model was not created");
        const lines = model.getLineCount();
        instance.setPosition({ lineNumber: lines, column: model.getLineMaxColumn(lines) });
        instance.revealLine(lines);
        instance.onDidChangeModelContent((event) => {
          if (cancelled || event.isFlush || event.isUndoing || event.isRedoing) return;
          const added = event.changes.reduce((sum, change) => sum + change.text.length - change.rangeLength, 0);
          if (added > 0) noteDocumentChanged();
        });
        instance.focus();
        publishBench(config, {
          getLineCount: () => instance.getModel()?.getLineCount() ?? 0,
          getDocLength: () => instance.getModel()?.getValueLength() ?? 0,
          getValue: () => instance.getModel()?.getValue() ?? "",
        });
        markReady();
        setStatus(`${lines.toLocaleString("en-US")} lines`);
        setPhase("ready");
        document.title = "Monaco benchmark";
      } catch (error) {
        publishFailure(config, error);
        setPhase("error");
        setStatus(error instanceof Error ? error.message : String(error));
      }
    }, 0);

    return () => {
      cancelled = true;
      window.clearTimeout(handle);
      editor?.dispose();
    };
  }, [lineCount]);

  return (
    <main className="shell" data-editor="monaco">
      <header className="topbar" data-topbar="">
        <h1>Monaco</h1>
        <p
          className={phase === "error" ? "status status-fail" : "status"}
          data-loading={status === "Opening the file…" ? "editor" : undefined}
          data-editor-status={phase}
          role={phase === "error" ? "alert" : undefined}
        >
          {status}
        </p>
      </header>
      <div ref={hostRef} className="editor-host" />
    </main>
  );
}
