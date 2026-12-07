import { useEffect, useRef, useState } from "react";
import { basicSetup } from "codemirror";
import { EditorState } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import type { InlineEditProposal, OpenFileTab } from "./types";

interface Props {
  tab: OpenFileTab | null;
  viewMode: "code" | "diff";
  onChangeContent: (path: string, nextContent: string) => void;
  onSave: (path: string) => void;
  onOpenInlineEdit: (startLine: number, endLine: number) => void;
  inlineOpen: boolean;
  inlineRange: { start: number; end: number };
  inlineInstruction: string;
  inlineBusy: boolean;
  inlineError: string | null;
  inlineProposal: InlineEditProposal | null;
  onInlineInstructionChange: (val: string) => void;
  onInlineSubmit: () => void;
  onInlineAccept: () => void;
  onInlineClose: () => void;
  onCursorChange: (line: number, col: number, selStart: number, selEnd: number) => void;
}

const ideEditorTheme = EditorView.theme({
  "&": {
    height: "100%",
    backgroundColor: "var(--bg)",
    color: "var(--ink)",
    fontSize: "13.5px",
  },
  ".cm-content": {
    caretColor: "var(--accent)",
    fontFamily: "var(--mono)",
    padding: "10px 0 60px",
  },
  ".cm-cursor, .cm-dropCursor": {
    borderLeftColor: "var(--accent)",
    borderLeftWidth: "2px",
  },
  ".cm-gutters": {
    backgroundColor: "var(--bg)",
    color: "var(--muted)",
    borderRight: "1px solid var(--line)",
    minWidth: "46px",
  },
  ".cm-activeLine": {
    backgroundColor: "color-mix(in srgb, var(--accent) 8%, transparent)",
  },
  ".cm-activeLineGutter": {
    backgroundColor: "color-mix(in srgb, var(--accent) 10%, transparent)",
    color: "var(--ink)",
  },
  "&.cm-focused .cm-selectionBackground, ::selection": {
    backgroundColor: "color-mix(in srgb, var(--accent) 26%, transparent)",
  },
  ".cm-scroller": {
    lineHeight: "1.55",
    overflow: "auto",
  },
});

function DiffViewer({ diff, path }: { diff: string; path: string }) {
  if (!diff.trim()) {
    return (
      <div className="code-diff-empty" data-code-diff-empty="">
        <p>No uncommitted Git changes in <span className="mono">{path}</span>.</p>
        <p className="muted">Edit the file and press Save (Ctrl+S) to see live line diffs here.</p>
      </div>
    );
  }
  const lines = diff.split("\n");
  return (
    <div className="code-diff-view mono" data-code-diff-view={path}>
      {lines.map((line, index) => {
        const cls = line.startsWith("+++") || line.startsWith("---")
          ? "diff-meta"
          : line.startsWith("@@")
            ? "diff-hunk"
            : line.startsWith("+")
              ? "diff-add"
              : line.startsWith("-")
                ? "diff-del"
                : "diff-ctx";
        return (
          <div key={index} className={`code-diff-line ${cls}`}>
            <span className="code-diff-ln">{index + 1}</span>
            <span className="code-diff-code">{line || " "}</span>
          </div>
        );
      })}
    </div>
  );
}

