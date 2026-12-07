import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { basicSetup } from "codemirror";
import { EditorState } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import {
  diagnosticsField,
  ghostTextField,
  ghostTextKeymap,
  setDiagnosticsEffect,
  setGhostTextEffect,
  syntaxHighlightExtension,
  type EditorDiagnostic,
} from "./CodeSyntax";
import { ParsedDiffView } from "../threads/ThreadFormatting";
import type { InlineEditProposal, OpenFileTab, WorkspaceSymbol } from "./types";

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
  // Cursor-on-steroids optional intelligence hooks
  diagnostics?: EditorDiagnostic[];
  targetLine?: { path: string; line: number; token: number } | null;
  onRequestComplete?: (prefix: string, suffix: string) => Promise<string | null>;
  onLookupDefinition?: (symbol: string) => Promise<WorkspaceSymbol[]>;
  onLookupHover?: (symbol: string) => Promise<WorkspaceSymbol | null>;
  onJumpToLocation?: (path: string, line: number) => void;
  onRevertHunk?: (path: string, hunkPatch: string) => Promise<void>;
  /** P0-4: actions for the "no file open" empty state (Code workspace only). */
  emptyActions?: {
    onQuickOpen: (query?: string) => void;
    onSearch: (query: string) => void;
  };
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

function splitUnifiedHunks(diff: string): Array<{ header: string; patch: string }> {
  if (!diff.trim()) return [];
  const lines = diff.split("\n");
  const hunks: Array<{ header: string; patch: string }> = [];
  let currentHeader = "";
  let currentLines: string[] = [];
  for (const line of lines) {
    if (line.startsWith("@@ ")) {
      if (currentHeader && currentLines.length > 0) {
        hunks.push({ header: currentHeader, patch: currentLines.join("\n") });
      }
      currentHeader = line;
      currentLines = [line];
    } else if (currentHeader) {
      if (line.startsWith("diff --git ") || line.startsWith("--- ") || line.startsWith("+++ ")) {
        continue;
      }
      currentLines.push(line);
    }
  }
  if (currentHeader && currentLines.length > 0) {
    hunks.push({ header: currentHeader, patch: currentLines.join("\n") });
  }
  return hunks;
}

function DiffViewer({
  diff,
  path,
  onRevertHunk,
}: {
  diff: string;
  path: string;
  onRevertHunk?: (path: string, hunkPatch: string) => Promise<void>;
}) {
  const hunks = useMemo(() => splitUnifiedHunks(diff), [diff]);
  const [busyIdx, setBusyIdx] = useState<number | null>(null);

  return (
    <div className="code-diff-container">
      {onRevertHunk && hunks.length > 0 ? (
        <div className="code-hunk-toolbar">
          <span className="muted mono">{hunks.length} hunk(s) in {path}</span>
          <div className="code-hunk-btns">
            {hunks.map((h, i) => (
              <button
                key={`${i}-${h.header}`}
                type="button"
                className="code-mini-btn"
                data-revert-hunk={i}
                disabled={busyIdx !== null}
                title={`Revert hunk ${h.header}`}
                onClick={() => {
                  setBusyIdx(i);
                  void onRevertHunk(path, h.patch).finally(() => setBusyIdx(null));
                }}
              >
                {busyIdx === i ? "Reverting…" : `Revert hunk #${i + 1}`}
              </button>
            ))}
          </div>
        </div>
      ) : null}
      <ParsedDiffView
        diff={diff}
        dataAttr="code"
        dataValue={path}
        emptyMessage={`No uncommitted Git changes in ${path}. Edit and Save to see live diffs.`}
      />
    </div>
  );
}

