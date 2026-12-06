/** Keyboard map for the board and the Control Room. The help overlay renders this list. */

export type Surface = "board" | "control-room";

export type NavAction =
  | "help"
  | "close"
  | "next"
  | "prev"
  | "next-lane"
  | "prev-lane"
  | "open"
  | "new-idea"
  | "needs-you"
  | "next-waiting"
  | "search"
  | "go-board"
  | "go-control-room";

export type ShortcutGroup = "board" | "control-room" | "modes";

export interface ShortcutBinding {
  id: string;
  keys: string;
  label: string;
  group: ShortcutGroup;
  surfaces: readonly Surface[];
  tokens: readonly string[];
  action: NavAction;
}

/** A two-key sequence stays armed for this long. */
export const CHORD_MS = 800;

export const SHORTCUTS: readonly ShortcutBinding[] = [
  {
    id: "board-help",
    keys: "?",
    label: "Show keyboard shortcuts",
    group: "board",
    surfaces: ["board"],
    tokens: ["?"],
    action: "help",
  },
  {
    id: "board-close",
    keys: "Esc",
    label: "Close the overlay, the idea form, or the card",
    group: "board",
    surfaces: ["board"],
    tokens: ["escape"],
    action: "close",
  },
  {
    id: "board-next",
    keys: "j or ↓",
    label: "Next card",
    group: "board",
    surfaces: ["board"],
    tokens: ["j", "down"],
    action: "next",
  },
  {
    id: "board-prev",
    keys: "k or ↑",
    label: "Previous card",
    group: "board",
    surfaces: ["board"],
    tokens: ["k", "up"],
    action: "prev",
  },
  {
    id: "board-next-lane",
    keys: "l or →",
    label: "Next lane",
    group: "board",
    surfaces: ["board"],
    tokens: ["l", "right"],
    action: "next-lane",
  },
  {
    id: "board-prev-lane",
    keys: "h or ←",
    label: "Previous lane",
    group: "board",
    surfaces: ["board"],
    tokens: ["h", "left"],
    action: "prev-lane",
  },
  {
    id: "board-open",
    keys: "Enter",
    label: "Open the card",
    group: "board",
    surfaces: ["board"],
    tokens: ["enter"],
    action: "open",
  },
  {
    id: "board-new-idea",
    keys: "n",
    label: "New idea",
    group: "board",
    surfaces: ["board"],
    tokens: ["n"],
    action: "new-idea",
  },
  {
    id: "board-needs-you",
    keys: "g n",
    label: "Go to Needs you",
    group: "board",
    surfaces: ["board"],
    tokens: ["g n"],
    action: "needs-you",
  },
  {
    id: "control-help",
    keys: "?",
    label: "Show keyboard shortcuts",
    group: "control-room",
    surfaces: ["control-room"],
    tokens: ["?"],
    action: "help",
  },
  {
    id: "control-close",
    keys: "Esc",
    label: "Close the overlay or the selection",
    group: "control-room",
    surfaces: ["control-room"],
    tokens: ["escape"],
    action: "close",
  },
  {
    id: "control-next",
    keys: "j or ↓",
    label: "Next terminal",
    group: "control-room",
    surfaces: ["control-room"],
    tokens: ["j", "down"],
    action: "next",
  },
  {
    id: "control-prev",
    keys: "k or ↑",
    label: "Previous terminal",
    group: "control-room",
    surfaces: ["control-room"],
    tokens: ["k", "up"],
    action: "prev",
  },
  {
    id: "control-open",
    keys: "Enter",
    label: "Open the terminal",
    group: "control-room",
    surfaces: ["control-room"],
    tokens: ["enter"],
    action: "open",
  },
  {
    id: "control-waiting",
    keys: "w",
    label: "Next terminal waiting for input",
    group: "control-room",
    surfaces: ["control-room"],
    tokens: ["w"],
    action: "next-waiting",
  },
  {
    id: "control-filter",
    keys: "/",
    label: "Filter terminals",
    group: "control-room",
    surfaces: ["control-room"],
    tokens: ["/"],
    action: "search",
  },
  {
    id: "mode-board",
    keys: "Cmd/Ctrl+2",
    label: "Open the board",
    group: "modes",
    surfaces: ["board", "control-room"],
    tokens: ["mod+2"],
    action: "go-board",
  },
  {
    id: "mode-control",
    keys: "Cmd/Ctrl+4",
    label: "Open the Control Room",
    group: "modes",
    surfaces: ["board", "control-room"],
    tokens: ["mod+4"],
    action: "go-control-room",
  },
];

