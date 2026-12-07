/**
 * Zero-dependency document symbol outline extractor for Sticky Scroll and
 * editor Breadcrumbs across Rust, TypeScript/JavaScript, Python, and Go.
 */

export interface EditorScope {
  name: string;
  kind: "fn" | "class" | "struct" | "impl" | "enum" | "trait" | "interface" | "type" | "namespace";
  startLine: number;
  endLine: number;
  header: string;
}

const CONTROL_WORDS = new Set([
  "if",
  "else",
  "for",
  "while",
  "switch",
  "catch",
  "match",
  "loop",
  "return",
  "typeof",
  "await",
  "synchronized",
  "using",
]);

function stripCommentsAndStrings(line: string, inBlockComment: boolean): { clean: string; inBlock: boolean } {
  let out = "";
  let i = 0;
  let inBlock = inBlockComment;
  let quote: string | null = null;
  while (i < line.length) {
    const ch = line[i];
    const next = line[i + 1] ?? "";
    if (inBlock) {
      if (ch === "*" && next === "/") {
        inBlock = false;
        i += 2;
      } else {
        i += 1;
      }
      continue;
    }
    if (quote) {
      if (ch === "\\") {
        i += 2;
        continue;
      }
      if (ch === quote) {
        quote = null;
      }
      i += 1;
      continue;
    }
    if (ch === "/" && next === "/") {
      break;
    }
    if (ch === "/" && next === "*") {
      inBlock = true;
      i += 2;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") {
      quote = ch;
      out += " ";
      i += 1;
      continue;
    }
    out += ch;
    i += 1;
  }
  return { clean: out, inBlock };
}

