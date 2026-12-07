/** Board keyboard and focus. Views stay projections; these commands never write events. */

export interface BoardColumn {
  lane: string;
  cardIds: readonly string[];
}

export interface FocusPoint {
  lane: string;
  cardId: string | null;
}

export interface KeyPress {
  key: string;
  metaKey?: boolean;
  ctrlKey?: boolean;
  altKey?: boolean;
  shiftKey?: boolean;
  typing: boolean;
  terminal: boolean;
  nativeControl: boolean;
  inInspector: boolean;
  helpOpen: boolean;
}

export type BoardCommand =
  | { type: "focus"; point: FocusPoint }
  | { type: "open-card"; cardId: string }
  | { type: "close" }
  | { type: "new-idea" }
  | { type: "toggle-audit" }
  | { type: "toggle-help" }
  | { type: "none" };

export interface KeyTarget {
  tagName: string;
  isContentEditable?: boolean;
  inTerminal: boolean;
}

export const BOARD_SHORTCUTS: readonly { keys: string; action: string }[] = [
  { keys: "↑ ↓ ← →", action: "Move between cards and lanes" },
  { keys: "h j k l", action: "Move left, down, up, and right" },
  { keys: "Home End", action: "First or last card in the lane" },
  { keys: "[ ]", action: "Previous or next lane" },
  { keys: "Enter", action: "Open the focused card" },
  { keys: "Escape", action: "Close the inspector, the idea field, or this list" },
  { keys: "n", action: "New idea" },
  { keys: "a", action: "Toggle the audit drawer" },
  { keys: "?", action: "Toggle this shortcut list" },
  { keys: "← → on a tab", action: "Switch inspector Terminal, Diff, and Timeline" },
];

type Direction = "up" | "down" | "left" | "right" | "home" | "end";

export function isTypingTarget(target: KeyTarget | null): boolean {
  if (!target) return false;
  if (target.inTerminal) return true;
  const tag = target.tagName.toLowerCase();
  if (tag === "input" || tag === "textarea" || tag === "select") return true;
  return Boolean(target.isContentEditable);
}

export function focusFromActive(fallback: FocusPoint | null): FocusPoint | null {
  if (typeof document === "undefined") return fallback;
  const active = document.activeElement;
  if (!(active instanceof HTMLElement)) return fallback;
  if (active.matches("[data-card-id]")) {
    const cardId = active.getAttribute("data-card-id");
    const lane = active.closest("[data-lane]")?.getAttribute("data-lane");
    if (cardId && lane) return { lane, cardId };
  }
  const lane = active.getAttribute("data-lane-focus");
  if (lane) return { lane, cardId: null };
  return fallback;
}

export function readKeyTarget(node: EventTarget | null): {
  typing: boolean;
  terminal: boolean;
  nativeControl: boolean;
  inInspector: boolean;
} {
  if (!(node instanceof HTMLElement)) {
    return { typing: false, terminal: false, nativeControl: false, inInspector: false };
  }
  const terminal = Boolean(node.closest("[data-terminal], .xterm"));
  const typing = isTypingTarget({
    tagName: node.tagName,
    isContentEditable: node.isContentEditable,
    inTerminal: terminal,
  });
  const onCardSurface = node.matches("[data-card-id]");
  const nativeControl =
    !onCardSurface &&
    Boolean(node.closest("button, a, input, textarea, select, [data-terminal], .xterm"));
  return {
    typing,
    terminal,
    nativeControl,
    inInspector: Boolean(node.closest("[data-inspector]")),
  };
}

export function columnsFromBoard(
  lanes: readonly { lane: string; cards: readonly { id: string }[] }[] | undefined,
): BoardColumn[] {
  if (!lanes) return [];
  return lanes.map((column) => ({
    lane: column.lane,
    cardIds: column.cards.map((card) => card.id),
  }));
}

export function firstFocus(columns: readonly BoardColumn[]): FocusPoint | null {
  const withCards = columns.find((column) => column.cardIds.length > 0);
  if (withCards) return { lane: withCards.lane, cardId: withCards.cardIds[0] ?? null };
  const first = columns[0];
  if (!first) return null;
  return { lane: first.lane, cardId: null };
}

export function resolveFocus(columns: readonly BoardColumn[], focus: FocusPoint | null): FocusPoint | null {
  if (!focus) return null;
  const home = columns.find((column) => column.lane === focus.lane);
  if (focus.cardId == null) {
    if (home) return focus;
    return firstFocus(columns);
  }
  if (home?.cardIds.includes(focus.cardId)) return focus;
  const moved = columns.find((column) => column.cardIds.includes(focus.cardId as string));
  if (moved) return { lane: moved.lane, cardId: focus.cardId };
  if (home) return { lane: home.lane, cardId: home.cardIds[0] ?? null };
  return firstFocus(columns);
}

