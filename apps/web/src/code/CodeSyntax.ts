import { RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
  keymap,
} from "@codemirror/view";

export interface EditorDiagnostic {
  path: string;
  line: number;
  column: number;
  severity: "error" | "warning" | string;
  message: string;
  source: string;
}

// ============================================================================
// 1. Zero-Dependency Multi-Language Syntax Highlighter (60fps ViewPlugin)
// ============================================================================

const RUST_KW = new Set([
  "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
  "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
  "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
  "trait", "true", "type", "unsafe", "use", "where", "while",
]);

const TS_KW = new Set([
  "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "default",
  "delete", "do", "else", "enum", "export", "extends", "false", "finally", "for", "from",
  "function", "if", "implements", "import", "in", "instanceof", "interface", "let", "new",
  "null", "of", "private", "protected", "public", "readonly", "return", "static", "super",
  "switch", "this", "throw", "true", "try", "type", "typeof", "undefined", "var", "void",
  "while", "yield",
]);

const PY_KW = new Set([
  "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
  "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import",
  "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return",
  "True", "try", "while", "with", "yield",
]);

const GO_KW = new Set([
  "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough",
  "false", "for", "func", "go", "goto", "if", "import", "interface", "map", "nil",
  "package", "range", "return", "select", "struct", "switch", "true", "type", "var",
]);

const SH_KW = new Set([
  "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "case", "esac",
  "function", "return", "export", "local", "true", "false",
]);

function keywordsFor(lang: string): Set<string> {
  switch (lang) {
    case "rust":
      return RUST_KW;
    case "typescript":
    case "javascript":
      return TS_KW;
    case "python":
      return PY_KW;
    case "go":
      return GO_KW;
    case "shell":
      return SH_KW;
    default:
      return TS_KW;
  }
}

const decoComment = Decoration.mark({ class: "cm-tok-comment" });
const decoString = Decoration.mark({ class: "cm-tok-string" });
const decoNumber = Decoration.mark({ class: "cm-tok-number" });
const decoKeyword = Decoration.mark({ class: "cm-tok-keyword" });
const decoType = Decoration.mark({ class: "cm-tok-type" });
const decoFn = Decoration.mark({ class: "cm-tok-fn" });
const decoAttr = Decoration.mark({ class: "cm-tok-attr" });

export interface SyntaxSpan {
  text: string;
  cls: string | null;
}

export function langFromPath(filePath?: string): string {
  if (!filePath) return "plaintext";
  const lower = filePath.toLowerCase();
  if (lower.endsWith(".rs")) return "rust";
  if (
    lower.endsWith(".ts") ||
    lower.endsWith(".tsx") ||
    lower.endsWith(".js") ||
    lower.endsWith(".jsx") ||
    lower.endsWith(".mjs") ||
    lower.endsWith(".cjs") ||
    lower.endsWith(".mts")
  ) {
    return "typescript";
  }
  if (lower.endsWith(".py")) return "python";
  if (lower.endsWith(".go")) return "go";
  if (lower.endsWith(".sh") || lower.endsWith(".bash") || lower.endsWith(".zsh")) return "shell";
  if (lower.endsWith(".md") || lower.endsWith(".mdx")) return "markdown";
  if (lower.endsWith(".toml")) return "toml";
  if (lower.endsWith(".yml") || lower.endsWith(".yaml")) return "yaml";
  if (lower.endsWith(".json") || lower.endsWith(".jsonc")) return "json";
  return "plaintext";
}

function pushSpan(out: SyntaxSpan[], text: string, cls: string | null) {
  if (!text) return;
  const prev = out[out.length - 1];
  if (prev && prev.cls === cls) {
    prev.text += text;
  } else {
    out.push({ text, cls });
  }
}

