import { BRAIN_ALIASES, UNIVERSE_ALIASES } from "../theme/astrocortex.ts";

/**
 * List-view paint for the Stage 2 prep sky.
 * Every alias is a DESIGN_SYSTEM.md token already declared on the theme.
 * This module does not invent events, stars, or a renderer.
 */

export interface PaintRow {
  cssVar: string;
  alias: string;
  label: string;
}

export const UNIVERSE_LABELS = {
  "--universe-canvas": "Canvas",
  "--universe-star": "Star",
  "--universe-filament": "Filament",
  "--universe-comet-read": "Comet read",
  "--universe-comet-write": "Comet write",
  "--universe-needs-you": "Needs you",
  "--universe-gate-fail": "Gate failure",
  "--universe-overlap": "Overlap",
} as const satisfies Record<keyof typeof UNIVERSE_ALIASES, string>;

export const BRAIN_COLOR_LABELS = {
  "--brain-lobe": "Lobe",
  "--brain-neuron": "Neuron",
  "--brain-lesson": "Lesson",
  "--brain-lesson-dim": "Dim lesson",
  "--brain-synapse": "Synapse",
  "--brain-spark": "Spark",
} as const satisfies Omit<Record<keyof typeof BRAIN_ALIASES, string>, "--brain-fold">;

export const BRAIN_FOLD_TOKEN = "--brain-fold" as const;

export const SKY_ALERT_TOKENS = {
  needsYou: "--universe-needs-you",
  gateFail: "--universe-gate-fail",
  overlap: "--universe-overlap",
} as const;

export interface SkyAlertIds {
  needsYou: readonly string[];
  gateFail: readonly string[];
  overlap: readonly string[];
}

export interface SkyAlertCounts {
  needsYou: number;
  gateFail: number;
  overlap: number;
}

/** The prep fixture has none of these events. Counts stay at zero on screen. */
export const STUB_SKY_ALERTS: SkyAlertIds = {
  needsYou: [],
  gateFail: [],
  overlap: [],
};

export interface PlotPoint {
  left: number;
  top: number;
}

function rowsFrom(
  aliases: Readonly<Record<string, string>>,
  labels: Readonly<Record<string, string>>,
): PaintRow[] {
  return Object.keys(labels).map((cssVar) => ({
    cssVar,
    alias: aliases[cssVar] ?? "",
    label: labels[cssVar] ?? "",
  }));
}

export const UNIVERSE_PAINT: readonly PaintRow[] = rowsFrom(UNIVERSE_ALIASES, UNIVERSE_LABELS);

export const BRAIN_PAINT: readonly PaintRow[] = rowsFrom(BRAIN_ALIASES, BRAIN_COLOR_LABELS);

export function tokenId(cssVar: string): string {
  return cssVar.startsWith("--") ? cssVar.slice(2) : cssVar;
}

export function universeTokensCovered(): boolean {
  const aliasKeys = Object.keys(UNIVERSE_ALIASES);
  const labelKeys = Object.keys(UNIVERSE_LABELS);
  if (aliasKeys.length !== labelKeys.length || UNIVERSE_PAINT.length !== aliasKeys.length) return false;
  return aliasKeys.every((key) => {
    const row = UNIVERSE_PAINT.find((item) => item.cssVar === key);
    const alias = UNIVERSE_ALIASES[key as keyof typeof UNIVERSE_ALIASES];
    return row !== undefined && row.label.length > 0 && row.alias === alias && alias.startsWith("var(--");
  });
}

export function brainTokensCovered(): boolean {
  const aliasKeys = Object.keys(BRAIN_ALIASES);
  const colorKeys = Object.keys(BRAIN_COLOR_LABELS);
  if (!aliasKeys.includes(BRAIN_FOLD_TOKEN)) return false;
  if (BRAIN_ALIASES[BRAIN_FOLD_TOKEN] !== "var(--motion-fold)") return false;
  if (aliasKeys.length !== colorKeys.length + 1 || BRAIN_PAINT.length !== colorKeys.length) return false;
  return colorKeys.every((key) => {
    const row = BRAIN_PAINT.find((item) => item.cssVar === key);
    const alias = BRAIN_ALIASES[key as keyof typeof BRAIN_ALIASES];
    return row !== undefined && row.label.length > 0 && row.alias === alias && alias.startsWith("var(--");
  });
}

function distinctIds(values: readonly string[]): number {
  const seen = new Set<string>();
  for (const value of values) {
    const id = value.trim();
    if (id) seen.add(id);
  }
  return seen.size;
}

/** Count projected alert ids. Blank ids are dropped. Duplicates count once. */
export function countSkyAlerts(ids: SkyAlertIds): SkyAlertCounts {
  return {
    needsYou: distinctIds(ids.needsYou),
    gateFail: distinctIds(ids.gateFail),
    overlap: distinctIds(ids.overlap),
  };
}

export function skyMarkFor(
  cssVar: string,
): { id: "needs-you" | "gate-fail" | "overlap"; countKey: keyof SkyAlertCounts } | null {
  if (cssVar === SKY_ALERT_TOKENS.needsYou) return { id: "needs-you", countKey: "needsYou" };
  if (cssVar === SKY_ALERT_TOKENS.gateFail) return { id: "gate-fail", countKey: "gateFail" };
  if (cssVar === SKY_ALERT_TOKENS.overlap) return { id: "overlap", countKey: "overlap" };
  return null;
}

function round1(value: number): number {
  return Math.round(value * 10) / 10;
}

/**
 * Place stub coordinates in a 0..100 box with an 8% inset.
 * A single point stays centered. This is not a force layout.
 */
export function plotPercents(points: readonly { x: number; y: number }[]): PlotPoint[] {
  if (points.length === 0) return [];
  const xs = points.map((point) => point.x);
  const ys = points.map((point) => point.y);
  const minX = Math.min(...xs);
  const maxX = Math.max(...xs);
  const minY = Math.min(...ys);
  const maxY = Math.max(...ys);
  const spanX = maxX - minX;
  const spanY = maxY - minY;
  return points.map((point) => ({
    left: spanX === 0 ? 50 : round1(8 + ((point.x - minX) / spanX) * 84),
    top: spanY === 0 ? 50 : round1(8 + ((maxY - point.y) / spanY) * 84),
  }));
}

/** Folders under each repository, taken only from stars the caller already placed. */
export function repositoryArms(
  stars: readonly { repoId: string; folder: string }[],
): { repoId: string; folder: string }[] {
  const rows: { repoId: string; folder: string }[] = [];
  const seen = new Set<string>();
  const sorted = [...stars].sort(
    (a, b) => a.repoId.localeCompare(b.repoId) || a.folder.localeCompare(b.folder) || 0,
  );
  for (const star of sorted) {
    const repoId = star.repoId.trim();
    const folder = star.folder.trim();
    if (!repoId || !folder) continue;
    const key = `${repoId}\0${folder}`;
    if (seen.has(key)) continue;
    seen.add(key);
    rows.push({ repoId, folder });
  }
  return rows;
}
