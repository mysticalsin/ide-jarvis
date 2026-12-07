import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { langFromPath, tokenizeLine } from "./CodeSyntax";

export interface DiffCodeLine {
  kind: "add" | "del" | "ctx" | "meta";
  oldLine: number | null;
  newLine: number | null;
  sigil: string;
  code: string;
  raw: string;
}

export interface DiffHunk {
  flatIndex: number;
  header: string;
  patch: string;
  lines: DiffCodeLine[];
}

export interface ParsedDiffFile {
  path: string;
  additions: number;
  deletions: number;
  hunks: DiffHunk[];
  preamble: string[];
}

export interface SplitDiffRow {
  left: DiffCodeLine | null;
  right: DiffCodeLine | null;
}

const DIFF_MODE_STORAGE_KEY = "jarvis.diff.mode";

function readInitialDiffMode(): "unified" | "split" {
  try {
    const saved = window.localStorage.getItem(DIFF_MODE_STORAGE_KEY);
    if (saved === "split" || saved === "unified") return saved;
  } catch {
    // Ignore storage unavailability
  }
  return "unified";
}

function stripDiffPrefix(raw: string): string {
  const cleaned = raw.trim().replace(/^"(.*)"$/, "$1");
  if (cleaned.startsWith("a/") || cleaned.startsWith("b/")) return cleaned.slice(2);
  return cleaned;
}

export function parseStructuredDiff(diff: string, defaultPath?: string): ParsedDiffFile[] {
  if (!diff.trim()) return [];
  const rawLines = diff.split("\n");
  const files: ParsedDiffFile[] = [];
  let currentFile: ParsedDiffFile | null = null;
  let currentHunk: DiffHunk | null = null;
  let oldNum = 0;
  let newNum = 0;
  let pendingOldPath: string | null = null;
  let flatHunkCounter = 0;

  const ensureFile = (hintPath?: string) => {
    if (!currentFile) {
      currentFile = {
        path: hintPath || defaultPath || "changes",
        additions: 0,
        deletions: 0,
        hunks: [],
        preamble: [],
      };
      files.push(currentFile);
    }
    return currentFile;
  };

  for (let i = 0; i < rawLines.length; i += 1) {
    const raw = rawLines[i];

    if (raw.startsWith("diff --git ")) {
      currentHunk = null;
      pendingOldPath = null;
      const m = /^diff --git (\S+) (\S+)$/.exec(raw.trim());
      const path = m ? stripDiffPrefix(m[2]) : defaultPath || "changes";
      currentFile = {
        path,
        additions: 0,
        deletions: 0,
        hunks: [],
        preamble: [raw],
      };
      files.push(currentFile);
      continue;
    }

    if (raw.startsWith("index ") || raw.startsWith("new file mode") || raw.startsWith("deleted file mode")) {
      ensureFile().preamble.push(raw);
      continue;
    }

    if (raw.startsWith("--- ")) {
      const candidate = stripDiffPrefix(raw.slice(4));
      if (!currentFile || currentHunk !== null) {
        pendingOldPath = candidate === "/dev/null" ? null : candidate;
        currentFile = {
          path: pendingOldPath || defaultPath || "changes",
          additions: 0,
          deletions: 0,
          hunks: [],
          preamble: [raw],
        };
        files.push(currentFile);
        currentHunk = null;
      } else {
        currentFile.preamble.push(raw);
        if (candidate !== "/dev/null") pendingOldPath = candidate;
      }
      continue;
    }

    if (raw.startsWith("+++ ")) {
      const candidate = stripDiffPrefix(raw.slice(4));
      const file = ensureFile(candidate === "/dev/null" ? pendingOldPath ?? undefined : candidate);
      file.preamble.push(raw);
      if (candidate !== "/dev/null") {
        file.path = candidate;
      } else if (pendingOldPath) {
        file.path = pendingOldPath;
      }
      continue;
    }

    if (raw.startsWith("@@")) {
      const file = ensureFile();
      const m = /@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(raw);
      if (m) {
        oldNum = Number(m[1]);
        newNum = Number(m[2]);
      }
      currentHunk = {
        flatIndex: flatHunkCounter,
        header: raw,
        patch: raw,
        lines: [],
      };
      flatHunkCounter += 1;
      file.hunks.push(currentHunk);
      continue;
    }

    if (!currentHunk) {
      if (raw.trim()) {
        ensureFile().preamble.push(raw);
      }
      continue;
    }

    if (i === rawLines.length - 1 && raw === "") {
      continue;
    }

    const file = ensureFile();
    currentHunk.patch += `\n${raw}`;

    if (raw.startsWith("\\ No newline")) {
      currentHunk.lines.push({
        kind: "meta",
        oldLine: null,
        newLine: null,
        sigil: "",
        code: raw,
        raw,
      });
    } else if (raw.startsWith("+")) {
      file.additions += 1;
      currentHunk.lines.push({
        kind: "add",
        oldLine: null,
        newLine: newNum || null,
        sigil: "+",
        code: raw.slice(1),
        raw,
      });
      if (newNum > 0) newNum += 1;
    } else if (raw.startsWith("-")) {
      file.deletions += 1;
      currentHunk.lines.push({
        kind: "del",
        oldLine: oldNum || null,
        newLine: null,
        sigil: "-",
        code: raw.slice(1),
        raw,
      });
      if (oldNum > 0) oldNum += 1;
    } else {
      const code = raw.startsWith(" ") ? raw.slice(1) : raw;
      currentHunk.lines.push({
        kind: "ctx",
        oldLine: oldNum > 0 ? oldNum : null,
        newLine: newNum > 0 ? newNum : null,
        sigil: raw.startsWith(" ") ? " " : "",
        code,
        raw,
      });
      if (oldNum > 0) oldNum += 1;
      if (newNum > 0) newNum += 1;
    }
  }

  return files;
}

