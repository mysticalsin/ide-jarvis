import { useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import {
  appendStrokePoint,
  arrowFromDrag,
  arrowHeadPoints,
  arrowShaft,
  shapeFromDrag,
  stickyAt,
  strokeFromPoints,
  strokePath,
  STICKY_HEIGHT,
  STICKY_WIDTH,
  type ArrowMark,
  type DrawTool,
  type Mark,
  type Point,
  type ShapeMark,
  type StrokeMark,
} from "./model.ts";

const TOOLS: { id: DrawTool; label: string }[] = [
  { id: "select", label: "Select" },
  { id: "rect", label: "Rectangle" },
  { id: "ellipse", label: "Ellipse" },
  { id: "arrow", label: "Arrow" },
  { id: "freehand", label: "Freehand" },
  { id: "sticky", label: "Sticky" },
];

interface DrawSession {
  tool: Exclude<DrawTool, "select" | "sticky">;
  start: Point;
  points: Point[];
}

export function WhiteboardPage() {
  const surfaceRef = useRef<HTMLDivElement>(null);
  const idRef = useRef(1);
  const sessionRef = useRef<DrawSession | null>(null);
  const [tool, setTool] = useState<DrawTool>("rect");
  const [marks, setMarks] = useState<Mark[]>([]);
  const [draft, setDraft] = useState<Mark | null>(null);
  const [selected, setSelected] = useState<string | null>(null);

  function allocate(): string {
    const id = `mark-${idRef.current}`;
    idRef.current += 1;
    return id;
  }

  function pointFrom(event: PointerEvent<HTMLElement>): Point {
    const rect = surfaceRef.current?.getBoundingClientRect();
    if (!rect) return { x: 0, y: 0 };
    return { x: event.clientX - rect.left, y: event.clientY - rect.top };
  }

  function onPointerDown(event: PointerEvent<HTMLDivElement>) {
    if (event.button !== 0) return;
    surfaceRef.current?.focus();
    if (tool === "select") {
      setSelected(null);
      return;
    }
    const start = pointFrom(event);
    if (tool === "sticky") {
      const mark = stickyAt(allocate(), start);
      setMarks((items) => [...items, mark]);
      setSelected(mark.id);
      return;
    }
    event.currentTarget.setPointerCapture(event.pointerId);
    sessionRef.current = { tool, start, points: [start] };
    setDraft(preview(sessionRef.current, start));
  }

  function onPointerMove(event: PointerEvent<HTMLDivElement>) {
    const session = sessionRef.current;
    if (!session) return;
    const point = pointFrom(event);
    session.points =
      session.tool === "freehand" ? appendStrokePoint(session.points, point) : [session.start, point];
    setDraft(preview(session, point));
  }

  function onPointerUp() {
    const session = sessionRef.current;
    sessionRef.current = null;
    setDraft(null);
    if (!session) return;
    const end = session.points[session.points.length - 1] ?? session.start;
    const committed = commitDraft("pending", session, end);
    if (!committed) return;
    const stored = { ...committed, id: allocate() };
    setMarks((items) => [...items, stored]);
    setSelected(stored.id);
  }

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.target instanceof HTMLTextAreaElement) return;
    if ((event.key === "Delete" || event.key === "Backspace") && selected) {
      event.preventDefault();
      setMarks((items) => items.filter((item) => item.id !== selected));
      setSelected(null);
    }
  }

  function onStickyText(id: string, text: string) {
    setMarks((items) =>
      items.map((item) => (item.kind === "sticky" && item.id === id ? { ...item, text } : item)),
    );
  }

  function onMarkPointerDown(event: PointerEvent<SVGElement | HTMLElement>, id: string) {
    if (tool !== "select") return;
    event.stopPropagation();
    surfaceRef.current?.focus();
    setSelected(id);
  }

  return (
    <section
      className="whiteboard"
      data-whiteboard=""
      data-stub="MOCK"
      data-active-tool={tool}
      data-mark-count={marks.length}
      onKeyDown={onKeyDown}
    >
      <header className="whiteboard-banner">
        <h1>Whiteboard</h1>
        <p data-banner="stub">
          MOCK — local whiteboard stub. Shapes, arrows, freehand strokes, and stickies stay in this
          tab. They are not an event-log projection.
        </p>
      </header>
      <div className="whiteboard-tools" role="toolbar" aria-label="Whiteboard tools">
        {TOOLS.map((item) => (
          <button
            key={item.id}
            type="button"
            data-tool={item.id}
            aria-pressed={tool === item.id}
            onClick={() => setTool(item.id)}
          >
            {item.label}
          </button>
        ))}
      </div>
      <div
        ref={surfaceRef}
        className="whiteboard-surface"
        data-whiteboard-surface=""
        role="application"
        aria-label="Whiteboard stub"
        tabIndex={0}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        <svg aria-hidden="true">
          <defs>
            <pattern id="whiteboard-grid" width="24" height="24" patternUnits="userSpaceOnUse">
              <path d="M 24 0 L 0 0 0 24" fill="none" stroke="var(--line)" strokeWidth="1" />
            </pattern>
          </defs>
          <rect width="100%" height="100%" fill="url(#whiteboard-grid)" />
          {marks.map((mark) =>
            mark.kind === "sticky" ? null : (
              <MarkShape
                key={mark.id}
                mark={mark}
                selected={selected === mark.id}
                onPointerDown={onMarkPointerDown}
              />
            ),
          )}
          {draft && draft.kind !== "sticky" ? (
            <MarkShape mark={draft} selected={false} draft onPointerDown={onMarkPointerDown} />
          ) : null}
        </svg>
        {marks
          .filter((mark) => mark.kind === "sticky")
          .map((mark) => (
            <div
              key={mark.id}
              className="sticky-note"
              data-mark-kind="sticky"
              data-mark-id={mark.id}
              data-selected={selected === mark.id ? "true" : "false"}
              style={{ left: mark.x, top: mark.y, width: STICKY_WIDTH, height: STICKY_HEIGHT }}
              onPointerDown={(event) => {
                event.stopPropagation();
                if (tool === "select") setSelected(mark.id);
              }}
            >
              <textarea
                data-sticky-text=""
                aria-label="Sticky text"
                value={mark.text}
                placeholder="Note"
                onChange={(event) => onStickyText(mark.id, event.target.value)}
              />
            </div>
          ))}
        {marks.length === 0 && !draft ? (
          <p className="whiteboard-empty">Drag on the board to leave a mark.</p>
        ) : null}
      </div>
    </section>
  );
}

