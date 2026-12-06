import { basicSetup } from "codemirror";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { useEffect, useRef, useState } from "react";
import { benchmarkDocument } from "../document";
import { markReady, noteDocumentChanged, publishBench, publishFailure } from "../measure";
import type { BenchConfig } from "../measure";

const config: BenchConfig = {
  editor: "codemirror",
  setup: "codemirror basicSetup",
  language: "none",
  theme: "dark",
  fontSizePx: 14,
  cursor: "end",
};

const benchmarkTheme = EditorView.theme(
  {
    "&": {
      height: "100%",
      backgroundColor: "#1e1e1e",
      color: "#d4d4d4",
      fontSize: "14px",
    },
    ".cm-content": {
      caretColor: "#d4d4d4",
      fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace",
    },
    ".cm-gutters": {
      backgroundColor: "#1e1e1e",
      color: "#858585",
      borderRight: "1px solid #2a2a2a",
    },
    ".cm-scroller": {
      lineHeight: "1.4",
    },
  },
  { dark: true },
);

type Props = {
  lineCount: number;
};

export function CodeMirrorPane({ lineCount }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const [status, setStatus] = useState("Opening the file…");
  const [phase, setPhase] = useState<"opening" | "ready" | "error">("opening");

  useEffect(() => {
    const parent = hostRef.current;
    if (parent === null) return undefined;
    let view: EditorView | undefined;
    let cancelled = false;

    const handle = window.setTimeout(() => {
      if (cancelled) return;
      try {
        if (parent.clientHeight < 100) {
          throw new Error(`editor host height is ${parent.clientHeight}px`);
        }
        const doc = benchmarkDocument(lineCount);
        const state = EditorState.create({
          doc,
          extensions: [
            basicSetup,
            benchmarkTheme,
            EditorView.updateListener.of((update) => {
              if (cancelled || !update.docChanged) return;
              const typed = update.transactions.some((transaction) => transaction.isUserEvent("input"));
              if (typed) noteDocumentChanged();
            }),
          ],
        });
        view = new EditorView({ state, parent });
        const editor = view;
        const length = editor.state.doc.length;
        editor.dispatch({
          selection: { anchor: length },
          effects: EditorView.scrollIntoView(length, { y: "end" }),
        });
        editor.focus();
        publishBench(config, {
          getLineCount: () => editor.state.doc.lines,
          getDocLength: () => editor.state.doc.length,
          getValue: () => editor.state.doc.toString(),
        });
        markReady();
        const shown = editor.state.doc.lines.toLocaleString("en-US");
        setStatus(`${shown} lines`);
        setPhase("ready");
        document.title = "CodeMirror 6 benchmark";
      } catch (error) {
        publishFailure(config, error);
        setPhase("error");
        setStatus(error instanceof Error ? error.message : String(error));
      }
    }, 0);

    return () => {
      cancelled = true;
      window.clearTimeout(handle);
      view?.destroy();
    };
  }, [lineCount]);

  return (
    <main className="shell" data-editor="codemirror">
      <header className="topbar" data-topbar="">
        <h1>CodeMirror 6</h1>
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
