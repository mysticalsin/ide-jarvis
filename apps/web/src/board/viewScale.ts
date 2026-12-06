/**
 * Board zoom and density are operator view chrome.
 * The lanes stay a projection of the event log. These controls never append an event.
 */

export const DENSITIES = ["compact", "comfortable", "spacious"] as const;
export type BoardDensity = (typeof DENSITIES)[number];

export const ZOOM_MIN = 20;
export const ZOOM_MAX = 150;
export const ZOOM_STEP = 10;
export const ZOOM_DEFAULT = 100;
export const DENSITY_DEFAULT: BoardDensity = "comfortable";

export const BOARD_VIEW_STORAGE_KEY = "jarvis.board.view";

export interface BoardView {
  zoom: number;
  density: BoardDensity;
}

export const DEFAULT_BOARD_VIEW: BoardView = {
  zoom: ZOOM_DEFAULT,
  density: DENSITY_DEFAULT,
};

export function clampZoom(zoom: number): number {
  if (!Number.isFinite(zoom)) return ZOOM_DEFAULT;
  const stepped = Math.round(zoom / ZOOM_STEP) * ZOOM_STEP;
  return Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, stepped));
}

export function stepZoom(zoom: number, direction: -1 | 1): number {
  return clampZoom(clampZoom(zoom) + direction * ZOOM_STEP);
}

export function stepDensity(density: BoardDensity, direction: -1 | 1): BoardDensity {
  const index = DENSITIES.indexOf(density);
  const next = index + direction;
  if (next < 0 || next >= DENSITIES.length) return density;
  return DENSITIES[next] ?? density;
}

/** Floor to a step at or under 100% so the lanes fit the scroller. */
export function fitZoomPercent(unscaledWidth: number, viewportWidth: number): number {
  if (!(unscaledWidth > 0) || !(viewportWidth > 0)) return ZOOM_DEFAULT;
  const raw = Math.min(100, (viewportWidth / unscaledWidth) * 100);
  const floored = Math.floor(raw / ZOOM_STEP) * ZOOM_STEP;
  return clampZoom(floored);
}

export function parseBoardView(raw: string | null): BoardView {
  if (!raw) return { ...DEFAULT_BOARD_VIEW };
  try {
    const body = JSON.parse(raw) as { zoom?: unknown; density?: unknown };
    const density = DENSITIES.find((item) => item === body.density) ?? DENSITY_DEFAULT;
    const zoom = typeof body.zoom === "number" ? clampZoom(body.zoom) : ZOOM_DEFAULT;
    return { zoom, density };
  } catch {
    return { ...DEFAULT_BOARD_VIEW };
  }
}

export function readBoardView(storage: Pick<Storage, "getItem"> | null): BoardView {
  if (!storage) return { ...DEFAULT_BOARD_VIEW };
  try {
    return parseBoardView(storage.getItem(BOARD_VIEW_STORAGE_KEY));
  } catch {
    return { ...DEFAULT_BOARD_VIEW };
  }
}

export function writeBoardView(storage: Pick<Storage, "setItem">, view: BoardView): void {
  storage.setItem(
    BOARD_VIEW_STORAGE_KEY,
    JSON.stringify({ zoom: view.zoom, density: view.density }),
  );
}
