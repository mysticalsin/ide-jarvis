import {
  commandForKey,
  firstFocus,
  isTabStop,
  isTypingTarget,
  moveFocus,
  resolveFocus,
  type BoardColumn,
  type FocusPoint,
  type KeyPress,
} from "./keys.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

const columns: BoardColumn[] = [
  { lane: "ideas", cardIds: [] },
  { lane: "working", cardIds: ["auth-fix", "pty-pool"] },
  { lane: "needs_you", cardIds: ["wait-1"] },
  { lane: "dropped", cardIds: [] },
];

const base: KeyPress = {
  key: "",
  typing: false,
  terminal: false,
  nativeControl: false,
  inInspector: false,
  helpOpen: false,
};

function press(key: string, extra: Partial<KeyPress> = {}): KeyPress {
  return { ...base, key, ...extra };
}

function at(lane: string, cardId: string | null): FocusPoint {
  return { lane, cardId };
}

check(
  "AC-keys-first-arrow lands on the first card",
  commandForKey(press("ArrowDown"), columns, null).type === "focus" &&
    (commandForKey(press("ArrowDown"), columns, null) as { point: FocusPoint }).point.cardId === "auth-fix",
);

const down = moveFocus(columns, at("working", "auth-fix"), "down");
const up = moveFocus(columns, at("working", "pty-pool"), "up");
check(
  "AC-keys-arrows move to the next and previous card in the lane",
  down?.cardId === "pty-pool" && up?.cardId === "auth-fix",
);

const right = moveFocus(columns, at("working", "pty-pool"), "right");
const left = moveFocus(columns, at("needs_you", "wait-1"), "left");
check(
  "AC-keys-arrows move across lanes and clamp the card index",
  right?.lane === "needs_you" && right.cardId === "wait-1" && left?.lane === "working" && left.cardId === "auth-fix",
);

check(
  "AC-keys-hjkl match the arrow keys",
  commandForKey(press("j"), columns, at("working", "auth-fix")).type === "focus" &&
    (commandForKey(press("j"), columns, at("working", "auth-fix")) as { point: FocusPoint }).point.cardId ===
      "pty-pool" &&
    (commandForKey(press("k"), columns, at("working", "pty-pool")) as { point: FocusPoint }).point.cardId ===
      "auth-fix" &&
    (commandForKey(press("l"), columns, at("working", "auth-fix")) as { point: FocusPoint }).point.lane ===
      "needs_you" &&
    (commandForKey(press("h"), columns, at("needs_you", "wait-1")) as { point: FocusPoint }).point.lane ===
      "working",
);

check(
  "AC-keys-home-end jump within the lane",
  moveFocus(columns, at("working", "auth-fix"), "end")?.cardId === "pty-pool" &&
    moveFocus(columns, at("working", "pty-pool"), "home")?.cardId === "auth-fix",
);

const ontoEmpty = moveFocus(columns, at("needs_you", "wait-1"), "right");
const backFromEmpty = moveFocus(columns, at("dropped", null), "left");
check(
  "AC-keys-empty-lane focuses the lane header and can move back",
  ontoEmpty?.lane === "dropped" &&
    ontoEmpty.cardId === null &&
    backFromEmpty?.lane === "needs_you" &&
    backFromEmpty.cardId === "wait-1",
);

check(
  "AC-keys-brackets move between lanes",
  (commandForKey(press("]"), columns, at("working", "auth-fix")) as { point: FocusPoint }).point.lane ===
    "needs_you" &&
    (commandForKey(press("["), columns, at("needs_you", "wait-1")) as { point: FocusPoint }).point.lane ===
      "working",
);

check(
  "AC-keys-enter opens the focused card",
  commandForKey(press("Enter"), columns, at("working", "pty-pool")).type === "open-card" &&
    (commandForKey(press("Enter"), columns, at("working", "pty-pool")) as { cardId: string }).cardId === "pty-pool",
);

check(
  "AC-keys-enter on a control does not open the card",
  commandForKey(press("Enter", { nativeControl: true }), columns, at("working", "pty-pool")).type === "none" &&
    commandForKey(press("Enter"), columns, at("dropped", null)).type === "none",
);

check(
  "AC-keys-typing ignores movement and the new idea shortcut",
  commandForKey(press("ArrowDown", { typing: true }), columns, at("working", "auth-fix")).type === "none" &&
    commandForKey(press("n", { typing: true }), columns, at("working", "auth-fix")).type === "none" &&
    commandForKey(press("a", { typing: true }), columns, at("working", "auth-fix")).type === "none" &&
    commandForKey(press("j", { typing: true }), columns, at("working", "auth-fix")).type === "none",
);

