import { basicSetup } from "codemirror";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { useEffect, useRef, useState } from "react";
import { PresenceMark } from "../chrome/PresenceMark";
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

const benchmarkTheme = EditorView.theme({
  "&": {
    height: "100%",
    backgroundColor: "var(--bg)",
    color: "var(--ink)",
    fontSize: "14px",
  },
  ".cm-content": {
    caretColor: "var(--accent)",
    fontFamily: "var(--mono)",
  },
  ".cm-cursor, .cm-dropCursor": {
    borderLeftColor: "var(--accent)",
  },
  ".cm-gutters": {
    backgroundColor: "var(--panel)",
    color: "var(--muted)",
    borderRight: "1px solid var(--line)",
  },
  ".cm-activeLine": {
    backgroundColor: "color-mix(in srgb, var(--accent) 7%, transparent)",
  },
  ".cm-activeLineGutter": {
    backgroundColor: "var(--panel-2)",
    color: "var(--ink)",
  },
  "&.cm-focused .cm-selectionBackground, ::selection": {
    backgroundColor: "color-mix(in srgb, var(--accent) 24%, transparent)",
  },
  ".cm-scroller": {
    lineHeight: "1.45",
  },
});

type Props = {
  lineCount: number;
};

export function CodeMirrorPane({ lineCount }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const [status, setStatus] = useState("Opening the file…");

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
        document.title = "CodeMirror 6 benchmark";
      } catch (error) {
        publishFailure(config, error);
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
        <PresenceMark />
        <a className="pill" href="/board">
          Board
        </a>
        <a className="pill" href="/benchmark">
          Benchmarks
        </a>
        <p className="status" data-loading={status === "Opening the file…" ? "editor" : undefined}>
          {status}
        </p>
      </header>
      <div ref={hostRef} className="editor-host" />
    </main>
  );
}
