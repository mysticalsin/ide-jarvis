import { useCallback, useEffect, useState } from "react";
import {
  DENSITIES,
  ZOOM_DEFAULT,
  ZOOM_MAX,
  ZOOM_MIN,
  clampZoom,
  readBoardView,
  stepDensity,
  stepZoom,
  writeBoardView,
  type BoardDensity,
  type BoardView,
} from "./viewScale";

function typingTarget(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    Boolean(target.closest("input, textarea, select, [contenteditable='true']"))
  );
}

export function useBoardView() {
  const [view, setView] = useState<BoardView>(() => readBoardView(window.localStorage));

  useEffect(() => {
    try {
      writeBoardView(window.localStorage, view);
    } catch {
      // Private mode keeps the choice for this page only.
    }
  }, [view]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      if (typingTarget(event.target)) return;
      if (event.key === "-" || event.key === "=" || event.key === "+") {
        event.preventDefault();
        const direction = event.key === "-" ? -1 : 1;
        setView((current) => ({ ...current, zoom: stepZoom(current.zoom, direction) }));
        return;
      }
      if (event.key === "0") {
        event.preventDefault();
        setView((current) => ({ ...current, zoom: ZOOM_DEFAULT }));
        return;
      }
      if (event.key === "[" || event.key === "]") {
        event.preventDefault();
        const direction = event.key === "[" ? -1 : 1;
        setView((current) => ({ ...current, density: stepDensity(current.density, direction) }));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const setZoom = useCallback((zoom: number) => {
    setView((current) => ({ ...current, zoom: clampZoom(zoom) }));
  }, []);

  const setDensity = useCallback((density: BoardDensity) => {
    setView((current) => ({ ...current, density }));
  }, []);

  const zoomBy = useCallback((direction: -1 | 1) => {
    setView((current) => ({ ...current, zoom: stepZoom(current.zoom, direction) }));
  }, []);

  const resetZoom = useCallback(() => {
    setView((current) => ({ ...current, zoom: ZOOM_DEFAULT }));
  }, []);

  return { view, setZoom, setDensity, zoomBy, resetZoom };
}

const DENSITY_LABEL: Record<BoardDensity, string> = {
  compact: "Compact",
  comfortable: "Comfortable",
  spacious: "Spacious",
};

export function BoardViewBar({
  zoom,
  density,
  fitDisabled,
  onZoomOut,
  onZoomIn,
  onReset,
  onFit,
  onDensity,
}: {
  zoom: number;
  density: BoardDensity;
  fitDisabled: boolean;
  onZoomOut: () => void;
  onZoomIn: () => void;
  onReset: () => void;
  onFit: () => void;
  onDensity: (density: BoardDensity) => void;
}) {
  return (
    <div className="board-view" role="toolbar" aria-label="Board zoom and density" data-board-view="">
      <span className="board-view-label">Zoom</span>
      <button
        type="button"
        data-zoom-out=""
        aria-label="Zoom out"
        title="Zoom out (−)"
        disabled={zoom <= ZOOM_MIN}
        onClick={onZoomOut}
      >
        −
      </button>
      <button
        type="button"
        className="zoom-readout"
        data-zoom-reset=""
        aria-label="Reset zoom to 100%"
        title="Reset zoom (0)"
        onClick={onReset}
      >
        {zoom}%
      </button>
      <button
        type="button"
        data-zoom-in=""
        aria-label="Zoom in"
        title="Zoom in (=)"
        disabled={zoom >= ZOOM_MAX}
        onClick={onZoomIn}
      >
        +
      </button>
      <button
        type="button"
        data-zoom-fit=""
        aria-label="Fit lanes in view"
        title="Fit lanes"
        disabled={fitDisabled}
        onClick={onFit}
      >
        Fit
      </button>
      <span className="board-view-rule" aria-hidden="true" />
      <span className="board-view-label">Density</span>
      {DENSITIES.map((name) => (
        <button
          key={name}
          type="button"
          data-density={name}
          aria-pressed={density === name}
          title={name === "compact" ? "Denser ([)" : name === "spacious" ? "Roomier (])" : "Comfortable"}
          onClick={() => onDensity(name)}
        >
          {DENSITY_LABEL[name]}
        </button>
      ))}
    </div>
  );
}