export function tokenizeLine(text: string, lang: string): SyntaxSpan[] {
  if (!text) return [];
  if (lang === "plaintext") return [{ text, cls: null }];

  const out: SyntaxSpan[] = [];
  if (lang === "markdown" && /^#{1,6}\s/.test(text)) {
    return [{ text, cls: "cm-tok-keyword" }];
  }

  const kws = keywordsFor(lang);
  const hashComment = lang === "python" || lang === "shell" || lang === "toml" || lang === "yaml";
  const slashComment = !hashComment && lang !== "markdown" && lang !== "html" && lang !== "json";
  let i = 0;

  while (i < text.length) {
    const ch = text[i];

    // Line comments
    if (slashComment && ch === "/" && text[i + 1] === "/") {
      pushSpan(out, text.slice(i), "cm-tok-comment");
      break;
    }
    if (hashComment && ch === "#") {
      pushSpan(out, text.slice(i), "cm-tok-comment");
      break;
    }

    // Rust attributes (#[...]) / decorators (@...)
    if (
      (lang === "rust" && ch === "#" && text[i + 1] === "[") ||
      (lang !== "json" && ch === "@" && /[A-Za-z_]/.test(text[i + 1] || ""))
    ) {
      let end = i + 1;
      if (ch === "#") {
        while (end < text.length && text[end] !== "]") end += 1;
        if (end < text.length) end += 1;
      } else {
        while (end < text.length && /[A-Za-z0-9_.]/.test(text[end])) end += 1;
      }
      pushSpan(out, text.slice(i, end), "cm-tok-attr");
      i = end;
      continue;
    }

    // Strings
    if (ch === '"' || ch === "'" || ch === "`") {
      const quote = ch;
      if (lang === "rust" && quote === "'" && /[a-z_]/.test(text[i + 1] || "") && text[i + 2] !== "'") {
        let end = i + 1;
        while (end < text.length && /[A-Za-z0-9_]/.test(text[end])) end += 1;
        pushSpan(out, text.slice(i, end), "cm-tok-attr");
        i = end;
        continue;
      }
      let end = i + 1;
      while (end < text.length) {
        if (text[end] === "\\") {
          end += 2;
          continue;
        }
        if (text[end] === quote) {
          end += 1;
          break;
        }
        end += 1;
      }
      const sliceEnd = Math.min(end, text.length);
      let isJsonKey = false;
      if (lang === "json" && quote === '"') {
        let look = sliceEnd;
        while (look < text.length && text[look] === " ") look += 1;
        isJsonKey = text[look] === ":";
      }
      pushSpan(out, text.slice(i, sliceEnd), isJsonKey ? "cm-tok-attr" : "cm-tok-string");
      i = end;
      continue;
    }

    // Numbers
    if (/[0-9]/.test(ch) && (i === 0 || !/[A-Za-z0-9_$]/.test(text[i - 1]))) {
      let end = i + 1;
      while (end < text.length && /[0-9a-fA-FxXoObB_.]/.test(text[end])) end += 1;
      pushSpan(out, text.slice(i, end), "cm-tok-number");
      i = end;
      continue;
    }

    // Identifiers, keywords, types, functions
    if (/[A-Za-z_$]/.test(ch)) {
      let end = i + 1;
      while (end < text.length && /[A-Za-z0-9_$]/.test(text[end])) end += 1;
      const word = text.slice(i, end);
      const nextCh = text[end];
      if (lang === "json" && (word === "true" || word === "false" || word === "null")) {
        pushSpan(out, word, "cm-tok-keyword");
      } else if (kws.has(word)) {
        pushSpan(out, word, "cm-tok-keyword");
      } else if (lang === "rust" && nextCh === "!") {
        pushSpan(out, text.slice(i, end + 1), "cm-tok-attr");
        i = end + 1;
        continue;
      } else if (nextCh === "(") {
        pushSpan(out, word, "cm-tok-fn");
      } else if (
        /^[A-Z][A-Za-z0-9_]*$/.test(word) ||
        /^(i8|i16|i32|i64|i128|isize|u8|u16|u32|u64|u128|usize|f32|f64|bool|str|String|Vec|Option|Result|Box|Arc|Mutex|Promise|Record|Set|Map)$/.test(
          word,
        )
      ) {
        pushSpan(out, word, "cm-tok-type");
      } else {
        pushSpan(out, word, null);
      }
      i = end;
      continue;
    }

    pushSpan(out, ch, null);
    i += 1;
  }

  return out;
}

const TOKEN_DECORATIONS: Record<string, Decoration> = {
  "cm-tok-comment": decoComment,
  "cm-tok-string": decoString,
  "cm-tok-number": decoNumber,
  "cm-tok-keyword": decoKeyword,
  "cm-tok-type": decoType,
  "cm-tok-fn": decoFn,
  "cm-tok-attr": decoAttr,
};

function tokenizeVisible(view: EditorView, lang: string): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();

  for (const { from, to } of view.visibleRanges) {
    let pos = from;
    while (pos <= to) {
      const line = view.state.doc.lineAt(pos);
      const spans = tokenizeLine(line.text, lang);
      let offset = line.from;
      for (const span of spans) {
        if (span.cls && TOKEN_DECORATIONS[span.cls]) {
          builder.add(offset, offset + span.text.length, TOKEN_DECORATIONS[span.cls]);
        }
        offset += span.text.length;
      }
      pos = line.to + 1;
    }
  }
  return builder.finish();
}

export function syntaxHighlightExtension(lang: string) {
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      constructor(view: EditorView) {
        this.decorations = tokenizeVisible(view, lang);
      }
      update(update: ViewUpdate) {
        if (update.docChanged || update.viewportChanged) {
          this.decorations = tokenizeVisible(update.view, lang);
        }
      }
    },
    { decorations: (v) => v.decorations },
  );
}