export function buildSplitRows(lines: DiffCodeLine[]): SplitDiffRow[] {
  const rows: SplitDiffRow[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.kind === "ctx" || line.kind === "meta") {
      rows.push({ left: line, right: line.kind === "meta" ? null : line });
      i += 1;
      continue;
    }
    const dels: DiffCodeLine[] = [];
    const adds: DiffCodeLine[] = [];
    while (i < lines.length && lines[i].kind === "del") {
      dels.push(lines[i]);
      i += 1;
    }
    while (i < lines.length && lines[i].kind === "add") {
      adds.push(lines[i]);
      i += 1;
    }
    const count = Math.max(dels.length, adds.length);
    for (let k = 0; k < count; k += 1) {
      rows.push({
        left: dels[k] ?? null,
        right: adds[k] ?? null,
      });
    }
  }
  return rows;
}

function SyntaxCode({ code, lang }: { code: string; lang: string }) {
  const spans = useMemo(() => tokenizeLine(code, lang), [code, lang]);
  if (spans.length === 0) return <span> </span>;
  return (
    <Fragment>
      {spans.map((span, idx) =>
        span.cls ? (
          <span key={idx} className={span.cls}>
            {span.text}
          </span>
        ) : (
          <Fragment key={idx}>{span.text}</Fragment>
        ),
      )}
    </Fragment>
  );
}

