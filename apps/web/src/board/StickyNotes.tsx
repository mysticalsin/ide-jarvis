import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type FormEvent,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { flushSync } from "react-dom";
import {
  addStickyNote,
  editStickyNote,
  moveStickyNote,
  STICKY_MOCK_LABEL,
  stickyStorageKey,
  type StickyCommand,
  type StickyNote,
  type StickyReject,
} from "./sticky-notes";

interface StickyNotesContextValue {
  project: string;
  open: boolean;
  notes: StickyNote[];
  draft: string;
  cardDraft: string;
  editing: string | null;
  rejected: "" | StickyReject;
  toggle: () => void;
  setDraft: (value: string) => void;
  setCardDraft: (value: string) => void;
  beginEdit: (note: StickyNote) => void;
  save: () => void;
  remove: (id: string) => void;
  move: (id: string, x: number, y: number) => void;
  commitMove: (id: string, x: number, y: number) => void;
}

const StickyNotesContext = createContext<StickyNotesContextValue | null>(null);

function useStickyNotes(): StickyNotesContextValue {
  const value = useContext(StickyNotesContext);
  if (!value) throw new Error("Sticky notes are only available on the board");
  return value;
}

export function StickyNotesProvider({
  project,
  saved,
  onCommand,
  children,
}: {
  project: string;
  saved: StickyNote[];
  onCommand: (body: StickyCommand) => Promise<boolean>;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const [draft, setDraftValue] = useState("");
  const [cardDraft, setCardDraftValue] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const [rejected, setRejected] = useState<"" | StickyReject>("");
  const [notes, setNotes] = useState<StickyNote[]>(saved);
  const notesRef = useRef(notes);
  notesRef.current = notes;

  useEffect(() => {
    notesRef.current = saved;
    setNotes(saved);
  }, [saved]);

  useEffect(() => {
    setDraftValue("");
    setCardDraftValue("");
    setEditing(null);
    setRejected("");
  }, [project]);

  const setDraft = useCallback((value: string) => {
    setDraftValue(value);
    setRejected("");
  }, []);

  const setCardDraft = useCallback((value: string) => {
    setCardDraftValue(value);
    setRejected("");
  }, []);

  const save = useCallback(() => {
    if (editing) {
      const result = editStickyNote(notesRef.current, editing, draft);
      if (!result.ok) {
        setRejected(result.reason);
        return;
      }
      const text = result.notes.find((note) => note.id === editing)?.text ?? "";
      void onCommand({ op: "edit", note_id: editing, text }).then((ok) => {
        if (!ok) {
          setRejected("error");
          return;
        }
        setDraftValue("");
        setEditing(null);
        setRejected("");
      });
      return;
    }
    const result = addStickyNote(notesRef.current, draft, Date.now(), cardDraft);
    if (!result.ok) {
      setRejected(result.reason);
      return;
    }
    const created = result.notes[result.notes.length - 1];
    void onCommand({ op: "place", text: created?.text ?? "", card_id: created?.card_id }).then((ok) => {
      if (!ok) {
        setRejected("error");
        return;
      }
      setDraftValue("");
      setCardDraftValue("");
      setRejected("");
    });
  }, [cardDraft, draft, editing, onCommand]);

  const remove = useCallback(
    (id: string) => {
      void onCommand({ op: "remove", note_id: id }).then((ok) => {
        if (!ok) setRejected("error");
      });
    },
    [onCommand],
  );

  const move = useCallback((id: string, x: number, y: number) => {
    const next = moveStickyNote(notesRef.current, id, x, y);
    notesRef.current = next;
    flushSync(() => setNotes(next));
  }, []);

  const commitMove = useCallback(
    (id: string, x: number, y: number) => {
      const next = moveStickyNote(notesRef.current, id, x, y);
      notesRef.current = next;
      flushSync(() => setNotes(next));
      const note = next.find((item) => item.id === id);
      if (!note) return;
      void onCommand({ op: "move", note_id: id, x: note.x, y: note.y });
    },
    [onCommand],
  );

  const beginEdit = useCallback((note: StickyNote) => {
    setEditing(note.id);
    setDraftValue(note.text);
    setRejected("");
    setOpen(true);
  }, []);

  const value: StickyNotesContextValue = {
    project,
    open,
    notes,
    draft,
    cardDraft,
    editing,
    rejected,
    toggle: () => setOpen((current) => !current),
    setDraft,
    setCardDraft,
    beginEdit,
    save,
    remove,
    move,
    commitMove,
  };

  return <StickyNotesContext.Provider value={value}>{children}</StickyNotesContext.Provider>;
}

export function StickyNotesToggle() {
  const sticky = useStickyNotes();
  return (
    <button
      type="button"
      className="sticky-toggle"
      data-sticky-toggle=""
      data-sticky-open={sticky.open ? "yes" : "no"}
      data-sticky-mock={STICKY_MOCK_LABEL}
      aria-pressed={sticky.open}
      onClick={sticky.toggle}
    >
      Notes
      <span className="sticky-mock">{STICKY_MOCK_LABEL}</span>
    </button>
  );
}

function rejectCopy(reason: "" | StickyReject): string {
  if (reason === "empty") return "Write a note first";
  if (reason === "full") return "12 notes is the limit";
  if (reason === "card") return "Card id must be a short slug";
  if (reason === "missing") return "That note is gone";
  if (reason === "error") return "Could not save the note";
  return "";
}

export function StickyNotesLayer() {
  const sticky = useStickyNotes();
  const layerRef = useRef<HTMLDivElement>(null);
  if (!sticky.open) return null;

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    sticky.save();
  };

  return (
    <div
      ref={layerRef}
      className="sticky-layer"
      data-sticky-overlay="open"
      data-sticky-project={sticky.project}
      data-sticky-storage-key={stickyStorageKey(sticky.project)}
      data-sticky-count={sticky.notes.length}
      data-sticky-editing={sticky.editing ?? ""}
      role="region"
      aria-label="Sticky notes"
    >
      <div className="sticky-dock">
        <p className="sticky-banner" data-sticky-banner="">
          <span className="sticky-mock">{STICKY_MOCK_LABEL}</span>
          sticky log · does not move a lane
        </p>
        <form data-sticky-form="" onSubmit={onSubmit}>
          <label>
            Note
            <textarea
              data-sticky-draft=""
              value={sticky.draft}
              rows={3}
              onChange={(event) => sticky.setDraft(event.target.value)}
            />
          </label>
          {sticky.editing ? null : (
            <label>
              Card
              <input
                data-sticky-card=""
                value={sticky.cardDraft}
                placeholder="optional card id"
                onChange={(event) => sticky.setCardDraft(event.target.value)}
              />
            </label>
          )}
          <button type="submit">{sticky.editing ? "Save note" : "Add note"}</button>
          {sticky.rejected ? (
            <p className="sticky-reject" data-sticky-rejected={sticky.rejected}>
              {rejectCopy(sticky.rejected)}
            </p>
          ) : null}
        </form>
      </div>
      {sticky.notes.length === 0 ? <p className="sticky-empty">No notes yet</p> : null}
      {sticky.notes.map((note) => (
        <StickyCard key={note.id} note={note} layerRef={layerRef} />
      ))}
    </div>
  );
}