// ============================================================================
// 2. Live LSP / Compiler Diagnostic Squiggles
// ============================================================================

export const setDiagnosticsEffect = StateEffect.define<EditorDiagnostic[]>();

export const diagnosticsField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(decos, tr) {
    let next = decos.map(tr.changes);
    for (const eff of tr.effects) {
      if (eff.is(setDiagnosticsEffect)) {
        const builder = new RangeSetBuilder<Decoration>();
        const sorted = [...eff.value].sort((a, b) => a.line - b.line || a.column - b.column);
        for (const d of sorted) {
          if (d.line < 1 || d.line > tr.state.doc.lines) continue;
          const line = tr.state.doc.line(d.line);
          const start = Math.min(line.from + Math.max(0, d.column - 1), line.to);
          const end = line.to > start ? line.to : line.from;
          if (end > start) {
            builder.add(
              start,
              end,
              Decoration.mark({
                class: d.severity === "warning" ? "cm-diag-warn" : "cm-diag-error",
                attributes: { title: `${d.source}: ${d.message}` },
              }),
            );
          }
        }
        next = builder.finish();
      }
    }
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

// ============================================================================
// 3. Inline Ghost-Text Tab Autocomplete (Cursor-Style)
// ============================================================================

export const setGhostTextEffect = StateEffect.define<{ pos: number; text: string } | null>();

class GhostTextWidget extends WidgetType {
  constructor(readonly text: string) {
    super();
  }
  eq(other: GhostTextWidget) {
    return other.text === this.text;
  }
  toDOM() {
    const wrap = document.createElement("span");
    wrap.className = "cm-ghost-text";
    wrap.setAttribute("data-ghost-text", "");
    wrap.textContent = this.text;
    const hint = document.createElement("span");
    hint.className = "cm-ghost-hint";
    hint.textContent = "Tab · ⌘→";
    wrap.appendChild(hint);
    return wrap;
  }
  ignoreEvent() {
    return true;
  }
}

export function takeNextGhostWord(text: string): string {
  if (!text) return "";
  const match = text.match(/^(?:\r?\n[ \t]*|[ \t]*(?:[A-Za-z0-9_]+|[^\sA-Za-z0-9_]+)|[ \t]+)/);
  return match ? match[0] : text.slice(0, 1);
}

export const ghostTextField = StateField.define<{ pos: number; text: string } | null>({
  create: () => null,
  update(value, tr) {
    if (tr.docChanged || tr.selection) {
      value = null;
    }
    for (const eff of tr.effects) {
      if (eff.is(setGhostTextEffect)) {
        value = eff.value;
      }
    }
    return value;
  },
  provide: (f) =>
    EditorView.decorations.from(f, (val) => {
      if (!val || !val.text) return Decoration.none;
      return Decoration.set([
        Decoration.widget({
          widget: new GhostTextWidget(val.text),
          side: 1,
        }).range(val.pos),
      ]);
    }),
});

function acceptNextGhostWord(view: EditorView): boolean {
  const ghost = view.state.field(ghostTextField, false);
  if (!ghost || !ghost.text) return false;
  const word = takeNextGhostWord(ghost.text);
  if (!word) return false;
  const rest = ghost.text.slice(word.length);
  const nextPos = ghost.pos + word.length;
  view.dispatch({
    changes: { from: ghost.pos, to: ghost.pos, insert: word },
    selection: { anchor: nextPos },
    effects: setGhostTextEffect.of(rest ? { pos: nextPos, text: rest } : null),
  });
  return true;
}

export function ghostTextKeymap(onTriggerComplete: () => void) {
  return keymap.of([
    {
      key: "Tab",
      run(view) {
        const ghost = view.state.field(ghostTextField, false);
        if (!ghost || !ghost.text) return false;
        view.dispatch({
          changes: { from: ghost.pos, to: ghost.pos, insert: ghost.text },
          selection: { anchor: ghost.pos + ghost.text.length },
          effects: setGhostTextEffect.of(null),
        });
        return true;
      },
    },
    {
      key: "Mod-ArrowRight",
      run: acceptNextGhostWord,
    },
    {
      key: "Alt-ArrowRight",
      run: acceptNextGhostWord,
    },
    {
      key: "Escape",
      run(view) {
        const ghost = view.state.field(ghostTextField, false);
        if (!ghost) return false;
        view.dispatch({ effects: setGhostTextEffect.of(null) });
        return true;
      },
    },
    {
      key: "Alt-]",
      run() {
        onTriggerComplete();
        return true;
      },
    },
  ]);
}
