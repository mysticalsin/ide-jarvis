import type { UsageTotals } from "../board/types.ts";

/** Dollar text for an integer micro-USD count. `1_000_000` is `$1.00`. */
export function formatMicroUsd(micro: number): string {
  if (!Number.isFinite(micro)) return "$0.00";
  const sign = micro < 0 ? "-" : "";
  const abs = Math.trunc(Math.abs(micro));
  const dollars = Math.floor(abs / 1_000_000);
  const frac = String(abs % 1_000_000)
    .padStart(6, "0")
    .replace(/0+$/, "");
  if (frac.length === 0) return `${sign}$${dollars}.00`;
  if (frac.length === 1) return `${sign}$${dollars}.${frac}0`;
  return `${sign}$${dollars}.${frac}`;
}

/**
 * Visible chip text. Null while the flag is off, the card has no samples,
 * or the totals are not labeled MOCK. The scaffold never presents another
 * label as a measured cost.
 */
export function costChipText(usage: UsageTotals | null | undefined, enabled: boolean): string | null {
  if (!enabled || usage == null || usage.calls <= 0) return null;
  if (usage.label !== "MOCK") return null;
  const tokens = usage.input_tokens + usage.output_tokens;
  return `MOCK ${tokens} tok ${formatMicroUsd(usage.cost_micro_usd)}`;
}
