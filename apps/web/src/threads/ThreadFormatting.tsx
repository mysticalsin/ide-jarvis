import { Fragment, useState } from "react";

interface ParsedDiffLine {
  kind: "meta" | "hunk" | "add" | "del" | "ctx";
  oldLine: number | null;
  newLine: number | null;
  text: string;
}

export function parseUnifiedDiff(diff: string): ParsedDiffLine[] {
  const out: ParsedDiffLine[] = [];
  let oldNum = 0;
  let newNum = 0;

  for (const raw of diff.split("\n")) {
    if (raw.startsWith("+++") || raw.startsWith("---") || raw.startsWith("diff --git") || raw.startsWith("index ")) {
      out.push({ kind: "meta", oldLine: null, newLine: null, text: raw });
      continue;
    }
    if (raw.startsWith("@@")) {
      const m = /@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(raw);
      if (m) {
        oldNum = Number(m[1]);
        newNum = Number(m[2]);
      }
      out.push({ kind: "hunk", oldLine: null, newLine: null, text: raw });
      continue;
    }
    if (raw.startsWith("+")) {
      out.push({ kind: "add", oldLine: null, newLine: newNum || null, text: raw });
      if (newNum > 0) newNum += 1;
    } else if (raw.startsWith("-")) {
      out.push({ kind: "del", oldLine: oldNum || null, newLine: null, text: raw });
      if (oldNum > 0) oldNum += 1;
    } else {
      out.push({
        kind: "ctx",
        oldLine: oldNum > 0 ? oldNum : null,
        newLine: newNum > 0 ? newNum : null,
        text: raw,
      });
      if (oldNum > 0) oldNum += 1;
      if (newNum > 0) newNum += 1;
    }
  }
  return out;
}

export function ParsedDiffView({
  diff,
  emptyMessage,
  dataAttr,
  dataValue,
}: {
  diff: string;
  emptyMessage: string;
  dataAttr?: "thr" | "code";
  dataValue?: string;
}) {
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
  const rows = parseUnifiedDiff(diff);
  return (
    <div
      className="code-diff-view mono"
      data-thr-diff-view={dataAttr === "thr" ? "" : undefined}
      data-code-diff-view={dataAttr === "code" ? (dataValue ?? "") : undefined}
    >
      {rows.map((row, idx) => (
        <div key={idx} className={`code-diff-line diff-${row.kind}`}>
          <span className="code-diff-ln" aria-hidden="true">
            {row.kind === "add"
              ? row.newLine ?? ""
              : row.kind === "del"
                ? row.oldLine ?? ""
                : row.kind === "ctx"
                  ? row.newLine ?? row.oldLine ?? ""
                  : ""}
          </span>
          <span className="code-diff-code">{row.text || " "}</span>
        </div>
      ))}
    </div>
  );
}

function renderInlineMarkdown(text: string) {
  const parts = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return parts.map((part, i) => {
    if (part.startsWith("`") && part.endsWith("`") && part.length >= 2) {
      return (
        <code key={i} className="rich-inline-code mono">
          {part.slice(1, -1)}
        </code>
      );
    }
    if (part.startsWith("**") && part.endsWith("**") && part.length >= 4) {
      return <strong key={i}>{part.slice(2, -2)}</strong>;
    }
    return <Fragment key={i}>{part}</Fragment>;
  });
}

function FencedBlock({ lang, code }: { lang: string; code: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="rich-code-block">
      <div className="rich-code-head">
        <span className="mono">{lang || "code"}</span>
        <button
          type="button"
          className="rich-copy-btn"
          onClick={() => {
            void navigator.clipboard?.writeText(code).catch(() => {});
            setCopied(true);
            window.setTimeout(() => setCopied(false), 1600);
          }}
        >
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre className="mono">
        <code>{code}</code>
      </pre>
    </div>
  );
}

