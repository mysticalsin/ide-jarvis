export const COST_SCOPES = ["call", "card", "agent", "project", "day"] as const;

export type CostScope = (typeof COST_SCOPES)[number];

export interface ScopeRow {
  key: string;
  calls: number;
  input_tokens: number;
  output_tokens: number;
  cost_micros: number;
  label: string;
}

export interface CostHudDoc {
  label: string;
  measured: boolean;
  note: string;
  scopes: Record<CostScope, ScopeRow[]>;
}

export function acceptCostHud(body: CostHudDoc): boolean {
  if (body.label !== "MOCK" || body.measured !== false) return false;
  if (!body.note?.includes("MOCK")) return false;
  if (!body.scopes) return false;
  return COST_SCOPES.every((name) => {
    const rows = body.scopes[name];
    return Array.isArray(rows) && rows.every((row) => row.label === "MOCK");
  });
}

export function scopeFigures(rows: ScopeRow[] | undefined): string {
  if (!rows || rows.length === 0) return "not measured";
  return rows
    .map((row) => {
      const tokens = row.input_tokens + row.output_tokens;
      return `MOCK · ${row.key} · ${tokens} tokens · ${row.cost_micros} micros`;
    })
    .join("; ");
}
