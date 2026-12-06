import {
  CHORD_MS,
  SHORTCUTS,
  helpGroups,
  idleChord,
  moveBoardCursor,
  moveTerminalCursor,
  resolveShortcut,
  type KeyInput,
  type ShortcutBinding,
} from "./shortcuts.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL: ${name}${detail ? ` — ${detail}` : ""}`);
    return;
  }
  console.log(`PASS: ${name}`);
}

function key(partial: Partial<KeyInput> & Pick<KeyInput, "key">): KeyInput {
  return {
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    typing: false,
    ...partial,
  };
}

function singleKey(token: string): KeyInput {
  if (token === "escape") return key({ key: "Escape" });
  if (token === "enter") return key({ key: "Enter" });
  if (token === "down") return key({ key: "ArrowDown" });
  if (token === "up") return key({ key: "ArrowUp" });
  if (token === "left") return key({ key: "ArrowLeft" });
  if (token === "right") return key({ key: "ArrowRight" });
  if (token.startsWith("mod+")) return key({ key: token.slice(4), ctrlKey: true });
  return key({ key: token });
}

function tokensResolve(surface: ShortcutBinding["surfaces"][number], items: readonly ShortcutBinding[]): boolean {
  return items.every((item) =>
    item.tokens.every((token) => {
      if (token.includes(" ")) return true;
      const result = resolveShortcut(surface, singleKey(token), idleChord(), 0, false);
      return result.action === item.action && result.handled;
    }),
  );
}

const boardIds = [
  "board-help",
  "board-close",
  "board-next",
  "board-prev",
  "board-next-lane",
  "board-prev-lane",
  "board-open",
  "board-new-idea",
  "board-needs-you",
];
const controlIds = [
  "control-help",
  "control-close",
  "control-next",
  "control-prev",
  "control-open",
  "control-waiting",
  "control-filter",
];
const modeIds = ["mode-board", "mode-control"];

const boardBindings = SHORTCUTS.filter((item) => item.group === "board");
const controlBindings = SHORTCUTS.filter((item) => item.group === "control-room");
const modeBindings = SHORTCUTS.filter((item) => item.group === "modes");

check(
  "The shortcut map lists every board navigation binding",
  JSON.stringify(boardBindings.map((item) => item.id)) === JSON.stringify(boardIds) &&
    boardBindings.every((item) => item.label.length > 0 && item.keys.length > 0 && item.surfaces.includes("board")) &&
    tokensResolve("board", boardBindings),
);

check(
  "The shortcut map lists every control room navigation binding",
  JSON.stringify(controlBindings.map((item) => item.id)) === JSON.stringify(controlIds) &&
    controlBindings.every(
      (item) => item.label.length > 0 && item.keys.length > 0 && item.surfaces.includes("control-room"),
    ) &&
    tokensResolve("control-room", controlBindings) &&
    resolveShortcut("board", key({ key: "w" }), idleChord(), 0, false).action === null &&
    resolveShortcut("control-room", key({ key: "h" }), idleChord(), 0, false).action === null,
);

const boardHelp = resolveShortcut("board", key({ key: "?" }), idleChord(), 0, false);
const boardHelpShift = resolveShortcut("board", key({ key: "/", shiftKey: true }), idleChord(), 0, false);
const controlHelp = resolveShortcut("control-room", key({ key: "?" }), idleChord(), 0, false);
const boardHelpAgain = resolveShortcut("board", key({ key: "?" }), idleChord(), 0, true);
check(
  "? resolves to the help action on the board and the control room",
  boardHelp.action === "help" &&
    boardHelpShift.action === "help" &&
    controlHelp.action === "help" &&
    boardHelpAgain.action === "help" &&
    resolveShortcut("board", key({ key: "j" }), idleChord(), 0, true).action === null &&
    resolveShortcut("board", key({ key: "Escape" }), idleChord(), 0, true).action === "close",
);

