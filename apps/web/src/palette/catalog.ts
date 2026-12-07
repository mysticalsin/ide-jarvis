import raw from "./commands.json";

export interface Command {
  id: string;
  title: string;
  group: string;
  shortcut?: string;
  mode_index?: number;
  phrases: string[];
  one_way_door: boolean;
  needs_card: boolean;
  availability: "live" | "mock";
  effect: "navigate" | "palette" | "hotkeys" | "dispatch" | "one_way";
  href?: string;
}

export type Plan =
  | { type: "confirm" }
  | { type: "mock" }
  | { type: "navigate"; href: string }
  | { type: "palette" }
  | { type: "hotkeys" }
  | { type: "dispatch" }
  | { type: "need-card" }
  | { type: "post" };

interface RawCommand {
  id?: unknown;
  title?: unknown;
  group?: unknown;
  shortcut?: unknown;
  mode_index?: unknown;
  phrases?: unknown;
  one_way_door?: unknown;
  needs_card?: unknown;
  availability?: unknown;
  effect?: unknown;
  href?: unknown;
}

const EFFECTS = ["navigate", "palette", "hotkeys", "dispatch", "one_way"] as const;

function parseCommand(value: RawCommand, index: number): Command {
  const effect = value.effect;
  const availability = value.availability;
  if (typeof value.id !== "string" || typeof value.title !== "string" || typeof value.group !== "string") {
    throw new Error(`command ${index} is missing id, title, or group`);
  }
  if (!Array.isArray(value.phrases) || value.phrases.some((phrase) => typeof phrase !== "string")) {
    throw new Error(`${value.id} phrases must be strings`);
  }
  if (availability !== "live" && availability !== "mock") {
    throw new Error(`${value.id} availability is not live or mock`);
  }
  if (typeof effect !== "string" || !EFFECTS.includes(effect as (typeof EFFECTS)[number])) {
    throw new Error(`${value.id} effect is not a catalog effect`);
  }
  const command: Command = {
    id: value.id,
    title: value.title,
    group: value.group,
    phrases: value.phrases as string[],
    one_way_door: value.one_way_door === true,
    needs_card: value.needs_card === true,
    availability,
    effect: effect as Command["effect"],
  };
  if (typeof value.shortcut === "string") command.shortcut = value.shortcut;
  if (typeof value.mode_index === "number") command.mode_index = value.mode_index;
  if (typeof value.href === "string") command.href = value.href;
  return command;
}

function parseCatalog(input: unknown): Command[] {
  const commands = (input as { commands?: unknown }).commands;
  if (!Array.isArray(commands)) throw new Error("command catalog is missing commands");
  return commands.map((entry, index) => parseCommand(entry as RawCommand, index));
}

export const COMMANDS: readonly Command[] = parseCatalog(raw);

export function filterCommands(list: readonly Command[], query: string): Command[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [...list];
  return list.filter((command) =>
    [command.title, command.id, command.group, command.shortcut ?? "", ...command.phrases]
      .join("\n")
      .toLowerCase()
      .includes(needle),
  );
}

export function withSearch(href: string, project: string, search: string): string {
  const current = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
  const next = new URLSearchParams();
  if (project) next.set("project", project);
  for (const key of ["daemon", "stream"] as const) {
    const value = current.get(key);
    if (value) next.set(key, value);
  }
  if ((href === "/universe" || href === "/brain") && current.get("universe") === "1") {
    next.set("universe", "1");
  }
  const qs = next.toString();
  return qs ? `${href}?${qs}` : href;
}

export function destination(command: Command, project: string, search: string): string {
  return withSearch(command.href ?? "/", project, search);
}

/** One-way doors confirm before anything runs. MOCK commands do not run. */
export function planCommand(command: Command, confirmed: boolean, cardId: string | null): Plan {
  if (command.one_way_door && !confirmed) return { type: "confirm" };
  if (command.availability === "mock") return { type: "mock" };
  switch (command.effect) {
    case "navigate":
      return { type: "navigate", href: command.href ?? "/" };
    case "palette":
      return { type: "palette" };
    case "hotkeys":
      return { type: "hotkeys" };
    case "dispatch":
      return { type: "dispatch" };
    case "one_way":
      if (command.needs_card && !cardId) return { type: "need-card" };
      return { type: "post" };
    default: {
      const unreachable: never = command.effect;
      return unreachable;
    }
  }
}

export function formatShortcut(shortcut: string | undefined): string {
  if (!shortcut) return "";
  const mac = /Mac|iPhone|iPad/.test(navigator.platform);
  return shortcut.replaceAll("Mod", mac ? "⌘" : "Ctrl");
}

export function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return Boolean(target.closest("input, textarea, select, [contenteditable='true']"));
}

interface ShortcutEvent {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

export function shortcutMatches(shortcut: string | undefined, event: ShortcutEvent): boolean {
  if (!shortcut || event.altKey) return false;
  const parts = shortcut.split("+");
  const key = parts[parts.length - 1] ?? "";
  const wantsMod = parts.includes("Mod");
  const pressedMod = event.metaKey || event.ctrlKey;
  if (wantsMod !== pressedMod) return false;
  if (key === "?") return event.key === "?";
  if (/^[0-9]$/.test(key)) return event.key === key;
  return event.key.toLowerCase() === key.toLowerCase() && !event.shiftKey;
}

export function locationPath(pathname: string, hash: string): string {
  const hashed = hash.startsWith("#/") ? hash.slice(1) : "";
  return (hashed || pathname).replace(/\/+$/, "") || "/";
}
