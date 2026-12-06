export const OFFICIAL_LINE_COUNT = 50_000;

const documents = new Map<number, string>();

export function lineCountFromLocation(search: string): number {
  const params = new URLSearchParams(search);
  const raw = params.get("lines");
  if (raw === null) return OFFICIAL_LINE_COUNT;
  const value = Number(raw);
  if (!Number.isInteger(value) || value < 1 || value > OFFICIAL_LINE_COUNT) {
    return OFFICIAL_LINE_COUNT;
  }
  return value;
}

export function benchmarkDocument(lineCount: number): string {
  const cached = documents.get(lineCount);
  if (cached !== undefined) return cached;
  const lines = new Array<string>(lineCount);
  for (let i = 0; i < lineCount; i += 1) {
    const n = i + 1;
    lines[i] = `function item_${n}() { return ${n}; }`;
  }
  const text = lines.join("\n");
  documents.set(lineCount, text);
  return text;
}
