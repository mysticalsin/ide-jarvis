/** Studio live-metric labels. Readings are not copied onto the screen. */

export const MOCK_LABEL = "MOCK";

export const FIXTURE_NOTE = "MOCK fixture. These rows are not measured live metrics.";

export const COMPARISON_CAPTION = "MOCK comparison of current and candidate";

export const SUPPLIED_NOTE = "MOCK fixture. Supplied readings are not shown.";

export const LIVE_METRICS = [
  { id: "pass_rate", name: "Pass rate" },
  { id: "cost", name: "Cost" },
  { id: "tokens", name: "Tokens" },
  { id: "duration", name: "Duration" },
  { id: "rollout_share", name: "Rollout share" },
] as const;

export interface MetricRow {
  id: string;
  name: string;
  label: string;
  current: string;
  candidate: string;
  delta: string;
  line: string;
}

export interface StudioView {
  banner: string;
  caption: string;
  note: string;
  rows: MetricRow[];
  text: string;
}

function labeledRow(id: string, name: string): MetricRow {
  const line = `MOCK ${name}: current MOCK, candidate MOCK, delta MOCK`;
  return {
    id,
    name: `MOCK ${name}`,
    label: MOCK_LABEL,
    current: MOCK_LABEL,
    candidate: MOCK_LABEL,
    delta: MOCK_LABEL,
    line,
  };
}

function canonicalRows(): MetricRow[] {
  return LIVE_METRICS.map((metric) => labeledRow(metric.id, metric.name));
}

/**
 * Build the only Studio live-metric view.
 * Values on `input` are ignored so a measured reading cannot reach the screen.
 */
export function presentStudioDocument(input: unknown): StudioView {
  if (input === null || typeof input !== "object" || Array.isArray(input)) {
    throw new Error("studio live metrics document must be an object");
  }
  const record = input as { metrics?: unknown };
  if ("metrics" in record && record.metrics !== undefined && !Array.isArray(record.metrics)) {
    throw new Error("studio live metrics must be a list");
  }
  const rows = canonicalRows();
  const text = [FIXTURE_NOTE, COMPARISON_CAPTION, SUPPLIED_NOTE, ...rows.map((row) => row.line)].join("\n");
  if (/\d/.test(text)) {
    throw new Error("studio live metrics text contains a digit");
  }
  for (const row of rows) {
    for (const part of [row.name, row.label, row.current, row.candidate, row.delta, row.line]) {
      if (!part.includes(MOCK_LABEL)) {
        throw new Error(`studio live metric ${row.id} is missing MOCK`);
      }
    }
  }
  return {
    banner: FIXTURE_NOTE,
    caption: COMPARISON_CAPTION,
    note: SUPPLIED_NOTE,
    rows,
    text,
  };
}
