import { useCallback, useEffect, useRef, useState } from "react";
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
import { DiffView } from "./DiffView";
import type {
  InlineEditProposal,
  OpenFileTab,
  RenameResult,
  SymbolReference,
  WorkspaceSymbol,
} from "./types";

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
  onLookupDefinition?: (
    symbol: string,
    path?: string,
    line?: number,
    column?: number,
    content?: string,
  ) => Promise<WorkspaceSymbol[]>;
  onLookupHover?: (
    symbol: string,
    path?: string,
    line?: number,
    column?: number,
    content?: string,
  ) => Promise<WorkspaceSymbol | null>;
  onLookupReferences?: (
    symbol: string,
    path?: string,
    line?: number,
    column?: number,
    content?: string,
  ) => Promise<{ symbol: string; references: SymbolReference[]; engine?: string }>;
  onRenameSymbol?: (
    symbol: string,
    newName: string,
    path?: string,
    line?: number,
    column?: number,
    content?: string,
  ) => Promise<RenameResult | { error: string }>;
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

function DiffViewer({
  diff,
  path,
  onRevertHunk,
}: {
  diff: string;
  path: string;
  onRevertHunk?: (path: string, hunkPatch: string) => Promise<void>;
}) {
  return (
    <div className="code-diff-container">
      <DiffView
        diff={diff}
        dataAttr="code"
        dataValue={path}
        defaultPath={path}
        onRevertHunk={onRevertHunk}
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
  onLookupReferences,
  onRenameSymbol,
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
    onLookupReferences,
    onRenameSymbol,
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
    onLookupReferences,
    onRenameSymbol,
    onJumpToLocation,
  };

  const [mountedPath, setMountedPath] = useState<string | null>(null);
  const [completing, setCompleting] = useState(false);
  const [hoverInfo, setHoverInfo] = useState<WorkspaceSymbol | null>(null);
  const [refsInfo, setRefsInfo] = useState<{
    symbol: string;
    references: SymbolReference[];
    engine?: string;
  } | null>(null);
  const [renameOpen, setRenameOpen] = useState(false);
  const [renameTarget, setRenameTarget] = useState<{
    symbol: string;
    path?: string;
    line: number;
    col: number;
    content: string;
  } | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [renameBusy, setRenameBusy] = useState(false);
  const [renameErr, setRenameErr] = useState<string | null>(null);

  const tabPath = tab?.path ?? null;
  const tabLang = tab?.language ?? "plaintext";
  const tabContent = tab?.content ?? "";

  const cursorSnapshot = (view: EditorView) => {
    const head = view.state.selection.main.head;
    const lineObj = view.state.doc.lineAt(head);
    return {
      symbol: wordUnderCursor(view),
      line: lineObj.number,
      col: head - lineObj.from + 1,
      content: view.state.doc.toString(),
    };
  };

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
    const snap = cursorSnapshot(view);
    if (!snap.symbol) return;
    const defs = await lookup(
      snap.symbol,
      latestPathRef.current ?? undefined,
      snap.line,
      snap.col,
      snap.content,
    );
    if (defs.length > 0) {
      jump(defs[0].path, defs[0].line);
    }
  }, []);

  const triggerHover = useCallback(async () => {
    const view = viewRef.current;
    const lookup = callbacksRef.current.onLookupHover;
    if (!view || !lookup) return;
    const snap = cursorSnapshot(view);
    if (!snap.symbol) return;
    const found = await lookup(
      snap.symbol,
      latestPathRef.current ?? undefined,
      snap.line,
      snap.col,
      snap.content,
    );
    setHoverInfo(found);
  }, []);

  const triggerRefs = useCallback(async () => {
    const view = viewRef.current;
    const lookup = callbacksRef.current.onLookupReferences;
    if (!view || !lookup) return;
    const snap = cursorSnapshot(view);
    if (!snap.symbol) return;
    const res = await lookup(
      snap.symbol,
      latestPathRef.current ?? undefined,
      snap.line,
      snap.col,
      snap.content,
    );
    setRefsInfo(res);
  }, []);

  const triggerRename = useCallback(() => {
    const view = viewRef.current;
    if (!view || !callbacksRef.current.onRenameSymbol) return;
    const snap = cursorSnapshot(view);
    if (!snap.symbol) return;
    setRenameTarget({
      symbol: snap.symbol,
      path: latestPathRef.current ?? undefined,
      line: snap.line,
      col: snap.col,
      content: snap.content,
    });
    setRenameDraft(snap.symbol);
    setRenameErr(null);
    setRenameOpen(true);
  }, []);

  const submitRename = useCallback(async () => {
    const fn = callbacksRef.current.onRenameSymbol;
    if (!fn || !renameTarget || renameBusy) return;
    const nextName = renameDraft.trim();
    if (!nextName || nextName === renameTarget.symbol) {
      setRenameErr("Enter a different valid identifier");
      return;
    }
    setRenameBusy(true);
    setRenameErr(null);
    try {
      const res = await fn(
        renameTarget.symbol,
        nextName,
        renameTarget.path,
        renameTarget.line,
        renameTarget.col,
        renameTarget.content,
      );
      if ("error" in res) {
        setRenameErr(res.error);
      } else {
        setRenameOpen(false);
        setRenameTarget(null);
      }
    } finally {
      setRenameBusy(false);
    }
  }, [renameTarget, renameDraft, renameBusy]);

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
    setRefsInfo(null);
    setRenameOpen(false);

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
        key: "Shift-F12",
        run: () => {
          void triggerRefs();
          return true;
        },
      },
      {
        key: "F2",
        run: () => {
          triggerRename();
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
          {onLookupReferences ? (
            <button
              type="button"
              className="code-mini-btn"
              data-trigger-refs=""
              title="Find all workspace references (Shift+F12)"
              onClick={() => void triggerRefs()}
            >
              Refs (Shift+F12)
            </button>
          ) : null}
          {onRenameSymbol ? (
            <button
              type="button"
              className="code-mini-btn"
              data-trigger-rename=""
              title="Rename symbol across workspace (F2)"
              onClick={triggerRename}
            >
              Rename (F2)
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

      {/* Floating References Popover */}
      {refsInfo ? (
        <div className="code-refs-card" data-code-refs-card="">
          <div className="code-hover-head">
            <span className="mx-pill is-accent mono">Refs</span>
            <strong className="mono">{refsInfo.symbol}</strong>
            {refsInfo.engine ? <span className="muted mono">{refsInfo.engine}</span> : null}
            <span className="muted mono">
              {refsInfo.references.length} match{refsInfo.references.length === 1 ? "" : "es"}
            </span>
            <button type="button" className="code-mini-btn" onClick={() => setRefsInfo(null)}>
              ×
            </button>
          </div>
          {refsInfo.references.length === 0 ? (
            <p className="muted code-hover-doc">No references found.</p>
          ) : (
            <div className="code-refs-list">
              {refsInfo.references.map((ref, idx) => (
                <button
                  key={`${ref.path}-${ref.line}-${ref.column}-${idx}`}
                  type="button"
                  className="code-ref-item"
                  data-code-ref-item=""
                  onClick={() => {
                    onJumpToLocation?.(ref.path, ref.line);
                    setRefsInfo(null);
                  }}
                >
                  <span className="code-ref-loc mono">
                    {ref.path}:{ref.line}:{ref.column}
                  </span>
                  <span className="code-ref-text mono muted">
                    {ref.text.trim() || refsInfo.symbol}
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>
      ) : null}

      {/* Inline Workspace Rename Symbol Bar */}
      {renameOpen && renameTarget ? (
        <div className="code-rename-bar" data-code-rename-bar="">
          <div className="code-inline-head">
            <span className="code-inline-title">
              <strong>Rename Symbol</strong> · <span className="mono">{renameTarget.symbol}</span>
            </span>
            <button
              type="button"
              className="code-mini-btn"
              onClick={() => {
                setRenameOpen(false);
                setRenameTarget(null);
                setRenameErr(null);
              }}
            >
              Esc
            </button>
          </div>
          <form
            className="code-rename-form"
            onSubmit={(event) => {
              event.preventDefault();
              void submitRename();
            }}
          >
            <input
              autoFocus
              type="text"
              data-code-rename-input=""
              value={renameDraft}
              onChange={(event) => setRenameDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.preventDefault();
                  setRenameOpen(false);
                  setRenameTarget(null);
                  setRenameErr(null);
                }
              }}
            />
            <button
              type="submit"
              className="btn-accent"
              data-code-rename-apply=""
              disabled={renameBusy || !renameDraft.trim()}
            >
              {renameBusy ? "Renaming…" : "Rename"}
            </button>
          </form>
          {renameErr ? (
            <p className="code-inline-err" data-code-rename-error="">
              {renameErr}
            </p>
          ) : null}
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
