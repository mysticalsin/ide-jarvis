// Clean-room mark geometry for the local whiteboard stub.
// Marks live in the tab. They are not an event-log projection.

export interface Point {
  x: number;
  y: number;
}

export type ShapeKind = "rect" | "ellipse";

export interface ShapeMark {
  id: string;
  kind: "shape";
  shape: ShapeKind;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface ArrowMark {
  id: string;
  kind: "arrow";
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

export interface StrokeMark {
  id: string;
  kind: "stroke";
  points: Point[];
}

export interface StickyMark {
  id: string;
  kind: "sticky";
  x: number;
  y: number;
  text: string;
}

export type Mark = ShapeMark | ArrowMark | StrokeMark | StickyMark;

export type DrawTool = "select" | ShapeKind | "arrow" | "freehand" | "sticky";

export const STICKY_WIDTH = 168;
export const STICKY_HEIGHT = 112;
export const ARROW_HEAD = 12;

const MIN_DRAG = 4;
const MIN_STROKE_STEP = 1.5;

export function boxFromDrag(start: Point, end: Point): { x: number; y: number; w: number; h: number } {
  return {
    x: Math.min(start.x, end.x),
    y: Math.min(start.y, end.y),
    w: Math.abs(end.x - start.x),
    h: Math.abs(end.y - start.y),
  };
}

export function shapeFromDrag(id: string, shape: ShapeKind, start: Point, end: Point): ShapeMark | null {
  const box = boxFromDrag(start, end);
  if (box.w < MIN_DRAG || box.h < MIN_DRAG) return null;
  return { id, kind: "shape", shape, ...box };
}

export function arrowFromDrag(id: string, start: Point, end: Point): ArrowMark | null {
  if (Math.hypot(end.x - start.x, end.y - start.y) < MIN_DRAG) return null;
  return { id, kind: "arrow", x1: start.x, y1: start.y, x2: end.x, y2: end.y };
}

export function appendStrokePoint(points: Point[], point: Point): Point[] {
  const last = points[points.length - 1];
  if (last && Math.hypot(point.x - last.x, point.y - last.y) < MIN_STROKE_STEP) return points;
  return [...points, point];
}

export function strokeFromPoints(id: string, points: Point[]): StrokeMark | null {
  if (points.length < 2) return null;
  return { id, kind: "stroke", points };
}

export function stickyAt(id: string, point: Point): StickyMark {
  return { id, kind: "sticky", x: point.x, y: point.y, text: "" };
}

export function strokePath(points: Point[]): string {
  const first = points[0];
  if (!first) return "";
  let path = `M ${round(first.x)} ${round(first.y)}`;
  for (let index = 1; index < points.length; index += 1) {
    const point = points[index];
    if (!point) continue;
    path += ` L ${round(point.x)} ${round(point.y)}`;
  }
  return path;
}

export function arrowHeadPoints(mark: ArrowMark, size = ARROW_HEAD): string {
  const dx = mark.x2 - mark.x1;
  const dy = mark.y2 - mark.y1;
  const len = Math.hypot(dx, dy) || 1;
  const ux = dx / len;
  const uy = dy / len;
  const px = -uy;
  const py = ux;
  const baseX = mark.x2 - ux * size;
  const baseY = mark.y2 - uy * size;
  const wing = size * 0.45;
  return [
    `${round(mark.x2)},${round(mark.y2)}`,
    `${round(baseX + px * wing)},${round(baseY + py * wing)}`,
    `${round(baseX - px * wing)},${round(baseY - py * wing)}`,
  ].join(" ");
}

export function arrowShaft(
  mark: ArrowMark,
  size = ARROW_HEAD,
): { x1: number; y1: number; x2: number; y2: number } {
  const dx = mark.x2 - mark.x1;
  const dy = mark.y2 - mark.y1;
  const len = Math.hypot(dx, dy) || 1;
  const trim = Math.min(size * 0.85, len);
  return {
    x1: mark.x1,
    y1: mark.y1,
    x2: mark.x2 - (dx / len) * trim,
    y2: mark.y2 - (dy / len) * trim,
  };
}

function round(value: number): string {
  return (Math.round(value * 10) / 10).toString();
}
