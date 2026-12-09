/** Board card routes. Views stay projections; the URL only selects a card id. */

export type AppRouteKind =
  | "home"
  | "overview"
  | "inbox"
  | "tasks"
  | "activity"
  | "benchmark"
  | "board"
  | "threads"
  | "code"
  | "fleet"
  | "factory"
  | "registry"
  | "codemirror"
  | "monaco"
  | "universe"
  | "brain"
  | "control-room"
  | "control"
  | "lessons"
  | "audit"
  | "settings"
  | "studio"
  | "models"
  | "roster"
  | "crash-bundle";

export interface AppLocation {
  pathname: string;
  hash: string;
  search: string;
}

export interface AppRoute {
  kind: AppRouteKind;
  cardId: string | null;
  hashMode: boolean;
  search: string;
}

export function readRoute(loc: AppLocation): AppRoute {
  const hashMode = loc.hash.startsWith("#/");
  const hashed = hashMode ? splitPathQuery(loc.hash.slice(1)) : { path: "", search: "" };
  const path = hashMode ? hashed.path : splitPathQuery(loc.pathname).path;
  const search = normalizeSearch(loc.search || hashed.search);
  const board = boardFromPath(path);
  if (board.onBoard) {
    return { kind: "board", cardId: board.cardId, hashMode, search };
  }
  return { kind: kindFromPath(path), cardId: null, hashMode, search };
}

export function cardPath(cardId: string | null): string {
  if (!cardId) return "/board";
  return `/board/cards/${encodeURIComponent(cardId)}`;
}

/** URL passed to history. Hash mode keeps the query on `location.search`. */
export function cardHistoryUrl(input: { search: string; cardId: string | null; hashMode: boolean }): string {
  const path = cardPath(input.cardId);
  if (input.hashMode) return `#${path}`;
  return `${path}${normalizeSearch(input.search)}`;
}

/** Href that still opens the card when copied into a new tab. */
export function cardShareHref(input: { search: string; cardId: string | null; hashMode: boolean }): string {
  const path = cardPath(input.cardId);
  const search = normalizeSearch(input.search);
  if (input.hashMode) return `${search}#${path}`;
  return `${path}${search}`;
}

function kindFromPath(path: string): AppRouteKind {
  if (path.endsWith("/overview")) return "overview";
  if (path.endsWith("/inbox")) return "inbox";
  if (path.endsWith("/tasks")) return "tasks";
  if (path.endsWith("/activity")) return "activity";
  if (path.endsWith("/threads")) return "threads";
  if (path.endsWith("/code")) return "code";
  if (path.endsWith("/fleet")) return "fleet";
  if (path.endsWith("/benchmark")) return "benchmark";
  if (path.endsWith("/control-room")) return "control-room";
  if (path.endsWith("/control")) return "control";
  if (path.endsWith("/crash-bundle")) return "crash-bundle";
  if (path.endsWith("/factory")) return "factory";
  if (path.endsWith("/registry")) return "registry";
  if (path.endsWith("/lessons")) return "lessons";
  if (path.endsWith("/audit")) return "audit";
  if (path.endsWith("/settings")) return "settings";
  if (path.endsWith("/studio")) return "studio";
  if (path.endsWith("/models")) return "models";
  if (path.endsWith("/roster")) return "roster";
  if (path.endsWith("/codemirror")) return "codemirror";
  if (path.endsWith("/monaco")) return "monaco";
  if (path.endsWith("/universe")) return "universe";
  if (path.endsWith("/brain")) return "brain";
  return "home";
}

function boardFromPath(path: string): { onBoard: boolean; cardId: string | null } {
  if (path === "/board" || path.endsWith("/board")) return { onBoard: true, cardId: null };
  if (path === "/board/cards" || path.endsWith("/board/cards")) return { onBoard: true, cardId: null };
  const marker = "/board/cards/";
  const at = path.lastIndexOf(marker);
  if (at === -1) return { onBoard: false, cardId: null };
  const rest = path.slice(at + marker.length);
  if (!rest || rest.includes("/")) return { onBoard: true, cardId: null };
  try {
    const cardId = decodeURIComponent(rest);
    if (!cardId) return { onBoard: true, cardId: null };
    return { onBoard: true, cardId };
  } catch {
    return { onBoard: true, cardId: null };
  }
}

function splitPathQuery(raw: string): { path: string; search: string } {
  const cut = raw.indexOf("?");
  const pathPart = cut === -1 ? raw : raw.slice(0, cut);
  const search = cut === -1 ? "" : raw.slice(cut);
  return { path: pathPart.replace(/\/+$/, "") || "/", search };
}

function normalizeSearch(search: string): string {
  if (!search) return "";
  return search.startsWith("?") ? search : `?${search}`;
}