function matchCandidate(trimmed: string, lang: string): Omit<EditorScope, "startLine" | "endLine"> | null {
  if (!trimmed || trimmed.startsWith("//") || trimmed.startsWith("/*") || trimmed.startsWith("*")) {
    return null;
  }
  const lower = lang.toLowerCase();

  if (lower === "rust" || lower === "rs") {
    const fnMatch = trimmed.match(
      /^(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:async\s+|unsafe\s+|const\s+|extern\s+(?:"[^"]*"\s+)?)?fn\s+([A-Za-z_][A-Za-z0-9_]*)/,
    );
    if (fnMatch) return { name: fnMatch[1], kind: "fn", header: trimmed };

    const structMatch = trimmed.match(/^(?:pub(?:\([^)]*\))?\s+)?struct\s+([A-Za-z_][A-Za-z0-9_]*)/);
    if (structMatch) return { name: structMatch[1], kind: "struct", header: trimmed };

    const enumMatch = trimmed.match(/^(?:pub(?:\([^)]*\))?\s+)?enum\s+([A-Za-z_][A-Za-z0-9_]*)/);
    if (enumMatch) return { name: enumMatch[1], kind: "enum", header: trimmed };

    const traitMatch = trimmed.match(/^(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?trait\s+([A-Za-z_][A-Za-z0-9_]*)/);
    if (traitMatch) return { name: traitMatch[1], kind: "trait", header: trimmed };

    const modMatch = trimmed.match(/^(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)/);
    if (modMatch) return { name: modMatch[1], kind: "namespace", header: trimmed };

    const implMatch = trimmed.match(/^(?:unsafe\s+)?impl(?:<[^>]*>)?\s+([^{\n]+)/);
    if (implMatch) {
      const target = implMatch[1].replace(/\bwhere\b.*$/, "").trim();
      return { name: `impl ${target}`, kind: "impl", header: trimmed };
    }
    return null;
  }

  if (lower === "go" || lower === "golang") {
    const funcMatch = trimmed.match(/^func\s+(?:\([^)]+\)\s*)?([A-Za-z_][A-Za-z0-9_]*)/);
    if (funcMatch) return { name: funcMatch[1], kind: "fn", header: trimmed };

    const typeMatch = trimmed.match(/^type\s+([A-Za-z_][A-Za-z0-9_]*)\s+(struct|interface)\b/);
    if (typeMatch) {
      return {
        name: typeMatch[1],
        kind: typeMatch[2] === "interface" ? "interface" : "struct",
        header: trimmed,
      };
    }
    return null;
  }

  // TypeScript / JavaScript / TSX / JSX / fallback brace languages
  const classMatch = trimmed.match(/^(?:export\s+(?:default\s+)?)?(?:abstract\s+)?class\s+([A-Za-z_$][A-Za-z0-9_$]*)/);
  if (classMatch) return { name: classMatch[1], kind: "class", header: trimmed };

  const ifaceMatch = trimmed.match(/^(?:export\s+)?interface\s+([A-Za-z_$][A-Za-z0-9_$]*)/);
  if (ifaceMatch) return { name: ifaceMatch[1], kind: "interface", header: trimmed };

  const typeObjMatch = trimmed.match(/^(?:export\s+)?type\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=/);
  if (typeObjMatch && trimmed.includes("{")) {
    return { name: typeObjMatch[1], kind: "type", header: trimmed };
  }

  const enumTsMatch = trimmed.match(/^(?:export\s+)?(?:const\s+)?enum\s+([A-Za-z_$][A-Za-z0-9_$]*)/);
  if (enumTsMatch) return { name: enumTsMatch[1], kind: "enum", header: trimmed };

  const nsMatch = trimmed.match(/^(?:export\s+)?(?:namespace|module)\s+([A-Za-z_$][A-Za-z0-9_$.]*)/);
  if (nsMatch) return { name: nsMatch[1], kind: "namespace", header: trimmed };

  const fnDeclMatch = trimmed.match(
    /^(?:export\s+(?:default\s+)?)?(?:async\s+)?function\s*\*?\s*([A-Za-z_$][A-Za-z0-9_$]*)/,
  );
  if (fnDeclMatch) return { name: fnDeclMatch[1], kind: "fn", header: trimmed };

  const arrowMatch = trimmed.match(
    /^(?:export\s+)?(?:const|let|var)\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*(?::[^=]+)?=\s*(?:async\s+)?(?:\([^)]*\)|[A-Za-z_$][A-Za-z0-9_$]*)\s*(?::[^=]+)?=>\s*\{?/,
  );
  if (arrowMatch && trimmed.includes("{")) {
    return { name: arrowMatch[1], kind: "fn", header: trimmed };
  }

  const methodMatch = trimmed.match(
    /^(?:(?:public|private|protected|static|async|override|readonly|get|set)\s+)*([A-Za-z_$][A-Za-z0-9_$]*)\s*(?:<[^>]*>)?\s*\([^;]*\)\s*(?::[^{=]+)?\{/,
  );
  if (methodMatch && !CONTROL_WORDS.has(methodMatch[1])) {
    return { name: methodMatch[1], kind: "fn", header: trimmed };
  }

  return null;
}

function extractPythonScopes(lines: string[]): EditorScope[] {
  const scopes: EditorScope[] = [];
  const stack: Array<{ indent: number; idx: number }> = [];
  let lastMeaningfulLine = 1;

  for (let i = 0; i < lines.length; i += 1) {
    const raw = lines[i];
    const lineNum = i + 1;
    const trimmed = raw.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;

    const indent = raw.match(/^[ \t]*/)?.[0].replace(/\t/g, "    ").length ?? 0;
    while (stack.length > 0 && indent <= stack[stack.length - 1].indent) {
      const closed = stack.pop()!;
      scopes[closed.idx].endLine = Math.max(scopes[closed.idx].startLine, lastMeaningfulLine);
    }

    const pyMatch = trimmed.match(/^(async\s+def|def|class)\s+([A-Za-z_][A-Za-z0-9_]*)/);
    if (pyMatch) {
      const kind = pyMatch[1] === "class" ? "class" : "fn";
      const idx = scopes.length;
      scopes.push({
        name: pyMatch[2],
        kind,
        startLine: lineNum,
        endLine: lines.length,
        header: trimmed.replace(/:$/, ""),
      });
      stack.push({ indent, idx });
    }
    lastMeaningfulLine = lineNum;
  }

  while (stack.length > 0) {
    const closed = stack.pop()!;
    scopes[closed.idx].endLine = Math.max(scopes[closed.idx].startLine, lastMeaningfulLine);
  }
  return scopes;
}

export function extractDocumentScopes(content: string, lang: string): EditorScope[] {
  if (!content) return [];
  const lines = content.split("\n");
  const lower = lang.toLowerCase();
  if (lower === "python" || lower === "py") {
    return extractPythonScopes(lines);
  }

  const scopes: EditorScope[] = [];
  const openStack: Array<{ depth: number; idx: number }> = [];
  let depth = 0;
  let inBlockComment = false;
  let pending: { info: Omit<EditorScope, "startLine" | "endLine">; startLine: number } | null = null;

  for (let i = 0; i < lines.length; i += 1) {
    const lineNum = i + 1;
    const raw = lines[i];
    const trimmed = raw.trim();
    const { clean, inBlock } = stripCommentsAndStrings(raw, inBlockComment);
    inBlockComment = inBlock;

    if (!pending) {
      const candidate = matchCandidate(trimmed, lower);
      if (candidate) {
        pending = { info: candidate, startLine: lineNum };
      }
    }

    let openedThisLine = false;
    for (let j = 0; j < clean.length; j += 1) {
      const ch = clean[j];
      if (ch === ";" && pending && !openedThisLine) {
        pending = null;
      } else if (ch === "{") {
        depth += 1;
        if (pending && !openedThisLine) {
          const idx = scopes.length;
          scopes.push({
            ...pending.info,
            startLine: pending.startLine,
            endLine: lines.length,
          });
          openStack.push({ depth, idx });
          pending = null;
          openedThisLine = true;
        }
      } else if (ch === "}") {
        while (openStack.length > 0 && openStack[openStack.length - 1].depth >= depth) {
          const closed = openStack.pop()!;
          scopes[closed.idx].endLine = lineNum;
        }
        depth = Math.max(0, depth - 1);
      }
    }

    if (pending && lineNum - pending.startLine > 6) {
      pending = null;
    }
  }

  while (openStack.length > 0) {
    const closed = openStack.pop()!;
    scopes[closed.idx].endLine = lines.length;
  }

  return scopes.sort((a, b) => a.startLine - b.startLine || b.endLine - a.endLine);
}
