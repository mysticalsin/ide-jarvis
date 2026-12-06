/**
 * Acceptance checks for the local sticky-notes overlay.
 * Each name is one criterion. This file does not claim a story pass.
 */
import {
  addStickyNote,
  clampStickyOffset,
  editStickyNote,
  MAX_STICKY_NOTES,
  MAX_STICKY_OFFSET,
  MAX_STICKY_TEXT,
  moveStickyNote,
  parseStickyNotes,
  readStickyNotes,
  removeStickyNote,
  STICKY_MOCK_LABEL,
  stickyStorageKey,
  writeStickyNotes,
  type KeyValueStore,
} from "./sticky-notes.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

class MemoryStore implements KeyValueStore {
  private readonly items = new Map<string, string>();
  getItem(key: string): string | null {
    return this.items.has(key) ? (this.items.get(key) ?? null) : null;
  }
  setItem(key: string, value: string): void {
    this.items.set(key, value);
  }
}

check("the overlay is marked MOCK", STICKY_MOCK_LABEL === "MOCK");

check(
  "notes are stored under a project key",
  stickyStorageKey("jarvis") === "jarvis.sticky-notes.v1:jarvis" &&
    stickyStorageKey("  alpha  ") === "jarvis.sticky-notes.v1:alpha" &&
    stickyStorageKey("   ") === "jarvis.sticky-notes.v1:jarvis",
);

const store = new MemoryStore();
const added = addStickyNote([], "  hold the merge  ", 1_700_000_000_000);
check("adding a note keeps its trimmed text", added.ok === true && added.notes[0]?.text === "hold the merge");
check("a new note has an id and a tone", added.ok === true && added.notes[0]?.id === "note-1700000000000-0" && added.notes[0]?.tone === "wait");
if (added.ok) writeStickyNotes(store, "alpha", added.notes);

check(
  "reloading the same store returns the same notes",
  JSON.stringify(readStickyNotes(store, "alpha")) === JSON.stringify(added.notes),
);
check("another project does not read those notes", readStickyNotes(store, "beta").length === 0);

const empty = addStickyNote(added.notes, "   ", 2);
check("empty sticky text is not stored", empty.ok === false && empty.reason === "empty" && empty.notes.length === added.notes.length);

let capped = added.notes;
let blocked = false;
for (let index = 1; index <= MAX_STICKY_NOTES; index += 1) {
  const result = addStickyNote(capped, `note ${index}`, 2_000 + index);
  if (!result.ok) {
    blocked = result.reason === "full";
    break;
  }
  capped = result.notes;
}
check("the overlay keeps at most 12 notes", capped.length === MAX_STICKY_NOTES && blocked);

const longText = "x".repeat(MAX_STICKY_TEXT + 40);
const trimmed = addStickyNote([], longText, 3);
check(
  "a note longer than 280 characters is trimmed",
  trimmed.ok === true && trimmed.notes[0]?.text.length === MAX_STICKY_TEXT,
);

check("malformed local storage reads as no notes", parseStickyNotes("{").length === 0 && parseStickyNotes("[]").length === 0);
check(
  "a note with a bad tone is dropped",
  parseStickyNotes(JSON.stringify([{ id: "n", text: "hi", x: 1, y: 1, tone: "neon" }])).length === 0,
);

const moved = moveStickyNote(added.ok ? added.notes : [], added.ok ? added.notes[0].id : "", 120, -4);
check(
  "moving a note clamps it onto the board",
  moved[0]?.x === MAX_STICKY_OFFSET && moved[0]?.y === 0 && clampStickyOffset(Number.NaN) === 0,
);

const removed = removeStickyNote(added.ok ? added.notes : [], added.ok ? added.notes[0].id : "");
writeStickyNotes(store, "alpha", removed);
check(
  "removing a note drops it from the stored list",
  removed.length === 0 && readStickyNotes(store, "alpha").length === 0,
);

const broken = new MemoryStore();
broken.getItem = () => {
  throw new Error("storage blocked");
};
check("a storage read failure returns no notes", readStickyNotes(broken, "alpha").length === 0);

const edited = editStickyNote(added.ok ? added.notes : [], added.ok ? added.notes[0].id : "", "  hold the merge today  ");
check(
  "editing a note keeps the trimmed text",
  edited.ok === true && edited.notes[0]?.text === "hold the merge today",
);
const blankEdit = editStickyNote(added.ok ? added.notes : [], added.ok ? added.notes[0].id : "", "  ");
check("empty sticky text is not stored on edit", blankEdit.ok === false && blankEdit.reason === "empty");

const pinned = addStickyNote([], "on the card", 4, "ship");
check("a note can name a card", pinned.ok === true && pinned.notes[0]?.card_id === "ship");
const badCard = addStickyNote([], "nope", 5, "../x");
check("a bad card id is rejected", badCard.ok === false && badCard.reason === "card" && badCard.notes.length === 0);

if (failed > 0) {
  throw new Error(`${failed} sticky-note acceptance checks failed`);
}
