import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { basicSetup } from "codemirror";
import { EditorSelection, EditorState, Prec } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import {
  diagnosticsField,
  ghostTextField,
  ghostTextKeymap,
  setDiagnosticsEffect,
  setGhostTextEffect,
  syntaxHighlightExtension,
  tokenizeLine,
  type EditorDiagnostic,
} from "./CodeSyntax";
import { DiffView } from "./DiffView";
import { extractDocumentScopes } from "./editorOutline";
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
  inlineStreamText?: string;
  onInlineInstructionChange: (val: string) => void;
  onInlineSubmit: () => void;
  onInlineAccept: () => void;
  onInlineClose: () => void;
  cursor?: { line: number; col: number };
  onCursorChange: (line: number, col: number, selStart: number, selEnd: number) => void;
  // Cursor-on-steroids optional intelligence hooks
  diagnostics?: EditorDiagnostic[];
  targetLine?: { path: string; line: number; token: number } | null;
  onRequestComplete?: (prefix: string, suffix: string, signal?: AbortSignal) => Promise<string | null>;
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

function addNextOccurrence(view: EditorView): boolean {
  const sel = view.state.selection;
  const main = sel.main;
  if (main.empty) {
    const line = view.state.doc.lineAt(main.head);
    const rel = main.head - line.from;
    const text = line.text;
    let start = rel;
    let end = rel;
    while (start > 0 && /[A-Za-z0-9_$]/.test(text[start - 1])) start -= 1;
    while (end < text.length && /[A-Za-z0-9_$]/.test(text[end])) end += 1;
    if (end <= start) return false;
    const wordRange = EditorSelection.range(line.from + start, line.from + end);
    const merged = sel.ranges.length <= 1 ? [wordRange] : [...sel.ranges, wordRange];
    merged.sort((a, b) => a.from - b.from || a.to - b.to);
    view.dispatch({
      selection: EditorSelection.create(merged, Math.max(0, merged.indexOf(wordRange))),
      effects: EditorView.scrollIntoView(wordRange.from, { y: "nearest" }),
    });
    return true;
  }

  const query = view.state.sliceDoc(main.from, main.to);
  if (!query) return false;
  const docText = view.state.doc.toString();
  const overlapsExisting = (from: number, to: number) =>
    sel.ranges.some((r) => !(to <= r.from || from >= r.to));

  const findNextFrom = (startIdx: number, limitIdx: number): number => {
    let cursor = startIdx;
    while (cursor <= limitIdx) {
      const idx = docText.indexOf(query, cursor);
      if (idx < 0 || idx > limitIdx) return -1;
      if (!overlapsExisting(idx, idx + query.length)) return idx;
      cursor = idx + 1;
    }
    return -1;
  };

  let found = findNextFrom(main.to, docText.length - query.length);
  if (found < 0) {
    found = findNextFrom(0, Math.max(0, main.from - query.length));
  }
  if (found < 0) return false;

  const nextRange = EditorSelection.range(found, found + query.length);
  const nextRanges = [...sel.ranges, nextRange].sort((a, b) => a.from - b.from || a.to - b.to);
  view.dispatch({
    selection: EditorSelection.create(nextRanges, Math.max(0, nextRanges.indexOf(nextRange))),
    effects: EditorView.scrollIntoView(nextRange.from, { y: "nearest" }),
  });
  return true;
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
  inlineStreamText = "",
  onInlineInstructionChange,
  onInlineSubmit,
  onInlineAccept,
  onInlineClose,
  cursor,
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
  const minimapRef = useRef<HTMLCanvasElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const latestPathRef = useRef<string | null>(null);
  const inlineOpenRef = useRef(inlineOpen);
  inlineOpenRef.current = inlineOpen;
  const ghostDebounceRef = useRef<number | null>(null);
  const ghostAbortRef = useRef<AbortController | null>(null);
  const ghostGenRef = useRef(0);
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
  const [cursorCount, setCursorCount] = useState(1);
  const [topLine, setTopLine] = useState(1);
  const [localCursor, setLocalCursor] = useState<{ line: number; col: number }>({ line: 1, col: 1 });
  const [minimapOpen, setMinimapOpen] = useState(true);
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

  const scopes = useMemo(() => extractDocumentScopes(tabContent, tabLang), [tabContent, tabLang]);
  const activeCursorLine = cursor?.line ?? localCursor.line;
  const activeCursorCol = cursor?.col ?? localCursor.col;
  const breadcrumbScopes = useMemo(
    () =>
      scopes
        .filter((s) => s.startLine <= activeCursorLine && activeCursorLine <= s.endLine)
        .slice(-4),
    [scopes, activeCursorLine],
  );
  const stickyScopes = useMemo(
    () => scopes.filter((s) => s.startLine < topLine && topLine <= s.endLine).slice(-3),
    [scopes, topLine],
  );

  const jumpToLineLocal = useCallback((lineNum: number) => {
    const view = viewRef.current;
    if (!view) return;
    const clamped = Math.max(1, Math.min(lineNum, view.state.doc.lines));
    const lineObj = view.state.doc.line(clamped);
    view.dispatch({
      selection: { anchor: lineObj.from },
      effects: EditorView.scrollIntoView(lineObj.from, { y: "start" }),
    });
    view.focus();
  }, []);

  const drawMinimap = useCallback(() => {
    const canvas = minimapRef.current;
    if (!canvas || viewMode !== "code" || !minimapOpen) return;
    const parentEl = canvas.parentElement;
    const cssWidth = Math.max(64, parentEl?.clientWidth || 84);
    const cssHeight = Math.max(120, parentEl?.clientHeight || hostRef.current?.clientHeight || 300);
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const targetW = Math.round(cssWidth * dpr);
    const targetH = Math.round(cssHeight * dpr);
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, cssWidth, cssHeight);

    const styles = getComputedStyle(canvas);
    const inkColor = styles.getPropertyValue("--ink").trim() || "currentColor";
    const accentColor = styles.getPropertyValue("--accent").trim() || inkColor;
    const accentHot = styles.getPropertyValue("--accent-hot").trim() || accentColor;
    const passColor = styles.getPropertyValue("--pass").trim() || accentColor;
    const waitColor = styles.getPropertyValue("--wait").trim() || accentColor;
    const mutedColor = styles.getPropertyValue("--muted").trim() || inkColor;

    const tokenColor = (cls: string | null): string => {
      if (cls === "tok-kw") return accentHot;
      if (cls === "tok-type") return accentColor;
      if (cls === "tok-str") return passColor;
      if (cls === "tok-num") return waitColor;
      if (cls === "tok-comment") return mutedColor;
      return inkColor;
    };

    const view = viewRef.current;
    const docText = view ? view.state.doc.toString() : tabContent;
    const lines = docText ? docText.split("\n") : [];
    const totalLines = lines.length;
    const innerH = Math.max(24, cssHeight - 8);
    const lineStep = totalLines > 0 ? Math.min(3, Math.max(0.5, innerH / totalLines)) : 2;
    const maxDrawn = Math.min(totalLines, 1400);
    const stride = totalLines > maxDrawn ? totalLines / maxDrawn : 1;

    for (let s = 0; s < maxDrawn; s += 1) {
      const idx = Math.min(totalLines - 1, Math.floor(s * stride));
      const y = 4 + idx * lineStep;
      if (y > cssHeight - 2) break;
      const lineText = lines[idx];
      if (!lineText.trim()) continue;
      const spans = tokenizeLine(lineText.slice(0, 120), tabLang);
      let x = 5;
      for (const span of spans) {
        if (!span.text) continue;
        const w = Math.max(1, span.text.length * 0.75);
        if (span.text.trim()) {
          ctx.globalAlpha = span.cls === "tok-comment" ? 0.35 : 0.72;
          ctx.fillStyle = tokenColor(span.cls);
          ctx.fillRect(x, y, Math.min(w, cssWidth - 6 - x), Math.max(1, Math.min(2, lineStep)));
        }
        x += w;
        if (x >= cssWidth - 6) break;
      }
    }

    if (view && totalLines > 0) {
      const scroller = view.scrollDOM;
      const scrollHeight = Math.max(1, scroller.scrollHeight);
      const renderedH = Math.max(20, Math.min(innerH, totalLines * lineStep));
      const topFrac = Math.max(0, Math.min(1, scroller.scrollTop / scrollHeight));
      const viewFrac = Math.max(0.06, Math.min(1, scroller.clientHeight / scrollHeight));
      const thumbY = 4 + topFrac * renderedH;
      const thumbH = Math.max(14, Math.min(renderedH, viewFrac * renderedH));
      ctx.globalAlpha = 0.16;
      ctx.fillStyle = accentColor;
      ctx.fillRect(1, thumbY, cssWidth - 2, thumbH);
      ctx.globalAlpha = 0.45;
      ctx.fillRect(1, thumbY, 2, thumbH);
    }
    ctx.globalAlpha = 1;
  }, [minimapOpen, tabContent, tabLang, viewMode]);

  const scrubMinimapAtClientY = useCallback((clientY: number) => {
    const canvas = minimapRef.current;
    const view = viewRef.current;
    if (!canvas || !view) return;
    const rect = canvas.getBoundingClientRect();
    if (rect.height <= 0) return;
    const ratio = Math.max(0, Math.min(1, (clientY - rect.top) / rect.height));
    const maxScroll = Math.max(0, view.scrollDOM.scrollHeight - view.scrollDOM.clientHeight);
    view.scrollDOM.scrollTop = ratio * maxScroll;
    drawMinimap();
  }, [drawMinimap]);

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

  const triggerGhostComplete = useCallback(async (silent = false) => {
    const view = viewRef.current;
    const fn = callbacksRef.current.onRequestComplete;
    if (!view || !fn) return;
    if (view.state.selection.ranges.length > 1) return;
    if (ghostDebounceRef.current !== null) {
      window.clearTimeout(ghostDebounceRef.current);
      ghostDebounceRef.current = null;
    }
    ghostAbortRef.current?.abort();
    const controller = new AbortController();
    ghostAbortRef.current = controller;
    const gen = ++ghostGenRef.current;

    const head = view.state.selection.main.head;
    const full = view.state.doc.toString();
    if (!full.trim() && silent) return;
    const prefix = full.slice(0, head);
    const suffix = full.slice(head);
    if (!silent) setCompleting(true);
    try {
      const suggestion = await fn(prefix, suffix, controller.signal);
      if (controller.signal.aborted || gen !== ghostGenRef.current) return;
      const liveView = viewRef.current;
      if (liveView && suggestion && liveView.state.selection.main.head === head) {
        liveView.dispatch({
          effects: setGhostTextEffect.of({ pos: head, text: suggestion }),
        });
      }
    } catch {
      // Quietly ignore aborted or offline ghost completion failures
    } finally {
      if (!silent) setCompleting(false);
      if (ghostAbortRef.current === controller) {
        ghostAbortRef.current = null;
      }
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

  const drawMinimapRef = useRef(drawMinimap);
  drawMinimapRef.current = drawMinimap;
  const triggerGhostRef = useRef(triggerGhostComplete);
  triggerGhostRef.current = triggerGhostComplete;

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
    setCursorCount(1);
    setTopLine(1);
    setLocalCursor({ line: 1, col: 1 });

    const openInlineFromSelection = (view: EditorView) => {
      const sel = view.state.selection.main;
      const start = view.state.doc.lineAt(sel.from).number;
      const end = view.state.doc.lineAt(sel.to).number;
      callbacksRef.current.onOpenInlineEdit(start, end);
      return true;
    };

    const ideKeymap = Prec.high(
      keymap.of([
        {
          key: "Mod-s",
          run: () => {
            if (latestPathRef.current) callbacksRef.current.onSave(latestPathRef.current);
            return true;
          },
        },
        {
          key: "Alt-k",
          run: openInlineFromSelection,
        },
        {
          key: "Mod-i",
          run: openInlineFromSelection,
        },
        {
          key: "Mod-d",
          run: (view) => addNextOccurrence(view),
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
      ]),
    );

    let rafId: number | null = null;
    const scheduleScrollAndMinimap = () => {
      if (rafId !== null) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = null;
        const live = viewRef.current;
        if (live) {
          try {
            const block = live.lineBlockAtHeight(Math.max(0, live.scrollDOM.scrollTop));
            const ln = live.state.doc.lineAt(block.from).number;
            setTopLine((prev) => (prev === ln ? prev : ln));
          } catch {
            // Ignore transient measurement errors while hidden
          }
        }
        drawMinimapRef.current();
      });
    };

    const state = EditorState.create({
      doc: tabContent,
      extensions: [
        basicSetup,
        EditorState.allowMultipleSelections.of(true),
        EditorView.clickAddsSelectionRange.of((event) => event.altKey),
        ideEditorTheme,
        syntaxHighlightExtension(tabLang),
        diagnosticsField,
        ghostTextField,
        Prec.high(ghostTextKeymap(() => void triggerGhostRef.current(false))),
        ideKeymap,
        EditorView.updateListener.of((update) => {
          const hasGhostSet = update.transactions.some((tr) =>
            tr.effects.some((e) => e.is(setGhostTextEffect)),
          );
          if (update.docChanged) {
            if (ghostDebounceRef.current !== null) {
              window.clearTimeout(ghostDebounceRef.current);
              ghostDebounceRef.current = null;
            }
            if (!hasGhostSet) {
              ghostAbortRef.current?.abort();
              ghostAbortRef.current = null;
              ghostGenRef.current += 1;
            }
            if (latestPathRef.current) {
              callbacksRef.current.onChangeContent(
                latestPathRef.current,
                update.state.doc.toString(),
              );
            }
            const isUserInput = update.transactions.some((tr) => tr.isUserEvent("input"));
            if (
              isUserInput &&
              callbacksRef.current.onRequestComplete &&
              !inlineOpenRef.current &&
              update.state.selection.ranges.length === 1 &&
              update.state.doc.length > 0
            ) {
              ghostDebounceRef.current = window.setTimeout(() => {
                ghostDebounceRef.current = null;
                void triggerGhostRef.current(true);
              }, 650);
            }
          } else if (update.selectionSet && !hasGhostSet) {
            if (ghostDebounceRef.current !== null) {
              window.clearTimeout(ghostDebounceRef.current);
              ghostDebounceRef.current = null;
            }
            ghostAbortRef.current?.abort();
            ghostAbortRef.current = null;
            ghostGenRef.current += 1;
          }

          if (update.selectionSet || update.docChanged) {
            const count = update.state.selection.ranges.length;
            setCursorCount((prev) => (prev === count ? prev : count));
            const sel = update.state.selection.main;
            const headLine = update.state.doc.lineAt(sel.head);
            const col = sel.head - headLine.from + 1;
            const startLine = update.state.doc.lineAt(sel.from).number;
            const endLine = update.state.doc.lineAt(sel.to).number;
            setLocalCursor({ line: headLine.number, col });
            callbacksRef.current.onCursorChange(headLine.number, col, startLine, endLine);
          }

          if (update.docChanged || update.geometryChanged || update.viewportChanged) {
            scheduleScrollAndMinimap();
          }
        }),
      ],
    });

    const view = new EditorView({ state, parent });
    viewRef.current = view;
    setMountedPath(tabPath);

    const scroller = view.scrollDOM;
    scroller.addEventListener("scroll", scheduleScrollAndMinimap, { passive: true });
    let resizeObserver: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      resizeObserver = new ResizeObserver(() => scheduleScrollAndMinimap());
      resizeObserver.observe(parent);
    }
    scheduleScrollAndMinimap();

    return () => {
      if (ghostDebounceRef.current !== null) {
        window.clearTimeout(ghostDebounceRef.current);
        ghostDebounceRef.current = null;
      }
      ghostAbortRef.current?.abort();
      ghostAbortRef.current = null;
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId);
        rafId = null;
      }
      scroller.removeEventListener("scroll", scheduleScrollAndMinimap);
      resizeObserver?.disconnect();
      view.destroy();
      viewRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tabPath, tabLang, viewMode]);

  // Keep canvas minimap synchronized whenever content, visibility, or mount changes
  useEffect(() => {
    drawMinimap();
  }, [drawMinimap, mountedPath]);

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

  const pathSegments = tab.path.split("/").filter(Boolean);

  return (
    <div className="code-editor-surface">
      {/* Unified Path + AST Scope Breadcrumbs */}
      <div className="code-breadcrumb code-editor-breadcrumbs mono muted" data-editor-breadcrumbs="">
        <span className="code-breadcrumbs-trail">
          {pathSegments.map((seg, idx) => (
            <span key={`${seg}-${idx}`} className="code-breadcrumb-node">
              {idx > 0 ? <span className="code-breadcrumb-sep">/</span> : null}
              <span>{seg}</span>
            </span>
          ))}
          {viewMode === "code"
            ? breadcrumbScopes.map((scope) => (
                <span key={`${scope.name}-${scope.startLine}`} className="code-breadcrumb-node">
                  <span className="code-breadcrumb-sep">›</span>
                  <button
                    type="button"
                    className="code-breadcrumb-seg"
                    title={`${scope.kind} ${scope.name} (L${scope.startLine}–${scope.endLine})`}
                    onClick={() => jumpToLineLocal(scope.startLine)}
                  >
                    {scope.name}
                  </button>
                </span>
              ))
            : null}
        </span>
        <span className="code-breadcrumb-pos">
          {tab.language} ·{" "}
          {viewMode === "code" ? `Ln ${activeCursorLine}, Col ${activeCursorCol}` : "Diff"}
        </span>
      </div>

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
              title="Trigger inline Ghost-Text AI completion (Alt+], Tab to accept, Cmd/Alt+Right word)"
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
          <button
            type="button"
            className="code-mini-btn"
            data-trigger-multicursor=""
            title="Add next matching occurrence to selection (Ctrl/Cmd+D or Alt+Click)"
            onClick={() => {
              const view = viewRef.current;
              if (view) {
                view.focus();
                addNextOccurrence(view);
              }
            }}
          >
            Multi (Ctrl+D)
          </button>
          <button
            type="button"
            className={`code-mini-btn ${minimapOpen ? "is-on" : ""}`}
            data-toggle-minimap=""
            title="Toggle syntax-colored canvas minimap"
            onClick={() => setMinimapOpen((v) => !v)}
          >
            Minimap
          </button>
          {cursorCount > 1 ? (
            <span className="code-cursor-pill mono" data-editor-cursors={cursorCount}>
              {cursorCount} cursors
            </span>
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
          {inlineBusy && !inlineProposal && inlineStreamText ? (
            <pre className="code-inline-streaming mono" data-inline-edit-streaming="">
              {inlineStreamText}
            </pre>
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

      {viewMode === "code" && stickyScopes.length > 0 ? (
        <div className="code-sticky-scroll" data-editor-sticky-scroll="">
          {stickyScopes.map((scope) => (
            <button
              key={`${scope.name}-${scope.startLine}`}
              type="button"
              className="code-sticky-row mono"
              data-sticky-scope={scope.name}
              title={`Jump to ${scope.kind} ${scope.name} at line ${scope.startLine}`}
              onClick={() => jumpToLineLocal(scope.startLine)}
            >
              <span className="code-sticky-ln muted">{scope.startLine}</span>
              <span className="code-sticky-header">{scope.header}</span>
            </button>
          ))}
        </div>
      ) : null}

      {viewMode === "code" ? (
        <div className="code-editor-body">
          <div ref={hostRef} className="code-cm-host" data-code-editor-host={tab.path} />
          {minimapOpen ? (
            <div className="code-minimap-wrap" data-minimap-wrap="">
              <canvas
                ref={minimapRef}
                className="code-minimap-canvas"
                data-editor-minimap=""
                onPointerDown={(event) => {
                  event.currentTarget.setPointerCapture(event.pointerId);
                  scrubMinimapAtClientY(event.clientY);
                }}
                onPointerMove={(event) => {
                  if ((event.buttons & 1) === 1) {
                    scrubMinimapAtClientY(event.clientY);
                  }
                }}
              />
            </div>
          ) : null}
        </div>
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
