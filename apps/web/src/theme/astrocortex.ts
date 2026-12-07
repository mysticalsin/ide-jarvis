/**
 * AstroCortex theme for the web client.
 *
 * Color values are the DESIGN_SYSTEM.md table. The application pattern matches
 * the web client's theme layer: one theme id, a role-to-variable map, and
 * `applyAstrocortexTheme`, which writes those variables on the document element.
 * Universe and Brain names are aliases of that table. They are not a copy of
 * another renderer's palette.
 */

export const ASTROCORTEX_THEME_ID = "astrocortex";

/** DESIGN_SYSTEM.md motion. Reduced motion uses 0. */
export const MOTION_CARD_MS = 180;
export const MOTION_FOLD_MS = 900;

export type AstrocortexAppearance = "dark" | "light";

export const ASTROCORTEX_ROLES = [
  "bg",
  "panel",
  "panel2",
  "line",
  "ink",
  "muted",
  "accent",
  "accentHot",
  "pass",
  "fail",
  "wait",
  "star",
] as const;

export type AstrocortexRole = (typeof ASTROCORTEX_ROLES)[number];

export type AstrocortexColors = Readonly<Record<AstrocortexRole, string>>;

/** Dark is the default. Hex values are DESIGN_SYSTEM.md. */
export const ASTROCORTEX_DARK: AstrocortexColors = {
  bg: "#050508",
  panel: "#0b0d12",
  panel2: "#11141b",
  line: "#1c222c",
  ink: "#e6ebf0",
  muted: "#9aa6b2",
  accent: "#4ca8e8",
  accentHot: "#6ec4ff",
  pass: "#6dcea0",
  fail: "#ffb4ab",
  wait: "#e6c07a",
  star: "#ffffff",
};

/**
 * Light keeps the same roles. DESIGN_SYSTEM.md marks a separate light star as
 * n/a, so the highlight follows ink instead of introducing another hex.
 */
export const ASTROCORTEX_LIGHT: AstrocortexColors = {
  bg: "#f4f6f8",
  panel: "#fbfcfd",
  panel2: "#eef2f5",
  line: "#d5dde3",
  ink: "#16202b",
  muted: "#4e5b68",
  accent: "#1f5fa8",
  accentHot: "#2f7fd0",
  pass: "#1d7a4c",
  fail: "#9d221c",
  wait: "#8a5a00",
  star: "var(--ink)",
};

/** Role map written onto the document element. Public tokens reference these. */
export const ASTROCORTEX_VARIABLES: Readonly<Record<AstrocortexRole, string>> = {
  bg: "--app-theme-bg",
  panel: "--app-theme-panel",
  panel2: "--app-theme-panel-2",
  line: "--app-theme-line",
  ink: "--app-theme-ink",
  muted: "--app-theme-muted",
  accent: "--app-theme-accent",
  accentHot: "--app-theme-accent-hot",
  pass: "--app-theme-pass",
  fail: "--app-theme-fail",
  wait: "--app-theme-wait",
  star: "--app-theme-star",
};

export const ASTROCORTEX_PUBLIC: Readonly<Record<AstrocortexRole, string>> = {
  bg: "--bg",
  panel: "--panel",
  panel2: "--panel-2",
  line: "--line",
  ink: "--ink",
  muted: "--muted",
  accent: "--accent",
  accentHot: "--accent-hot",
  pass: "--pass",
  fail: "--fail",
  wait: "--wait",
  star: "--star",
};

/** Universe mode (Cmd+7). Each value is a DESIGN_SYSTEM.md token. */
export const UNIVERSE_ALIASES = {
  "--universe-canvas": "var(--bg)",
  "--universe-star": "var(--star)",
  "--universe-filament": "var(--line)",
  "--universe-comet-read": "var(--accent)",
  "--universe-comet-write": "var(--star)",
  "--universe-needs-you": "var(--wait)",
  "--universe-gate-fail": "var(--fail)",
  "--universe-overlap": "var(--accent-hot)",
} as const;

/** Brain mode (Cmd+8). The same stars, regrouped. Fold duration is 900ms. */
export const BRAIN_ALIASES = {
  "--brain-lobe": "var(--panel-2)",
  "--brain-neuron": "var(--star)",
  "--brain-lesson": "var(--accent-hot)",
  "--brain-lesson-dim": "var(--muted)",
  "--brain-synapse": "var(--line)",
  "--brain-spark": "var(--accent-hot)",
  "--brain-fold": "var(--motion-fold)",
} as const;

/**
 * Title-bar presence from DESIGN_SYSTEM.md.
 * Listening grows 8%. Attention pulses `--wait` three times.
 * Each pulse reuses the 180ms card motion so the fold and card travel can
 * go to 0 under reduced motion without freezing the opacity pulse.
 * Speaking swells with the audio envelope: no scale is specified.
 */
export const ORB_TOKENS = {
  "--orb-size": "22px",
  "--orb-idle": "var(--accent)",
  "--orb-thinking": "var(--accent-hot)",
  "--orb-attention": "var(--wait)",
  "--orb-listen-scale": "1.08",
  "--orb-attention-pulses": "3",
  "--orb-pulse": "180ms",
  "--orb-speak": "envelope",
} as const;

/**
 * Card colour follows chief.colour().
 * Green border: one-key decision ready. Yellow: needs judgment. Red: blocked or failing.
 */
export const CARD_COLOUR_TOKENS = {
  "--card-ready": "var(--pass)",
  "--card-judgment": "var(--wait)",
  "--card-blocked": "var(--fail)",
} as const;

export function astrocortexColors(appearance: AstrocortexAppearance): AstrocortexColors {
  return appearance === "light" ? ASTROCORTEX_LIGHT : ASTROCORTEX_DARK;
}

/** Paint the AstroCortex theme. Dark is the default appearance. */
export function applyAstrocortexTheme(appearance: AstrocortexAppearance = "dark"): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const colors = astrocortexColors(appearance);
  root.dataset.themeId = ASTROCORTEX_THEME_ID;
  root.dataset.theme = appearance;
  root.style.setProperty("color-scheme", appearance);
  for (const role of ASTROCORTEX_ROLES) {
    root.style.setProperty(ASTROCORTEX_VARIABLES[role], colors[role]);
  }
}