check(
  "AC-keys-escape in a field closes the overlay",
  commandForKey(press("Escape", { typing: true }), columns, at("working", "auth-fix")).type === "close",
);

check(
  "AC-keys-terminal keeps every key including Escape",
  commandForKey(press("Escape", { typing: true, terminal: true }), columns, at("working", "auth-fix")).type ===
    "none" &&
    commandForKey(press("n", { terminal: true }), columns, at("working", "auth-fix")).type === "none" &&
    commandForKey(press("ArrowDown", { terminal: true }), columns, at("working", "auth-fix")).type === "none",
);

check(
  "AC-keys-new-idea opens from n and ignores modifiers",
  commandForKey(press("n"), columns, null).type === "new-idea" &&
    commandForKey(press("n", { metaKey: true }), columns, null).type === "none" &&
    commandForKey(press("n", { ctrlKey: true }), columns, null).type === "none",
);

check(
  "AC-keys-audit toggles from a",
  commandForKey(press("a"), columns, at("working", "auth-fix")).type === "toggle-audit" &&
    commandForKey(press("a", { altKey: true }), columns, at("working", "auth-fix")).type === "none",
);

check(
  "AC-keys-help toggles from question mark",
  commandForKey(press("?"), columns, null).type === "toggle-help" &&
    commandForKey(press("/", { shiftKey: true }), columns, null).type === "toggle-help",
);

check(
  "AC-keys-help-open handles only Escape and question mark",
  commandForKey(press("Escape", { helpOpen: true }), columns, at("working", "auth-fix")).type === "close" &&
    commandForKey(press("?", { helpOpen: true }), columns, at("working", "auth-fix")).type === "toggle-help" &&
    commandForKey(press("n", { helpOpen: true }), columns, at("working", "auth-fix")).type === "none" &&
    commandForKey(press("ArrowDown", { helpOpen: true }), columns, at("working", "auth-fix")).type === "none",
);

check(
  "AC-keys-escape closes when the board is focused",
  commandForKey(press("Escape"), columns, at("working", "auth-fix")).type === "close",
);

const moved = resolveFocus(
  [
    { lane: "working", cardIds: ["auth-fix"] },
    { lane: "needs_you", cardIds: ["pty-pool"] },
  ],
  at("working", "pty-pool"),
);
check(
  "AC-focus-follow keeps a card that changed lanes",
  moved?.lane === "needs_you" && moved.cardId === "pty-pool",
);

const gone = resolveFocus([{ lane: "working", cardIds: ["auth-fix"] }], at("working", "pty-pool"));
check(
  "AC-focus-follow lands on the lane when the card is gone",
  gone?.lane === "working" && gone.cardId === "auth-fix",
);

const stops = columns.flatMap((column) => [
  isTabStop(columns, at("working", "pty-pool"), column.lane, null),
  ...column.cardIds.map((id) => isTabStop(columns, at("working", "pty-pool"), column.lane, id)),
]);
check(
  "AC-focus-roving keeps a single tab stop on the focused card",
  stops.filter(Boolean).length === 1 && isTabStop(columns, at("working", "pty-pool"), "working", "pty-pool"),
);

check(
  "AC-focus-roving defaults the tab stop to the first card",
  isTabStop(columns, null, "working", "auth-fix") && firstFocus(columns)?.cardId === "auth-fix",
);

check(
  "AC-keys-typing-target treats fields and terminals as typing",
  isTypingTarget({ tagName: "INPUT", inTerminal: false }) &&
    isTypingTarget({ tagName: "TEXTAREA", inTerminal: false }) &&
    isTypingTarget({ tagName: "SELECT", inTerminal: false }) &&
    isTypingTarget({ tagName: "DIV", isContentEditable: true, inTerminal: false }) &&
    isTypingTarget({ tagName: "TEXTAREA", inTerminal: true }) &&
    !isTypingTarget({ tagName: "ARTICLE", inTerminal: false }),
);

check(
  "AC-keys-modified-arrows do not move focus",
  commandForKey(press("ArrowDown", { metaKey: true }), columns, at("working", "auth-fix")).type === "none",
);

check(
  "AC-keys-inspector arrows stay in the inspector",
  commandForKey(press("ArrowRight", { inInspector: true }), columns, at("working", "auth-fix")).type === "none" &&
    commandForKey(press("Escape", { inInspector: true }), columns, at("working", "auth-fix")).type === "close",
);

if (failed > 0) {
  throw new Error(`${failed} board key checks failed`);
}