export interface KeyInput {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  typing: boolean;
}

export interface ChordState {
  armed: string | null;
  at: number;
}

export interface ResolveResult {
  action: NavAction | null;
  chord: ChordState;
  handled: boolean;
}

export function idleChord(): ChordState {
  return { armed: null, at: 0 };
}

export interface HelpGroup {
  group: ShortcutGroup;
  title: string;
  current: boolean;
  shortcuts: readonly ShortcutBinding[];
}

const GROUP_TITLE: Record<ShortcutGroup, string> = {
  board: "Board",
  "control-room": "Control Room",
  modes: "Modes",
};

export function helpGroups(current: Surface): HelpGroup[] {
  const order: ShortcutGroup[] = ["board", "control-room", "modes"];
  const currentGroup: ShortcutGroup = current === "board" ? "board" : "control-room";
  return order.map((group) => ({
    group,
    title: GROUP_TITLE[group],
    current: group === currentGroup,
    shortcuts: SHORTCUTS.filter((item) => item.group === group),
  }));
}

export function modeHref(action: "go-board" | "go-control-room", search: string): string {
  const path = action === "go-board" ? "/board" : "/control-room";
  const query = search.startsWith("?") ? search.slice(1) : search;
  return query ? `${path}?${query}` : path;
}

export interface LaneSlice {
  lane: string;
  cardIds: string[];
}

export interface CursorMove {
  cardId: string | null;
  lane: string | null;
}

export function moveBoardCursor(
  lanes: readonly LaneSlice[],
  selected: string | null,
  action: "next" | "prev" | "next-lane" | "prev-lane" | "needs-you" | "open",
): CursorMove {
  const cards = lanes.flatMap((lane) => lane.cardIds.map((cardId) => ({ lane: lane.lane, cardId })));
  const index = selected == null ? -1 : cards.findIndex((card) => card.cardId === selected);

  if (action === "needs-you") {
    const lane = lanes.find((item) => item.lane === "needs_you");
    return { cardId: lane?.cardIds[0] ?? null, lane: "needs_you" };
  }

  if (action === "open") {
    if (index >= 0) return { cardId: cards[index].cardId, lane: cards[index].lane };
    return cards[0] ? { cardId: cards[0].cardId, lane: cards[0].lane } : { cardId: null, lane: lanes[0]?.lane ?? null };
  }

  if (action === "next" || action === "prev") {
    if (cards.length === 0) return { cardId: null, lane: null };
    if (index < 0) {
      const pick = action === "next" ? cards[0] : cards[cards.length - 1];
      return { cardId: pick.cardId, lane: pick.lane };
    }
    const step = action === "next" ? 1 : -1;
    const next = index + step;
    if (next < 0 || next >= cards.length) return { cardId: cards[index].cardId, lane: cards[index].lane };
    return { cardId: cards[next].cardId, lane: cards[next].lane };
  }

  const occupied = lanes.filter((lane) => lane.cardIds.length > 0);
  if (occupied.length === 0) return { cardId: null, lane: null };
  const currentLane = index >= 0 ? cards[index].lane : null;
  const laneIndex = currentLane == null ? -1 : occupied.findIndex((lane) => lane.lane === currentLane);
  const step = action === "next-lane" ? 1 : -1;
  let target = laneIndex + step;
  if (laneIndex < 0) target = action === "next-lane" ? 0 : occupied.length - 1;
  if (target < 0 || target >= occupied.length) target = laneIndex < 0 ? 0 : laneIndex;
  const lane = occupied[target];
  return { cardId: lane.cardIds[0] ?? null, lane: lane.lane };
}