function preview(session: DrawSession, point: Point): Mark | null {
  if (session.tool === "freehand") return strokeFromPoints("draft", session.points);
  if (session.tool === "arrow") return arrowFromDrag("draft", session.start, point);
  return shapeFromDrag("draft", session.tool, session.start, point);
}

function commitDraft(id: string, session: DrawSession, end: Point): Mark | null {
  if (session.tool === "freehand") return strokeFromPoints(id, session.points);
  if (session.tool === "arrow") return arrowFromDrag(id, session.start, end);
  return shapeFromDrag(id, session.tool, session.start, end);
}

function MarkShape({
  mark,
  selected,
  draft = false,
  onPointerDown,
}: {
  mark: ShapeMark | ArrowMark | StrokeMark;
  selected: boolean;
  draft?: boolean;
  onPointerDown: (event: PointerEvent<SVGElement>, id: string) => void;
}) {
  const common = {
    "data-mark-kind": mark.kind,
    "data-mark-id": mark.id,
    "data-selected": selected ? "true" : "false",
    "data-draft": draft ? "true" : undefined,
    onPointerDown: (event: PointerEvent<SVGElement>) => onPointerDown(event, mark.id),
  };
  if (mark.kind === "shape") {
    const stroke = selected ? "var(--accent-hot)" : "var(--accent)";
    if (mark.shape === "ellipse") {
      return (
        <ellipse
          {...common}
          data-shape="ellipse"
          cx={mark.x + mark.w / 2}
          cy={mark.y + mark.h / 2}
          rx={mark.w / 2}
          ry={mark.h / 2}
          fill="transparent"
          stroke={stroke}
          strokeWidth={selected ? 2.5 : 1.5}
        />
      );
    }
    return (
      <rect
        {...common}
        data-shape="rect"
        x={mark.x}
        y={mark.y}
        width={mark.w}
        height={mark.h}
        rx={2}
        fill="transparent"
        stroke={stroke}
        strokeWidth={selected ? 2.5 : 1.5}
      />
    );
  }
  if (mark.kind === "arrow") {
    const shaft = arrowShaft(mark);
    return (
      <g {...common}>
        <line
          x1={shaft.x1}
          y1={shaft.y1}
          x2={shaft.x2}
          y2={shaft.y2}
          stroke="var(--accent-hot)"
          strokeWidth={selected ? 2.5 : 1.75}
        />
        <polygon data-arrow-head="true" points={arrowHeadPoints(mark)} fill="var(--accent-hot)" />
      </g>
    );
  }
  return (
    <path
      {...common}
      data-point-count={mark.points.length}
      d={strokePath(mark.points)}
      fill="none"
      stroke="var(--ink)"
      strokeWidth={2}
      strokeLinejoin="round"
      strokeLinecap="round"
    />
  );
}
