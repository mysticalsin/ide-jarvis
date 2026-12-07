import { useEffect, useState } from "react";

/**
 * Zero-dependency toast stack with an optional Undo action.
 *
 * Any module calls `showToast(...)`; the single `<ToastHost />` mounted in App renders the
 * stack. Undo runs a caller-supplied async function that must call a real daemon API —
 * the toast only reports what that function returned.
 */

export type ToastTone = "info" | "success" | "error";

export interface ToastUndo {
  label?: string;
  /** Runs the real reversing call. Resolve with a short outcome message (or throw). */
  run: () => Promise<string | void>;
}

export interface ToastInput {
  message: string;
  tone?: ToastTone;
  /** Extra line under the message, e.g. an honest caveat about what Undo cannot restore. */
  detail?: string;
  undo?: ToastUndo;
  /** Milliseconds before auto-dismiss. Toasts with Undo default to 8s, others 4.5s. */
  durationMs?: number;
  /** Stable id for tests and for de-duplicating repeated actions. */
  kind?: string;
}

interface ToastItem extends ToastInput {
  id: number;
  state: "open" | "undoing" | "undone" | "undo-failed";
  outcome?: string;
}

type Listener = (items: ToastItem[]) => void;

let nextId = 1;
let items: ToastItem[] = [];
const listeners = new Set<Listener>();
const timers = new Map<number, number>();
const MAX_TOASTS = 4;

function emit() {
  const snapshot = [...items];
  for (const listener of listeners) listener(snapshot);
}

function schedule(id: number, ms: number) {
  const existing = timers.get(id);
  if (existing) window.clearTimeout(existing);
  timers.set(
    id,
    window.setTimeout(() => dismissToast(id), ms),
  );
}

export function dismissToast(id: number) {
  const timer = timers.get(id);
  if (timer) window.clearTimeout(timer);
  timers.delete(id);
  items = items.filter((item) => item.id !== id);
  emit();
}

function update(id: number, patch: Partial<ToastItem>) {
  items = items.map((item) => (item.id === id ? { ...item, ...patch } : item));
  emit();
}

export function showToast(input: ToastInput): number {
  const id = nextId++;
  const item: ToastItem = { ...input, id, state: "open" };
  items = [...items, item].slice(-MAX_TOASTS);
  emit();
  schedule(id, input.durationMs ?? (input.undo ? 8000 : 4500));
  return id;
}

async function runUndo(id: number) {
  const item = items.find((entry) => entry.id === id);
  if (!item?.undo || item.state !== "open") return;
  const timer = timers.get(id);
  if (timer) window.clearTimeout(timer);
  update(id, { state: "undoing" });
  try {
    const outcome = await item.undo.run();
    update(id, { state: "undone", outcome: outcome || "Undone" });
  } catch (err) {
    update(id, {
      state: "undo-failed",
      outcome: err instanceof Error ? err.message : "Undo failed",
    });
  }
  schedule(id, 6000);
}

export function ToastHost() {
  const [list, setList] = useState<ToastItem[]>(() => [...items]);

  useEffect(() => {
    const listener: Listener = (next) => setList(next);
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }, []);

  if (list.length === 0) return null;

  return (
    <div
      className="toast-stack"
      data-toast-stack=""
      role="region"
      aria-label="Notifications"
      onMouseEnter={() => {
        for (const item of items) {
          const timer = timers.get(item.id);
          if (timer) window.clearTimeout(timer);
        }
      }}
      onMouseLeave={() => {
        for (const item of items) {
          if (item.state !== "undoing") schedule(item.id, 3000);
        }
      }}
    >
      {list.map((item) => (
        <div
          key={item.id}
          className={`toast toast-${item.tone ?? "info"}`}
          data-toast={item.kind ?? ""}
          data-toast-state={item.state}
          role={item.tone === "error" ? "alert" : "status"}
          aria-live={item.tone === "error" ? "assertive" : "polite"}
        >
          <div className="toast-body">
            <p className="toast-message">{item.message}</p>
            {item.detail ? <p className="toast-detail">{item.detail}</p> : null}
            {item.outcome ? (
              <p className="toast-outcome" data-toast-outcome="">
                {item.outcome}
              </p>
            ) : null}
          </div>
          <div className="toast-actions">
            {item.undo && (item.state === "open" || item.state === "undoing") ? (
              <button
                type="button"
                className="toast-undo"
                data-toast-undo=""
                disabled={item.state === "undoing"}
                onClick={() => void runUndo(item.id)}
              >
                {item.state === "undoing" ? "Undoing…" : (item.undo.label ?? "Undo")}
              </button>
            ) : null}
            <button
              type="button"
              className="toast-close"
              data-toast-close=""
              aria-label="Dismiss notification"
              onClick={() => dismissToast(item.id)}
            >
              ×
            </button>
          </div>
        </div>
      ))}
    </div>
  );
}