export interface TerminalSlice {
  id: string;
  needsInput: boolean;
}

export function moveTerminalCursor(
  terminals: readonly TerminalSlice[],
  selected: string | null,
  action: "next" | "prev" | "next-waiting" | "open",
): string | null {
  if (terminals.length === 0) return null;
  const index = selected == null ? -1 : terminals.findIndex((terminal) => terminal.id === selected);

  if (action === "open") return index >= 0 ? terminals[index].id : terminals[0].id;

  if (action === "next" || action === "prev") {
    if (index < 0) return action === "next" ? terminals[0].id : terminals[terminals.length - 1].id;
    const step = action === "next" ? 1 : -1;
    const next = index + step;
    if (next < 0 || next >= terminals.length) return terminals[index].id;
    return terminals[next].id;
  }

  const start = index < 0 ? 0 : index + 1;
  for (let i = start; i < terminals.length; i += 1) {
    if (terminals[i].needsInput) return terminals[i].id;
  }
  for (let i = 0; i < start; i += 1) {
    if (terminals[i].needsInput) return terminals[i].id;
  }
  return index >= 0 ? terminals[index].id : null;
}

function keyToken(input: KeyInput): string | null {
  if (input.altKey) return null;
  if (input.metaKey || input.ctrlKey) {
    if (/^[0-9]$/.test(input.key) && !input.shiftKey) return `mod+${input.key}`;
    return null;
  }
  if (input.key === "Escape") return "escape";
  if (input.key === "Enter") return "enter";
  if (input.key === "ArrowDown") return "down";
  if (input.key === "ArrowUp") return "up";
  if (input.key === "ArrowLeft") return "left";
  if (input.key === "ArrowRight") return "right";
  if (input.key === "?" || (input.key === "/" && input.shiftKey)) return "?";
  if (input.key === "/") return "/";
  if (input.shiftKey) return null;
  if (/^[a-z]$/.test(input.key)) return input.key;
  return null;
}

function bindingFor(surface: Surface, token: string): ShortcutBinding | undefined {
  return SHORTCUTS.find((item) => item.surfaces.includes(surface) && item.tokens.includes(token));
}

function chordHeads(surface: Surface): string[] {
  const heads: string[] = [];
  for (const item of SHORTCUTS) {
    if (!item.surfaces.includes(surface)) continue;
    for (const token of item.tokens) {
      const [head, tail] = token.split(" ");
      if (tail && !heads.includes(head)) heads.push(head);
    }
  }
  return heads;
}

function quiet(chord: ChordState = idleChord()): ResolveResult {
  return { action: null, chord, handled: false };
}

export function resolveShortcut(
  surface: Surface,
  input: KeyInput,
  chord: ChordState,
  now: number,
  helpOpen: boolean,
): ResolveResult {
  const token = keyToken(input);
  if (!token) return quiet();

  const mode = token.startsWith("mod+");
  if (input.typing && !mode && token !== "escape") return quiet();

  if (helpOpen && token !== "?" && token !== "escape") {
    return { action: null, chord: idleChord(), handled: true };
  }

  const armed = chord.armed && now - chord.at <= CHORD_MS ? chord.armed : null;
  if (armed) {
    const hit = bindingFor(surface, `${armed} ${token}`);
    if (hit) return { action: hit.action, chord: idleChord(), handled: true };
  }

  if (!bindingFor(surface, token) && chordHeads(surface).includes(token)) {
    return { action: null, chord: { armed: token, at: now }, handled: true };
  }

  const hit = bindingFor(surface, token);
  if (!hit) return quiet();
  return { action: hit.action, chord: idleChord(), handled: true };
}
