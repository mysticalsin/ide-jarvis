import { useEffect, useRef } from "react";
import { helpGroups, type Surface } from "./shortcuts.ts";

export function ShortcutHelp({ surface, onClose }: { surface: Surface; onClose: () => void }) {
  const closeRef = useRef<HTMLButtonElement>(null);
  const groups = helpGroups(surface);

  useEffect(() => {
    closeRef.current?.focus();
  }, []);

  return (
    <div
      className="shortcut-overlay"
      data-shortcut-help={surface}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="shortcut-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="shortcut-help-title"
        data-shortcut-dialog=""
      >
        <header className="shortcut-head">
          <h2 id="shortcut-help-title">Keyboard shortcuts</h2>
          <button ref={closeRef} type="button" data-shortcut-close="" onClick={onClose}>
            Close
          </button>
        </header>
        {groups.map((group) => (
          <section key={group.group} data-shortcut-group={group.group} data-shortcut-current={group.current ? "yes" : "no"}>
            <h3>{group.title}</h3>
            <ul>
              {group.shortcuts.map((shortcut) => (
                <li key={shortcut.id} data-shortcut-id={shortcut.id}>
                  <kbd>{shortcut.keys}</kbd>
                  <span>{shortcut.label}</span>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </div>
  );
}