export function RichMessage({ text }: { text: string }) {
  const trimmed = text.trim();
  if (!trimmed) return null;

  const blocks: Array<
    | { type: "code"; lang: string; content: string }
    | { type: "prose"; lines: string[] }
  > = [];

  const lines = trimmed.split("\n");
  let i = 0;
  let proseBuf: string[] = [];

  const flushProse = () => {
    if (proseBuf.length > 0) {
      blocks.push({ type: "prose", lines: proseBuf });
      proseBuf = [];
    }
  };

  while (i < lines.length) {
    const line = lines[i];
    if (line.trim().startsWith("```")) {
      flushProse();
      const lang = line.trim().slice(3).trim();
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i += 1;
      }
      blocks.push({ type: "code", lang, content: codeLines.join("\n") });
      i += 1;
      continue;
    }
    proseBuf.push(line);
    i += 1;
  }
  flushProse();

  return (
    <div className="rich-msg">
      {blocks.map((block, bIdx) => {
        if (block.type === "code") {
          return <FencedBlock key={bIdx} lang={block.lang} code={block.content} />;
        }
        const items: Array<{ kind: "p" | "ul" | "ol" | "h"; lines: string[] }> = [];
        for (const rawLine of block.lines) {
          const t = rawLine.trim();
          if (!t) continue;
          if (/^#{1,3}\s+/.test(t)) {
            items.push({ kind: "h", lines: [t.replace(/^#{1,3}\s+/, "")] });
          } else if (/^[-*]\s+/.test(t)) {
            const prev = items[items.length - 1];
            const clean = t.replace(/^[-*]\s+/, "");
            if (prev?.kind === "ul") prev.lines.push(clean);
            else items.push({ kind: "ul", lines: [clean] });
          } else if (/^\d+\.\s+/.test(t)) {
            const prev = items[items.length - 1];
            const clean = t.replace(/^\d+\.\s+/, "");
            if (prev?.kind === "ol") prev.lines.push(clean);
            else items.push({ kind: "ol", lines: [clean] });
          } else {
            const prev = items[items.length - 1];
            if (prev?.kind === "p") prev.lines.push(rawLine);
            else items.push({ kind: "p", lines: [rawLine] });
          }
        }
        return (
          <Fragment key={bIdx}>
            {items.map((item, idx) => {
              if (item.kind === "h") {
                return (
                  <p key={idx} className="rich-heading">
                    {renderInlineMarkdown(item.lines[0])}
                  </p>
                );
              }
              if (item.kind === "ul") {
                return (
                  <ul key={idx} className="rich-list">
                    {item.lines.map((li, j) => (
                      <li key={j}>{renderInlineMarkdown(li)}</li>
                    ))}
                  </ul>
                );
              }
              if (item.kind === "ol") {
                return (
                  <ol key={idx} className="rich-list">
                    {item.lines.map((li, j) => (
                      <li key={j}>{renderInlineMarkdown(li)}</li>
                    ))}
                  </ol>
                );
              }
              return (
                <p key={idx} className="rich-para">
                  {renderInlineMarkdown(item.lines.join("\n"))}
                </p>
              );
            })}
          </Fragment>
        );
      })}
    </div>
  );
}

export function StudioIcon({
  name,
  size = 13,
}: {
  name: "branch" | "star" | "check" | "undo" | "close" | "sidebar" | "inspector" | "handoff" | "plus";
  size?: number;
}) {
  return (
    <svg
      viewBox="0 0 16 16"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth="1.45"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className="studio-svg-icon"
    >
      {name === "branch" ? (
        <>
          <circle cx="4.5" cy="3.5" r="1.5" />
          <circle cx="4.5" cy="12.5" r="1.5" />
          <circle cx="11.5" cy="5.5" r="1.5" />
          <path d="M4.5 5v6M11.5 7c0 2.5-2.5 3.5-7 3.5" />
        </>
      ) : name === "star" ? (
        <path d="m8 2.2 1.7 3.5 3.8.5-2.8 2.7.7 3.8L8 10.9l-3.4 1.8.7-3.8-2.8-2.7 3.8-.5L8 2.2Z" />
      ) : name === "check" ? (
        <path d="m3.5 8.2 3 3 6-6.5" />
      ) : name === "undo" ? (
        <>
          <path d="M3.5 6.5h6.2a3.3 3.3 0 1 1 0 6.6H7" />
          <path d="M6 4 3.5 6.5 6 9" />
        </>
      ) : name === "close" ? (
        <path d="m4.5 4.5 7 7m0-7-7 7" />
      ) : name === "sidebar" ? (
        <>
          <rect x="2" y="2.5" width="12" height="11" rx="1.6" />
          <path d="M5.8 2.5v11" />
        </>
      ) : name === "inspector" ? (
        <>
          <rect x="2" y="2.5" width="12" height="11" rx="1.6" />
          <path d="M10.2 2.5v11" />
        </>
      ) : name === "handoff" ? (
        <>
          <path d="M3 5.5h10m-2.5-2.5L13 5.5 10.5 8" />
          <path d="M13 10.5H3m2.5-2.5L3 10.5 5.5 13" />
        </>
      ) : (
        <path d="M8 3.2v9.6M3.2 8h9.6" />
      )}
    </svg>
  );
}
