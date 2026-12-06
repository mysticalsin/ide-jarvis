import type { AstrocortexAppearance } from "./astrocortex";

/** Client preference only. Appearance is not an event-log fact. */
export const APPEARANCE_STORAGE_KEY = "jarvis.appearance";

type AppearanceStore = Pick<Storage, "getItem" | "setItem">;

export function readStoredAppearance(storage?: AppearanceStore | null): AstrocortexAppearance {
  const store = storage === undefined ? browserStorage() : storage;
  if (!store) return "dark";
  try {
    return store.getItem(APPEARANCE_STORAGE_KEY) === "light" ? "light" : "dark";
  } catch {
    return "dark";
  }
}

export function writeStoredAppearance(
  appearance: AstrocortexAppearance,
  storage?: AppearanceStore | null,
): void {
  const store = storage === undefined ? browserStorage() : storage;
  if (!store) return;
  try {
    store.setItem(APPEARANCE_STORAGE_KEY, appearance);
  } catch {
    // Private-mode storage can throw. The painted theme still changes.
  }
}

function browserStorage(): Storage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}