export function isTabStop(
  columns: readonly BoardColumn[],
  focus: FocusPoint | null,
  lane: string,
  cardId: string | null,
): boolean {
  const stop = focus ?? firstFocus(columns);
  if (!stop) return false;
  return stop.lane === lane && stop.cardId === cardId;
}

export function focusAnnouncement(
  point: FocusPoint,
  titles: Readonly<Record<string, string>>,
  laneLabels: Readonly<Record<string, string>>,
): string {
  const lane = laneLabels[point.lane] ?? point.lane;
  if (point.cardId == null) return `${lane} lane`;
  const title = titles[point.cardId] ?? point.cardId;
  return `${title}, ${lane}`;
}

function samePoint(left: FocusPoint | null, right: FocusPoint | null): boolean {
  return left?.lane === right?.lane && left?.cardId === right?.cardId;
}

function moveVertical(column: BoardColumn, focus: FocusPoint, direction: Direction): FocusPoint {
  const ids = column.cardIds;
  if (ids.length === 0 || direction === "up" && focus.cardId == null) {
    return { lane: column.lane, cardId: null };
  }
  if (direction === "home") return { lane: column.lane, cardId: ids[0] ?? null };
  if (direction === "end") return { lane: column.lane, cardId: ids[ids.length - 1] ?? null };
  if (focus.cardId == null) return { lane: column.lane, cardId: ids[0] ?? null };
  const found = ids.indexOf(focus.cardId);
  const index = found < 0 ? 0 : found;
  if (direction === "down") {
    return { lane: column.lane, cardId: ids[Math.min(ids.length - 1, index + 1)] ?? null };
  }
  if (index <= 0) return { lane: column.lane, cardId: null };
  return { lane: column.lane, cardId: ids[index - 1] ?? null };
}

export function moveFocus(
  columns: readonly BoardColumn[],
  focus: FocusPoint | null,
  direction: Direction,
): FocusPoint | null {
  if (columns.length === 0) return null;
  if (!focus) return firstFocus(columns);

  if (direction === "left" || direction === "right") {
    const index = columns.findIndex((column) => column.lane === focus.lane);
    const from = index < 0 ? 0 : index;
    const nextIndex =
      direction === "right" ? Math.min(columns.length - 1, from + 1) : Math.max(0, from - 1);
    const next = columns[nextIndex];
    const fromColumn = columns[from];
    if (!next || !fromColumn) return focus;
    if (next.cardIds.length === 0) return { lane: next.lane, cardId: null };
    const fromPos = focus.cardId == null ? 0 : Math.max(0, fromColumn.cardIds.indexOf(focus.cardId));
    const clamped = Math.min(fromPos < 0 ? 0 : fromPos, next.cardIds.length - 1);
    return { lane: next.lane, cardId: next.cardIds[clamped] ?? null };
  }

  const column = columns.find((item) => item.lane === focus.lane) ?? columns[0];
  if (!column) return focus;
  return moveVertical(column, focus.lane === column.lane ? focus : { lane: column.lane, cardId: null }, direction);
}

function plain(press: KeyPress): boolean {
  return !press.metaKey && !press.ctrlKey && !press.altKey;
}

function directionFor(press: KeyPress): Direction | null {
  if (!plain(press)) return null;
  switch (press.key) {
    case "ArrowDown":
    case "j":
    case "J":
      return "down";
    case "ArrowUp":
    case "k":
    case "K":
      return "up";
    case "ArrowRight":
    case "]":
    case "l":
    case "L":
      return "right";
    case "ArrowLeft":
    case "[":
    case "h":
    case "H":
      return "left";
    case "Home":
      return "home";
    case "End":
      return "end";
    default:
      return null;
  }
}

export function commandForKey(
  press: KeyPress,
  columns: readonly BoardColumn[],
  focus: FocusPoint | null,
): BoardCommand {
  if (press.terminal) return { type: "none" };
  if (press.typing) {
    if (press.key === "Escape") return { type: "close" };
    return { type: "none" };
  }
  const helpKey = press.key === "?" || (press.key === "/" && press.shiftKey);
  if (press.helpOpen) {
    if (press.key === "Escape") return { type: "close" };
    if (helpKey && plain(press)) return { type: "toggle-help" };
    return { type: "none" };
  }

  const direction = directionFor(press);
  if (direction && press.inInspector) return { type: "none" };
  if (direction) {
    const point = moveFocus(columns, focus, direction);
    if (!point || samePoint(point, focus)) return { type: "none" };
    return { type: "focus", point };
  }

  if (press.key === "Enter") {
    if (press.nativeControl || !focus?.cardId) return { type: "none" };
    return { type: "open-card", cardId: focus.cardId };
  }
  if (press.key === "Escape") return { type: "close" };
  if ((press.key === "n" || press.key === "N") && plain(press)) return { type: "new-idea" };
  if ((press.key === "a" || press.key === "A") && plain(press)) return { type: "toggle-audit" };
  if (helpKey && plain(press)) return { type: "toggle-help" };
  return { type: "none" };
}