function wordUnderCursor(view: EditorView): string {
  const pos = view.state.selection.main.head;
  const line = view.state.doc.lineAt(pos);
  const rel = pos - line.from;
  const text = line.text;
  let start = rel;
  let end = rel;
  while (start > 0 && /[A-Za-z0-9_$]/.test(text[start - 1])) start -= 1;
  while (end < text.length && /[A-Za-z0-9_$]/.test(text[end])) end += 1;
  return text.slice(start, end);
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
  diagnostics = [],
  targetLine,
  onRequestComplete,
  onLookupDefinition,
  onLookupHover,
  onJumpToLocation,
  onRevertHunk,
  emptyActions,
}: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const latestPathRef = useRef<string | null>(null);
  const callbacksRef = useRef({
    onChangeContent,
    onSave,
    onOpenInlineEdit,
    onCursorChange,
    onRequestComplete,
    onLookupDefinition,
    onLookupHover,
    onJumpToLocation,
  });
  callbacksRef.current = {
    onChangeContent,
    onSave,
    onOpenInlineEdit,
    onCursorChange,
    onRequestComplete,
    onLookupDefinition,
    onLookupHover,
    onJumpToLocation,
  };

  const [mountedPath, setMountedPath] = useState<string | null>(null);
  const [completing, setCompleting] = useState(false);
  const [hoverInfo, setHoverInfo] = useState<WorkspaceSymbol | null>(null);

  const tabPath = tab?.path ?? null;
  const tabLang = tab?.language ?? "plaintext";
  const tabContent = tab?.content ?? "";

  const triggerGhostComplete = useCallback(async () => {
    const view = viewRef.current;
    const fn = callbacksRef.current.onRequestComplete;
    if (!view || !fn) return;
    const head = view.state.selection.main.head;
    const full = view.state.doc.toString();
    const prefix = full.slice(0, head);
    const suffix = full.slice(head);
    setCompleting(true);
    try {
      const suggestion = await fn(prefix, suffix);
      const liveView = viewRef.current;
      if (liveView && suggestion && liveView.state.selection.main.head === head) {
        liveView.dispatch({
          effects: setGhostTextEffect.of({ pos: head, text: suggestion }),
        });
      }
    } finally {
      setCompleting(false);
    }
  }, []);

  const triggerGoToDef = useCallback(async () => {
    const view = viewRef.current;
    const lookup = callbacksRef.current.onLookupDefinition;
    const jump = callbacksRef.current.onJumpToLocation;
    if (!view || !lookup || !jump) return;
    const sym = wordUnderCursor(view);
    if (!sym) return;
    const defs = await lookup(sym);
    if (defs.length > 0) {
      jump(defs[0].path, defs[0].line);
    }
  }, []);

  const triggerHover = useCallback(async () => {
    const view = viewRef.current;
    const lookup = callbacksRef.current.onLookupHover;
    if (!view || !lookup) return;
    const sym = wordUnderCursor(view);
    if (!sym) return;
    const found = await lookup(sym);
    setHoverInfo(found);
  }, []);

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
    setHoverInfo(null);

    const ideKeymap = keymap.of([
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
      {
        key: "F12",
        run: () => {
          void triggerGoToDef();
          return true;
        },
      },
      {
        key: "Alt-h",
        run: () => {
          void triggerHover();
          return true;
        },
      },
    ]);

    const state = EditorState.create({
      doc: tabContent,
      extensions: [
        basicSetup,
        ideEditorTheme,
        syntaxHighlightExtension(tabLang),
        diagnosticsField,
        ghostTextField,
        ghostTextKeymap(() => void triggerGhostComplete()),
        ideKeymap,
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
  }, [tabPath, tabLang, viewMode]);

  // Push live diagnostics squiggles into CodeMirror
  useEffect(() => {
    const view = viewRef.current;
    if (!view || !tabPath || mountedPath !== tabPath) return;
    view.dispatch({ effects: setDiagnosticsEffect.of(diagnostics) });
  }, [diagnostics, tabPath, mountedPath]);

  // Jump & highlight target line (from Search, Symbols, Go-to-Definition, or Diagnostics)
  useEffect(() => {
    const view = viewRef.current;
    if (!view || !targetLine || targetLine.path !== tabPath || mountedPath !== tabPath) return;
    const clamped = Math.max(1, Math.min(targetLine.line, view.state.doc.lines));
    const lineObj = view.state.doc.line(clamped);
    view.dispatch({
      selection: { anchor: lineObj.from },
      effects: EditorView.scrollIntoView(lineObj.from, { y: "center" }),
    });
    view.focus();
  }, [targetLine, tabPath, mountedPath]);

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
            Edit syntax-highlighted code in isolated worktrees &amp; project VMs, trigger{" "}
            <strong>Inline Edit (Alt+K)</strong>, <strong>Tab AI Complete (Alt+])</strong>,{" "}
            <strong>Search (Ctrl+Shift+F)</strong>, <strong>Go-to-Definition (F12)</strong>, or run
            the <strong>Autonomous Agent</strong> inside your project VM.
          </p>
          {emptyActions ? (
            <div className="code-empty-actions">
              <button
                type="button"
                className="btn-accent"
                data-code-empty-open=""
                onClick={() => emptyActions.onQuickOpen()}
              >
                Open a file
              </button>
              <div className="empty-templates" data-empty-templates="code">
                <span className="empty-templates-label">Or start with</span>
                <button
                  type="button"
                  className="empty-template"
                  data-code-template="readme"
                  onClick={() => emptyActions.onQuickOpen("readme")}
                >
                  Find the README
                </button>
                <button
                  type="button"
                  className="empty-template"
                  data-code-template="todo"
                  onClick={() => emptyActions.onSearch("TODO")}
                >
                  Search TODOs
                </button>
                <button
                  type="button"
                  className="empty-template"
                  data-code-template="fixme"
                  onClick={() => emptyActions.onSearch("FIXME")}
                >
                  Search FIXMEs
                </button>
              </div>
            </div>
          ) : null}
        </div>
      </div>
    );
  }

  return (
    <div className="code-editor-surface">
      {/* Compact Code Intelligence Bar */}
      {viewMode === "code" ? (
        <div className="code-intel-strip">
          <span className="muted mono">{tab.language}</span>
          {onRequestComplete ? (
            <button
              type="button"
              className="code-mini-btn"
              data-trigger-tab-complete=""
              disabled={completing}
              title="Trigger inline Ghost-Text AI completion (Alt+], Tab to accept)"
              onClick={() => void triggerGhostComplete()}
            >
              {completing ? "Completing…" : "Tab AI (Alt+])"}
            </button>
          ) : null}
          {onLookupDefinition ? (
            <button
              type="button"
              className="code-mini-btn"
              data-trigger-goto-def=""
              title="Go to symbol definition under cursor (F12)"
              onClick={() => void triggerGoToDef()}
            >
              Def (F12)
            </button>
          ) : null}
          {onLookupHover ? (
            <button
              type="button"
              className="code-mini-btn"
              data-trigger-hover=""
              title="Inspect symbol signature & docs (Alt+H)"
              onClick={() => void triggerHover()}
            >
              Hover
            </button>
          ) : null}
          {diagnostics.length > 0 ? (
            <span className="code-diag-pill" data-editor-diag-count={diagnostics.length}>
              {diagnostics.length} diagnostic{diagnostics.length === 1 ? "" : "s"}
            </span>
          ) : (
            <span className="muted mono code-diag-clean">0 errors</span>
          )}
        </div>
      ) : null}

      {/* Floating Hover Signature Card */}
      {hoverInfo ? (
        <div className="code-hover-card" data-code-hover-card="">
          <div className="code-hover-head">
            <span className="mx-pill is-accent mono">{hoverInfo.kind}</span>
            <strong className="mono">{hoverInfo.name}</strong>
            <button
              type="button"
              className="code-mini-btn"
              onClick={() => {
                onJumpToLocation?.(hoverInfo.path, hoverInfo.line);
                setHoverInfo(null);
              }}
            >
              {hoverInfo.path}:{hoverInfo.line} →
            </button>
            <button type="button" className="code-mini-btn" onClick={() => setHoverInfo(null)}>
              ×
            </button>
          </div>
          <code className="mono code-hover-sig">{hoverInfo.signature}</code>
          {hoverInfo.doc ? <p className="muted code-hover-doc">{hoverInfo.doc}</p> : null}
        </div>
      ) : null}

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
        <DiffViewer diff={tab.gitDiff} path={tab.path} onRevertHunk={onRevertHunk} />
      )}

      {/* Diagnostics drawer strip when current file has errors/warnings */}
      {viewMode === "code" && diagnostics.length > 0 ? (
        <div className="code-diag-bar" data-code-diag-bar="">
          {diagnostics.slice(0, 5).map((d, i) => (
            <button
              key={`${d.line}-${d.column}-${i}`}
              type="button"
              className={`code-diag-item is-${d.severity}`}
              onClick={() => onJumpToLocation?.(tab.path, d.line)}
            >
              <span className="mono">
                L{d.line}:{d.column}
              </span>
              <span>{d.message}</span>
              <span className="muted mono">{d.source}</span>
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}
