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
import {
  addStickyNote,
  moveStickyNote,
  readStickyNotes,
  removeStickyNote,
  STICKY_MOCK_LABEL,
  stickyStorageKey,
  writeStickyNotes,
  type StickyNote,
} from "./sticky-notes";

interface StickyNotesContextValue {
  project: string;
  open: boolean;
  notes: StickyNote[];
  draft: string;
  rejected: "" | "empty" | "full";
  toggle: () => void;
  setDraft: (value: string) => void;
  add: () => void;
  remove: (id: string) => void;
  move: (id: string, x: number, y: number) => void;
}

const StickyNotesContext = createContext<StickyNotesContextValue | null>(null);

function useStickyNotes(): StickyNotesContextValue {
  const value = useContext(StickyNotesContext);
  if (!value) throw new Error("Sticky notes are only available on the board");
  return value;
}

export function StickyNotesProvider({ project, children }: { project: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const [draft, setDraftValue] = useState("");
  const [rejected, setRejected] = useState<"" | "empty" | "full">("");
  const [notes, setNotes] = useState<StickyNote[]>(() => readStickyNotes(window.localStorage, project));
  const notesRef = useRef(notes);
  notesRef.current = notes;

  useEffect(() => {
    const next = readStickyNotes(window.localStorage, project);
    notesRef.current = next;
    setNotes(next);
    setDraftValue("");
    setRejected("");
  }, [project]);

  const commit = useCallback(
    (next: StickyNote[]) => {
      notesRef.current = next;
      setNotes(next);
      writeStickyNotes(window.localStorage, project, next);
    },
    [project],
  );

  const setDraft = useCallback((value: string) => {
    setDraftValue(value);
    setRejected("");
  }, []);

  const add = useCallback(() => {
    const result = addStickyNote(notesRef.current, draft, Date.now());
    if (!result.ok) {
      setRejected(result.reason);
      return;
    }
    commit(result.notes);
    setDraftValue("");
    setRejected("");
  }, [commit, draft]);

  const remove = useCallback(
    (id: string) => {
      commit(removeStickyNote(notesRef.current, id));
    },
    [commit],
  );

  const move = useCallback(
    (id: string, x: number, y: number) => {
      commit(moveStickyNote(notesRef.current, id, x, y));
    },
    [commit],
  );

  const value: StickyNotesContextValue = {
    project,
    open,
    notes,
    draft,
    rejected,
    toggle: () => setOpen((current) => !current),
    setDraft,
    add,
    remove,
    move,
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

export function StickyNotesLayer() {
  const sticky = useStickyNotes();
  const layerRef = useRef<HTMLDivElement>(null);
  if (!sticky.open) return null;

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    sticky.add();
  };

  return (
    <div
      ref={layerRef}
      className="sticky-layer"
      data-sticky-overlay="open"
      data-sticky-project={sticky.project}
      data-sticky-storage-key={stickyStorageKey(sticky.project)}
      data-sticky-count={sticky.notes.length}
      role="region"
      aria-label="Sticky notes"
    >
      <div className="sticky-dock">
        <p className="sticky-banner" data-sticky-banner="">
          <span className="sticky-mock">{STICKY_MOCK_LABEL}</span>
          saved in this browser · not on the event log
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
          <button type="submit">Add note</button>
          {sticky.rejected ? (
            <p className="sticky-reject" data-sticky-rejected={sticky.rejected}>
              {sticky.rejected === "empty" ? "Write a note first" : "12 notes is the limit"}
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
      <p data-sticky-text={note.id}>{note.text}</p>
    </article>
  );
}