export function CodeEditorPane({
  tab,
  viewMode,
  onChangeContent,
  onSave,
  onOpenInlineEdit,
  inlineOpen,
  inlineRange,
  inlineInstruction,
  inlineBusy,
  inlineError,
  inlineProposal,
  onInlineInstructionChange,
  onInlineSubmit,
  onInlineAccept,
  onInlineClose,
  onCursorChange,
}: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const latestPathRef = useRef<string | null>(null);
  const callbacksRef = useRef({ onChangeContent, onSave, onOpenInlineEdit, onCursorChange });
  callbacksRef.current = { onChangeContent, onSave, onOpenInlineEdit, onCursorChange };
  const [mountedPath, setMountedPath] = useState<string | null>(null);

  const tabPath = tab?.path ?? null;
  const tabContent = tab?.content ?? "";

  // Mount or recreate CodeMirror instance when switching active file or leaving Diff mode
  useEffect(() => {
    if (!tabPath || viewMode !== "code" || !hostRef.current) {
      viewRef.current?.destroy();
      viewRef.current = null;
      setMountedPath(null);
      return;
    }

    const parent = hostRef.current;
    parent.innerHTML = "";
    latestPathRef.current = tabPath;

    const saveKeymap = keymap.of([
      {
        key: "Mod-s",
        run: () => {
          if (latestPathRef.current) callbacksRef.current.onSave(latestPathRef.current);
          return true;
        },
      },
      {
        key: "Alt-k",
        run: (view) => {
          const sel = view.state.selection.main;
          const start = view.state.doc.lineAt(sel.from).number;
          const end = view.state.doc.lineAt(sel.to).number;
          callbacksRef.current.onOpenInlineEdit(start, end);
          return true;
        },
      },
    ]);

    const state = EditorState.create({
      doc: tabContent,
      extensions: [
        basicSetup,
        ideEditorTheme,
        saveKeymap,
        EditorView.updateListener.of((update) => {
          if (update.docChanged && latestPathRef.current) {
            callbacksRef.current.onChangeContent(
              latestPathRef.current,
              update.state.doc.toString(),
            );
          }
          if (update.selectionSet || update.docChanged) {
            const sel = update.state.selection.main;
            const headLine = update.state.doc.lineAt(sel.head);
            const startLine = update.state.doc.lineAt(sel.from).number;
            const endLine = update.state.doc.lineAt(sel.to).number;
            callbacksRef.current.onCursorChange(
              headLine.number,
              sel.head - headLine.from + 1,
              startLine,
              endLine,
            );
          }
        }),
      ],
    });

    const view = new EditorView({ state, parent });
    viewRef.current = view;
    setMountedPath(tabPath);

    return () => {
      view.destroy();
      viewRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tabPath, viewMode]);

  // Sync external updates (e.g. Accepting Inline Edit, Applying Composer Edit, or Git Revert)
  useEffect(() => {
    const view = viewRef.current;
    if (!view || !tabPath || mountedPath !== tabPath) return;
    const current = view.state.doc.toString();
    if (current !== tabContent) {
      view.dispatch({
        changes: { from: 0, to: current.length, insert: tabContent },
      });
    }
  }, [tabContent, tabPath, mountedPath]);

  if (!tab) {
    return (
      <div className="code-editor-empty" data-code-empty="">
        <div className="code-empty-card">
          <div className="code-empty-kicker">IDE Jarvis · Unified Code &amp; Threads</div>
          <h2>Select a file or press Ctrl+P to jump anywhere</h2>
          <p className="muted">
            Edit code in real worktrees, run <strong>Inline Edit (Alt+K)</strong>, chat with any
            connected LLM in the <strong>Composer</strong> with <code>@file</code> context, or open
            the live <strong>Terminal (Ctrl+`)</strong>.
          </p>
        </div>
      </div>
    );
  }

  return (
    <div className="code-editor-surface">
      {/* Floating Cursor-style Inline AI Edit Bar */}
      {inlineOpen ? (
        <div className="code-inline-edit-bar" data-inline-edit-bar="">
          <div className="code-inline-head">
            <span className="code-inline-title">
              <strong>Inline Edit</strong> · <span className="mono">{tab.path}</span>{" "}
              <span className="mono muted">
                L{inlineRange.start}–{inlineRange.end}
              </span>
            </span>
            {inlineProposal?.harness ? (
              <span className="code-inline-harness">
                <span
                  className={`hb-dot hb-dot-${inlineProposal.harness.accent || "blue"}`}
                  aria-hidden="true"
                />
                Auto: {inlineProposal.harness.name}
              </span>
            ) : null}
            <button type="button" className="code-mini-btn" onClick={onInlineClose}>
              Esc
            </button>
          </div>
          <form
            className="code-inline-form"
            onSubmit={(event) => {
              event.preventDefault();
              onInlineSubmit();
            }}
          >
            <input
              autoFocus
              type="text"
              data-inline-edit-input=""
              placeholder="Describe the edit for these lines (e.g. handle overflow safely with saturating_add)…"
              value={inlineInstruction}
              onChange={(event) => onInlineInstructionChange(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.preventDefault();
                  onInlineClose();
                }
              }}
            />
            <button
              type="submit"
              className="btn-accent"
              data-inline-edit-run=""
              disabled={inlineBusy || !inlineInstruction.trim()}
            >
              {inlineBusy ? "Editing…" : "Generate Edit"}
            </button>
          </form>
          {inlineError ? (
            <p className="code-inline-err" data-inline-edit-error="">
              {inlineError}
            </p>
          ) : null}
          {inlineProposal ? (
            <div className="code-inline-preview" data-inline-edit-preview="">
              <div className="code-inline-preview-meta mono muted">
                <span>
                  {inlineProposal.provider_name} · {inlineProposal.model} ·{" "}
                  {inlineProposal.latency_ms} ms
                </span>
                {inlineProposal.scrubbed_secrets > 0 ? (
                  <span>{inlineProposal.scrubbed_secrets} secret(s) scrubbed</span>
                ) : null}
              </div>
              <div className="code-inline-diff mono">
                {inlineProposal.original_block.split("\n").map((line, idx) => (
                  <div key={`o-${idx}`} className="code-diff-line diff-del">
                    <span className="code-diff-ln">-</span>
                    <span className="code-diff-code">{line || " "}</span>
                  </div>
                ))}
                {inlineProposal.proposed_block.split("\n").map((line, idx) => (
                  <div key={`p-${idx}`} className="code-diff-line diff-add">
                    <span className="code-diff-ln">+</span>
                    <span className="code-diff-code">{line || " "}</span>
                  </div>
                ))}
              </div>
              <div className="code-inline-actions">
                <button
                  type="button"
                  className="btn-pass"
                  data-inline-edit-accept=""
                  onClick={onInlineAccept}
                >
                  Accept &amp; Apply
                </button>
                <button type="button" className="code-mini-btn" onClick={onInlineClose}>
                  Reject
                </button>
              </div>
            </div>
          ) : null}
        </div>
      ) : null}

      {viewMode === "code" ? (
        <div ref={hostRef} className="code-cm-host" data-code-editor-host={tab.path} />
      ) : (
        <DiffViewer diff={tab.gitDiff} path={tab.path} />
      )}
    </div>
  );
}