const lanes = [
  { lane: "ideas", cardIds: ["idea-a"] },
  { lane: "specced", cardIds: [] },
  { lane: "ready", cardIds: ["ready-a", "ready-b"] },
  { lane: "needs_you", cardIds: ["pty-pool", "auth-fix"] },
  { lane: "review", cardIds: ["rev-a"] },
];

const first = moveBoardCursor(lanes, null, "next");
const second = moveBoardCursor(lanes, first.cardId, "next");
const third = moveBoardCursor(lanes, second.cardId, "next");
const back = moveBoardCursor(lanes, third.cardId, "prev");
const down = moveBoardCursor(lanes, null, "next");
const end = moveBoardCursor(lanes, "rev-a", "next");
const start = moveBoardCursor(lanes, "idea-a", "prev");
check(
  "j and k move the board cursor in lane order and stop at the ends",
  first.cardId === "idea-a" &&
    first.lane === "ideas" &&
    second.cardId === "ready-a" &&
    third.cardId === "ready-b" &&
    back.cardId === "ready-a" &&
    down.cardId === "idea-a" &&
    end.cardId === "rev-a" &&
    start.cardId === "idea-a" &&
    resolveShortcut("board", key({ key: "j" }), idleChord(), 0, false).action === "next" &&
    resolveShortcut("board", key({ key: "ArrowDown" }), idleChord(), 0, false).action === "next" &&
    resolveShortcut("board", key({ key: "k" }), idleChord(), 0, false).action === "prev" &&
    resolveShortcut("board", key({ key: "ArrowUp" }), idleChord(), 0, false).action === "prev",
);

const nextLane = moveBoardCursor(lanes, "idea-a", "next-lane");
const prevLane = moveBoardCursor(lanes, "ready-b", "prev-lane");
const lastLane = moveBoardCursor(lanes, "rev-a", "next-lane");
check(
  "h and l move to the first card of the neighbouring lane",
  nextLane.cardId === "ready-a" &&
    nextLane.lane === "ready" &&
    prevLane.cardId === "idea-a" &&
    prevLane.lane === "ideas" &&
    lastLane.cardId === "rev-a" &&
    resolveShortcut("board", key({ key: "l" }), idleChord(), 0, false).action === "next-lane" &&
    resolveShortcut("board", key({ key: "ArrowRight" }), idleChord(), 0, false).action === "next-lane" &&
    resolveShortcut("board", key({ key: "h" }), idleChord(), 0, false).action === "prev-lane" &&
    resolveShortcut("board", key({ key: "ArrowLeft" }), idleChord(), 0, false).action === "prev-lane",
);

const armed = resolveShortcut("board", key({ key: "g" }), idleChord(), 1_000, false);
const needs = resolveShortcut("board", key({ key: "n" }), armed.chord, 1_000 + 50, false);
const moved = moveBoardCursor(lanes, "rev-a", "needs-you");
const stale = resolveShortcut("board", key({ key: "g" }), idleChord(), 2_000, false);
const late = resolveShortcut("board", key({ key: "n" }), stale.chord, 2_000 + CHORD_MS + 1, false);
const emptyNeeds = moveBoardCursor(
  [
    { lane: "ideas", cardIds: ["idea-a"] },
    { lane: "needs_you", cardIds: [] },
  ],
  "idea-a",
  "needs-you",
);
const interrupted = resolveShortcut("board", key({ key: "j" }), armed.chord, 1_100, false);
check(
  "g then n selects the first Needs you card",
  armed.action === null &&
    armed.handled &&
    armed.chord.armed === "g" &&
    needs.action === "needs-you" &&
    moved.cardId === "pty-pool" &&
    moved.lane === "needs_you" &&
    late.action === "new-idea" &&
    emptyNeeds.cardId === null &&
    emptyNeeds.lane === "needs_you" &&
    interrupted.action === "next",
);

