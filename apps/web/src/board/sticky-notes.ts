/**
 * Sticky-note rules for the board overlay.
 * The daemon appends the same rules to the sticky log. Notes do not change lanes.
 */

export const STICKY_STORAGE_PREFIX = "jarvis.sticky-notes.v1";
export const STICKY_MOCK_LABEL = "MOCK";
export const MAX_STICKY_NOTES = 12;
export const MAX_STICKY_TEXT = 280;
export const MAX_STICKY_OFFSET = 72;

export const STICKY_TONES = ["wait", "accent", "pass", "ink"] as const;
export type StickyTone = (typeof STICKY_TONES)[number];

export interface StickyNote {
  id: string;
  text: string;
  x: number;
  y: number;
  tone: StickyTone;
  card_id?: string;
}

export interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export type StickyReject = "empty" | "full" | "missing" | "card" | "error";

export type StickyAddResult =
  | { ok: true; notes: StickyNote[] }
  | { ok: false; reason: StickyReject; notes: StickyNote[] };

export type StickyCommand =
  | { op: "place"; text: string; card_id?: string }
  | { op: "move"; note_id: string; x: number; y: number }
  | { op: "edit"; note_id: string; text: string }
  | { op: "remove"; note_id: string };

const CARD_ID = /^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/;

export function normalizeCardId(cardId: string | undefined): { ok: true; card_id?: string } | { ok: false } {
  if (cardId == null) return { ok: true };
  const trimmed = cardId.trim();
  if (trimmed.length === 0) return { ok: true };
  if (!CARD_ID.test(trimmed)) return { ok: false };
  return { ok: true, card_id: trimmed };
}

export function stickyStorageKey(project: string): string {
  const trimmed = project.trim();
  return `${STICKY_STORAGE_PREFIX}:${trimmed.length > 0 ? trimmed : "jarvis"}`;
}

export function clampStickyOffset(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(MAX_STICKY_OFFSET, Math.max(0, value));
}

function isTone(value: unknown): value is StickyTone {
  return typeof value === "string" && (STICKY_TONES as readonly string[]).includes(value);
}

export function parseStickyNotes(raw: string | null): StickyNote[] {
  if (raw == null || raw.trim() === "") return [];
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  const notes: StickyNote[] = [];
  const seen = new Set<string>();
  for (const item of parsed) {
    if (notes.length >= MAX_STICKY_NOTES) break;
    if (!item || typeof item !== "object") continue;
    const record = item as Record<string, unknown>;
    if (typeof record.id !== "string" || record.id.trim() === "") continue;
    if (seen.has(record.id)) continue;
    if (typeof record.text !== "string") continue;
    const text = record.text.trim().slice(0, MAX_STICKY_TEXT);
    if (text.length === 0) continue;
    if (!isTone(record.tone)) continue;
    let card_id: string | undefined;
    if (record.card_id != null) {
      if (typeof record.card_id !== "string") continue;
      const card = normalizeCardId(record.card_id);
      if (!card.ok) continue;
      card_id = card.card_id;
    }
    seen.add(record.id);
    const note: StickyNote = {
      id: record.id,
      text,
      x: clampStickyOffset(typeof record.x === "number" ? record.x : 0),
      y: clampStickyOffset(typeof record.y === "number" ? record.y : 0),
      tone: record.tone,
    };
    if (card_id) note.card_id = card_id;
    notes.push(note);
  }
  return notes;
}

export function readStickyNotes(store: KeyValueStore, project: string): StickyNote[] {
  try {
    return parseStickyNotes(store.getItem(stickyStorageKey(project)));
  } catch {
    return [];
  }
}

export function writeStickyNotes(store: KeyValueStore, project: string, notes: StickyNote[]): void {
  try {
    store.setItem(stickyStorageKey(project), JSON.stringify(notes));
  } catch {
    // Local persistence is best-effort. The board event log stays untouched.
  }
}

function nextId(notes: StickyNote[], nowMs: number): string {
  const taken = new Set(notes.map((note) => note.id));
  let index = notes.length;
  let id = `note-${nowMs}-${index}`;
  while (taken.has(id)) {
    index += 1;
    id = `note-${nowMs}-${index}`;
  }
  return id;
}

export function addStickyNote(
  notes: StickyNote[],
  text: string,
  nowMs: number,
  cardId?: string,
): StickyAddResult {
  const trimmed = text.trim().slice(0, MAX_STICKY_TEXT);
  if (trimmed.length === 0) return { ok: false, reason: "empty", notes };
  if (notes.length >= MAX_STICKY_NOTES) return { ok: false, reason: "full", notes };
  const card = normalizeCardId(cardId);
  if (!card.ok) return { ok: false, reason: "card", notes };
  const index = notes.length;
  const note: StickyNote = {
    id: nextId(notes, nowMs),
    text: trimmed,
    x: clampStickyOffset(4 + (index % 4) * 18),
    y: clampStickyOffset(8 + (index % 3) * 20),
    tone: STICKY_TONES[index % STICKY_TONES.length] ?? "wait",
  };
  if (card.card_id) note.card_id = card.card_id;
  return { ok: true, notes: [...notes, note] };
}

export function editStickyNote(notes: StickyNote[], id: string, text: string): StickyAddResult {
  const trimmed = text.trim().slice(0, MAX_STICKY_TEXT);
  if (!notes.some((note) => note.id === id)) return { ok: false, reason: "missing", notes };
  if (trimmed.length === 0) return { ok: false, reason: "empty", notes };
  return {
    ok: true,
    notes: notes.map((note) => (note.id === id ? { ...note, text: trimmed } : note)),
  };
}

export function removeStickyNote(notes: StickyNote[], id: string): StickyNote[] {
  return notes.filter((note) => note.id !== id);
}

export function moveStickyNote(notes: StickyNote[], id: string, x: number, y: number): StickyNote[] {
  return notes.map((note) =>
    note.id === id ? { ...note, x: clampStickyOffset(x), y: clampStickyOffset(y) } : note,
  );
}
