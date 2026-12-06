import { useEffect, useRef, type Dispatch, type SetStateAction } from "react";
import { idleChord, resolveShortcut, type KeyInput, type NavAction, type Surface } from "./shortcuts.ts";

function keyInput(event: KeyboardEvent): KeyInput {
  const target = event.target;
  const typing =
    target instanceof HTMLElement &&
    Boolean(target.closest("input, textarea, select, [contenteditable='true']"));
  return {
    key: event.key,
    metaKey: event.metaKey,
    ctrlKey: event.ctrlKey,
    altKey: event.altKey,
    shiftKey: event.shiftKey,
    typing,
  };
}

export function useShortcutNav(options: {
  surface: Surface;
  helpOpen: boolean;
  setHelpOpen: Dispatch<SetStateAction<boolean>>;
  onAction: (action: NavAction) => void;
}): void {
  const helpOpenRef = useRef(options.helpOpen);
  const onActionRef = useRef(options.onAction);
  const setHelpOpenRef = useRef(options.setHelpOpen);
  helpOpenRef.current = options.helpOpen;
  onActionRef.current = options.onAction;
  setHelpOpenRef.current = options.setHelpOpen;
  const surface = options.surface;

  useEffect(() => {
    const chord = idleChord();
    const onKey = (event: KeyboardEvent) => {
      const result = resolveShortcut(surface, keyInput(event), chord, Date.now(), helpOpenRef.current);
      chord.armed = result.chord.armed;
      chord.at = result.chord.at;
      if (!result.handled) return;
      event.preventDefault();
      if (result.action === "help") {
        setHelpOpenRef.current((open) => !open);
        return;
      }
      if (result.action === "close" && helpOpenRef.current) {
        setHelpOpenRef.current(false);
        return;
      }
      if (result.action) onActionRef.current(result.action);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [surface]);
}