const typed = resolveShortcut("board", key({ key: "j", typing: true }), idleChord(), 0, false);
const typedHelp = resolveShortcut("board", key({ key: "?", typing: true }), idleChord(), 0, false);
const typedEscape = resolveShortcut("board", key({ key: "Escape", typing: true }), idleChord(), 0, false);
const typedMode = resolveShortcut("control-room", key({ key: "2", ctrlKey: true, typing: true }), idleChord(), 0, false);
check(
  "A key pressed in a text field does not navigate",
  typed.action === null &&
    typed.handled === false &&
    typedHelp.action === null &&
    typedEscape.action === "close" &&
    typedMode.action === "go-board" &&
    resolveShortcut("board", key({ key: "j", altKey: true }), idleChord(), 0, false).action === null,
);

const terminals = [
  { id: "term-a", needsInput: false },
  { id: "term-b", needsInput: true },
  { id: "term-c", needsInput: false },
  { id: "term-d", needsInput: true },
];
const termNext = moveTerminalCursor(terminals, null, "next");
const termSecond = moveTerminalCursor(terminals, termNext, "next");
const termBack = moveTerminalCursor(terminals, termSecond, "prev");
const termEnd = moveTerminalCursor(terminals, "term-d", "next");
const waiting = moveTerminalCursor(terminals, null, "next-waiting");
const waitingNext = moveTerminalCursor(terminals, waiting, "next-waiting");
const waitingWrap = moveTerminalCursor(terminals, "term-d", "next-waiting");
const noneWaiting = moveTerminalCursor(
  [
    { id: "term-a", needsInput: false },
    { id: "term-c", needsInput: false },
  ],
  "term-a",
  "next-waiting",
);
const emptyWall = moveTerminalCursor([], null, "next");
check(
  "j and k move the control room cursor and w selects the next waiting terminal",
  termNext === "term-a" &&
    termSecond === "term-b" &&
    termBack === "term-a" &&
    termEnd === "term-d" &&
    waiting === "term-b" &&
    waitingNext === "term-d" &&
    waitingWrap === "term-b" &&
    noneWaiting === "term-a" &&
    emptyWall === null &&
    resolveShortcut("control-room", key({ key: "w" }), idleChord(), 0, false).action === "next-waiting" &&
    resolveShortcut("control-room", key({ key: "/" }), idleChord(), 0, false).action === "search" &&
    moveTerminalCursor(terminals, "term-c", "open") === "term-c",
);

const boardGroups = helpGroups("board");
const controlGroups = helpGroups("control-room");
const boardIdsFromHelp = boardGroups.flatMap((group) => group.shortcuts.map((item) => item.id));
const controlIdsFromHelp = controlGroups.flatMap((group) => group.shortcuts.map((item) => item.id));
check(
  "The help overlay lists the same shortcut ids as the map",
  JSON.stringify(boardIdsFromHelp) === JSON.stringify(SHORTCUTS.map((item) => item.id)) &&
    JSON.stringify(controlIdsFromHelp) === JSON.stringify(SHORTCUTS.map((item) => item.id)) &&
    boardGroups.find((group) => group.group === "board")?.current === true &&
    boardGroups.find((group) => group.group === "control-room")?.current === false &&
    controlGroups.find((group) => group.group === "control-room")?.current === true &&
    JSON.stringify(modeBindings.map((item) => item.id)) === JSON.stringify(modeIds),
);

const ctrlBoard = resolveShortcut("board", key({ key: "2", ctrlKey: true }), idleChord(), 0, false);
const metaControl = resolveShortcut("control-room", key({ key: "4", metaKey: true }), idleChord(), 0, false);
const ctrlControl = resolveShortcut("board", key({ key: "4", ctrlKey: true }), idleChord(), 0, false);
check(
  "Cmd/Ctrl+2 opens the board and Cmd/Ctrl+4 opens the Control Room",
  ctrlBoard.action === "go-board" &&
    metaControl.action === "go-control-room" &&
    ctrlControl.action === "go-control-room" &&
    modeBindings.every((item) => item.surfaces.includes("board") && item.surfaces.includes("control-room")),
);

if (failed > 0) throw new Error(`${failed} shortcut checks failed`);