function StickyCard({ note, layerRef }: { note: StickyNote; layerRef: RefObject<HTMLDivElement | null> }) {
  const sticky = useStickyNotes();

  const startDrag = (event: ReactPointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    const layer = layerRef.current;
    if (!layer) return;
    event.preventDefault();
    event.stopPropagation();
    const bounds = layer.getBoundingClientRect();
    if (bounds.width === 0 || bounds.height === 0) return;
    const pointerId = event.pointerId;
    const startX = event.clientX;
    const startY = event.clientY;
    const originX = note.x;
    const originY = note.y;
    event.currentTarget.setPointerCapture(pointerId);
    const onMove = (ev: PointerEvent) => {
      if (ev.pointerId !== pointerId) return;
      const x = originX + ((ev.clientX - startX) / bounds.width) * 100;
      const y = originY + ((ev.clientY - startY) / bounds.height) * 100;
      sticky.move(note.id, x, y);
    };
    const onUp = (ev: PointerEvent) => {
      if (ev.pointerId !== pointerId) return;
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      const x = originX + ((ev.clientX - startX) / bounds.width) * 100;
      const y = originY + ((ev.clientY - startY) / bounds.height) * 100;
      sticky.commitMove(note.id, x, y);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  return (
    <article
      className="sticky-note"
      data-sticky-id={note.id}
      data-sticky-tone={note.tone}
      data-sticky-x={note.x}
      data-sticky-y={note.y}
      data-sticky-card={note.card_id ?? ""}
      style={{ left: `${note.x}%`, top: `${note.y}%` }}
    >
      <header className="sticky-note-handle" data-sticky-handle={note.id} onPointerDown={startDrag}>
        <span className="sticky-mock">{STICKY_MOCK_LABEL}</span>
        <button
          type="button"
          data-sticky-delete={note.id}
          aria-label="Remove note"
          onPointerDown={(event) => event.stopPropagation()}
          onClick={() => sticky.remove(note.id)}
        >
          Remove
        </button>
      </header>
      <p data-sticky-text={note.id} onClick={() => sticky.beginEdit(note)}>
        {note.text}
      </p>
    </article>
  );
}