export function DiffView({
  diff,
  emptyMessage,
  dataAttr,
  dataValue,
  defaultPath,
  compact = false,
  onRevertHunk,
  onAcceptHunk,
}: {
  diff: string;
  emptyMessage: string;
  dataAttr?: "thr" | "code";
  dataValue?: string;
  defaultPath?: string;
  compact?: boolean;
  onRevertHunk?: (path: string, hunkPatch: string) => Promise<void>;
  onAcceptHunk?: (path: string, hunkPatch: string, hunkIndex: number) => void;
}) {
  const [mode, setMode] = useState<"unified" | "split">(readInitialDiffMode);
  const [treeOpen, setTreeOpen] = useState(!compact);
  const [collapsedFiles, setCollapsedFiles] = useState<Set<string>>(() => new Set());
  const [selectedFile, setSelectedFile] = useState<string | null>(null);
  const [acceptedHunks, setAcceptedHunks] = useState<Set<number>>(() => new Set());
  const [busyHunk, setBusyHunk] = useState<number | null>(null);
  const [flashHunk, setFlashHunk] = useState<{ idx: number; kind: "accept" | "reject" } | null>(
    null,
  );

  const fileRefs = useRef<Map<string, HTMLElement>>(new Map());
  const files = useMemo(
    () => parseStructuredDiff(diff, defaultPath || dataValue),
    [diff, defaultPath, dataValue],
  );

  useEffect(() => {
    setCollapsedFiles(new Set());
    setAcceptedHunks(new Set());
    setSelectedFile(files[0]?.path ?? null);
  }, [diff]);

  const changeMode = (next: "unified" | "split") => {
    setMode(next);
    try {
      window.localStorage.setItem(DIFF_MODE_STORAGE_KEY, next);
    } catch {
      // Ignore storage error
    }
  };

  const triggerFlash = (idx: number, kind: "accept" | "reject") => {
    setFlashHunk({ idx, kind });
    window.setTimeout(() => {
      setFlashHunk((cur) => (cur?.idx === idx && cur.kind === kind ? null : cur));
    }, 650);
  };

  if (!diff.trim()) {
    return (
      <div
        className={dataAttr === "code" ? "code-diff-empty" : "thr-diff-empty"}
        data-thr-diff-empty={dataAttr === "thr" ? "" : undefined}
        data-code-diff-empty={dataAttr === "code" ? "" : undefined}
      >
        <p>{emptyMessage}</p>
      </div>
    );
  }

  const totalAdds = files.reduce((acc, f) => acc + f.additions, 0);
  const totalDels = files.reduce((acc, f) => acc + f.deletions, 0);
  const showTree = !compact && treeOpen && files.length > 0;

  return (
    <div
      className={`diff-view-shell mono ${compact ? "is-compact" : ""}`}
      data-thr-diff-view={dataAttr === "thr" ? "" : undefined}
      data-code-diff-view={dataAttr === "code" ? (dataValue ?? "") : undefined}
      data-diff-layout={mode}
    >
      <div className="diff-toolbar" data-diff-toolbar="">
        <div className="diff-toolbar-left">
          {!compact && files.length > 0 ? (
            <button
              type="button"
              className={`code-mini-btn ${showTree ? "is-on" : ""}`}
              data-diff-tree-toggle=""
              onClick={() => setTreeOpen((v) => !v)}
            >
              Files ({files.length})
            </button>
          ) : null}
          <span className="diff-totals muted">
            <em className="add">+{totalAdds}</em> <em className="del">-{totalDels}</em>
          </span>
        </div>
        <div className="code-mode-seg diff-mode-seg" role="group" aria-label="Diff layout">
          <button
            type="button"
            className={mode === "unified" ? "is-active" : ""}
            data-diff-mode-toggle="unified"
            onClick={() => changeMode("unified")}
          >
            Unified
          </button>
          <button
            type="button"
            className={mode === "split" ? "is-active" : ""}
            data-diff-mode-toggle="split"
            onClick={() => changeMode("split")}
          >
            Split
          </button>
        </div>
      </div>

      <div className={`diff-body-wrap ${showTree ? "has-tree" : ""}`}>
        {showTree ? (
          <aside className="diff-file-tree" data-diff-file-tree="" aria-label="Changed files">
            {files.map((file) => {
              const active = selectedFile === file.path;
              return (
                <button
                  key={file.path}
                  type="button"
                  className={`diff-tree-item ${active ? "is-active" : ""}`}
                  data-diff-tree-file={file.path}
                  title={file.path}
                  onClick={() => {
                    setSelectedFile(file.path);
                    setCollapsedFiles((prev) => {
                      if (!prev.has(file.path)) return prev;
                      const next = new Set(prev);
                      next.delete(file.path);
                      return next;
                    });
                    fileRefs.current
                      .get(file.path)
                      ?.scrollIntoView({ block: "nearest", behavior: "auto" });
                  }}
                >
                  <span className="diff-tree-name">{file.path}</span>
                  <span className="diff-tree-counts">
                    {file.additions > 0 ? <em className="add">+{file.additions}</em> : null}
                    {file.deletions > 0 ? <em className="del">-{file.deletions}</em> : null}
                  </span>
                </button>
              );
            })}
          </aside>
        ) : null}

        <div className="code-diff-view diff-files-scroll">
          {files.map((file) => {
            const collapsed = collapsedFiles.has(file.path);
            const lang = langFromPath(file.path);
            return (
              <section
                key={file.path}
                ref={(el) => {
                  if (el) fileRefs.current.set(file.path, el);
                  else fileRefs.current.delete(file.path);
                }}
                className="diff-file-section"
                data-diff-file={file.path}
                data-collapsed={collapsed ? "yes" : "no"}
              >
                <header className="diff-file-header">
                  <button
                    type="button"
                    className="diff-file-toggle"
                    data-diff-file-toggle={file.path}
                    aria-expanded={!collapsed}
                    onClick={() =>
                      setCollapsedFiles((prev) => {
                        const next = new Set(prev);
                        if (next.has(file.path)) next.delete(file.path);
                        else next.add(file.path);
                        return next;
                      })
                    }
                  >
                    <span className="diff-chevron" aria-hidden="true">
                      {collapsed ? "▸" : "▾"}
                    </span>
                    <span className="diff-file-path">{file.path}</span>
                    <span className="diff-file-stats">
                      {file.additions > 0 ? <em className="add">+{file.additions}</em> : null}
                      {file.deletions > 0 ? <em className="del">-{file.deletions}</em> : null}
                    </span>
                  </button>
                </header>

                {!collapsed ? (
                  <div className="diff-file-hunks">
                    {file.hunks.map((hunk) => {
                      const isAccepted = acceptedHunks.has(hunk.flatIndex);
                      const flash = flashHunk?.idx === hunk.flatIndex ? flashHunk.kind : null;
                      return (
                        <div
                          key={`${file.path}-${hunk.flatIndex}`}
                          className={`diff-hunk-block ${isAccepted ? "is-accepted" : ""} ${
                            flash === "accept"
                              ? "is-hunk-flash-accept"
                              : flash === "reject"
                                ? "is-hunk-flash-reject"
                                : ""
                          }`}
                          data-diff-hunk-index={hunk.flatIndex}
                        >
                          <div className="code-diff-line diff-hunk diff-hunk-bar">
                            <span className="diff-hunk-header-text">{hunk.header}</span>
                            {!compact ? (
                              <span className="diff-hunk-actions">
                                <button
                                  type="button"
                                  className={`code-mini-btn diff-hunk-accept ${isAccepted ? "is-on" : ""}`}
                                  data-accept-hunk={hunk.flatIndex}
                                  disabled={busyHunk === hunk.flatIndex}
                                  onClick={() => {
                                    setAcceptedHunks((prev) => {
                                      const next = new Set(prev);
                                      next.add(hunk.flatIndex);
                                      return next;
                                    });
                                    triggerFlash(hunk.flatIndex, "accept");
                                    onAcceptHunk?.(file.path, hunk.patch, hunk.flatIndex);
                                  }}
                                >
                                  {isAccepted ? "✓ Accepted" : "Accept"}
                                </button>
                                {onRevertHunk ? (
                                  <button
                                    type="button"
                                    className="code-mini-btn diff-hunk-reject"
                                    data-revert-hunk={hunk.flatIndex}
                                    disabled={busyHunk === hunk.flatIndex}
                                    onClick={() => {
                                      triggerFlash(hunk.flatIndex, "reject");
                                      setBusyHunk(hunk.flatIndex);
                                      void onRevertHunk(file.path, hunk.patch).finally(() =>
                                        setBusyHunk(null),
                                      );
                                    }}
                                  >
                                    {busyHunk === hunk.flatIndex
                                      ? "Reverting…"
                                      : `Revert hunk #${hunk.flatIndex + 1}`}
                                  </button>
                                ) : null}
                              </span>
                            ) : null}
                          </div>

                          {mode === "unified" ? (
                            <div className="diff-unified-rows">
                              {hunk.lines.map((line, lIdx) => (
                                <div key={lIdx} className={`code-diff-line diff-${line.kind}`}>
                                  <span className="code-diff-ln" aria-hidden="true">
                                    {line.kind === "add"
                                      ? (line.newLine ?? "")
                                      : line.kind === "del"
                                        ? (line.oldLine ?? "")
                                        : line.kind === "ctx"
                                          ? (line.newLine ?? line.oldLine ?? "")
                                          : ""}
                                  </span>
                                  <span className="code-diff-code">
                                    {line.sigil ? (
                                      <span className="diff-sigil">{line.sigil}</span>
                                    ) : null}
                                    <SyntaxCode code={line.code} lang={lang} />
                                  </span>
                                </div>
                              ))}
                            </div>
                          ) : (
                            <div className="diff-split-rows">
                              {buildSplitRows(hunk.lines).map((pair, rIdx) => (
                                <div key={rIdx} className="diff-split-row">
                                  <div
                                    className={`diff-split-cell diff-${
                                      pair.left ? pair.left.kind : "empty"
                                    }`}
                                  >
                                    <span className="code-diff-ln" aria-hidden="true">
                                      {pair.left?.oldLine ?? ""}
                                    </span>
                                    <span className="code-diff-code">
                                      {pair.left ? (
                                        <>
                                          {pair.left.sigil ? (
                                            <span className="diff-sigil">{pair.left.sigil}</span>
                                          ) : null}
                                          <SyntaxCode code={pair.left.code} lang={lang} />
                                        </>
                                      ) : (
                                        " "
                                      )}
                                    </span>
                                  </div>
                                  <div
                                    className={`diff-split-cell diff-${
                                      pair.right ? pair.right.kind : "empty"
                                    }`}
                                  >
                                    <span className="code-diff-ln" aria-hidden="true">
                                      {pair.right?.newLine ?? ""}
                                    </span>
                                    <span className="code-diff-code">
                                      {pair.right ? (
                                        <>
                                          {pair.right.sigil ? (
                                            <span className="diff-sigil">{pair.right.sigil}</span>
                                          ) : null}
                                          <SyntaxCode code={pair.right.code} lang={lang} />
                                        </>
                                      ) : (
                                        " "
                                      )}
                                    </span>
                                  </div>
                                </div>
                              ))}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                ) : null}
              </section>
            );
          })}
        </div>
      </div>
    </div>
  );
}
