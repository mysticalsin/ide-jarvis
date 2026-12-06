export type PaletteKind = "card" | "agent" | "file" | "command";

export type PaletteSource = "live" | "mock" | "app";

export type CatalogStatus = "loading" | "ready";

export interface PaletteEntry {
  id: string;
  kind: PaletteKind;
  title: string;
  detail: string;
  href: string | null;
  source: PaletteSource;
}

export interface Catalog {
  status: CatalogStatus;
  entries: PaletteEntry[];
  mockGroups: PaletteKind[];
}

export interface CatalogCard {
  id: string;
  title: string;
  lane: string;
  agentId: string | null;
}

export interface CatalogAgent {
  id: string;
  family: string;
}

export interface CatalogFile {
  path: string;
}

export type PaletteActivation =
  | { action: "navigate"; href: string }
  | { action: "focus-card"; id: string }
  | { action: "focus-agent"; id: string }
  | { action: "reveal"; id: string; mock: boolean };

const KIND_ORDER: PaletteKind[] = ["card", "agent", "file", "command"];

const KIND_NOUN: Record<PaletteKind, string> = {
  card: "cards",
  agent: "agents",
  file: "files",
  command: "commands",
};

/** Stand-in rows. They are not a board, a registry, or a file index. */
export const MOCK_CARDS: readonly CatalogCard[] = [
  { id: "mock-card-board", title: "Board mode", lane: "working", agentId: "mock-claude" },
  { id: "mock-card-inspector", title: "Card inspector", lane: "review", agentId: "mock-codex" },
  { id: "mock-card-gates", title: "Gate runner", lane: "needs_you", agentId: "mock-claude" },
];

export const MOCK_AGENTS: readonly CatalogAgent[] = [
  { id: "mock-claude", family: "anthropic" },
  { id: "mock-codex", family: "open_ai" },
];

export const MOCK_FILES: readonly CatalogFile[] = [
  { path: "apps/web/src/App.tsx" },
  { path: "apps/web/src/board/BoardPage.tsx" },
  { path: "crates/jarvisd/src/main.rs" },
];

export function mockBanner(groups: readonly PaletteKind[]): string | null {
  if (groups.length === 0) return null;
  return `MOCK ${groups.map((group) => KIND_NOUN[group]).join(", ")}`;
}

export function appCommands(project: string): PaletteEntry[] {
  const query = `project=${encodeURIComponent(project)}`;
  return [
    {
      id: "go-board",
      kind: "command",
      title: "Open board",
      detail: "Fleet lanes",
      href: `/board?${query}`,
      source: "app",
    },
    {
      id: "go-factory",
      kind: "command",
      title: "Open factory",
      detail: "Factory canvas",
      href: `/factory?${query}`,
      source: "app",
    },
    {
      id: "go-registry",
      kind: "command",
      title: "Open runtime registry",
      detail: "Installed runtimes",
      href: "/registry",
      source: "app",
    },
    {
      id: "go-home",
      kind: "command",
      title: "Open benchmark",
      detail: "Editor benchmark",
      href: "/",
      source: "app",
    },
  ];
}

export function loadingCatalog(project: string): Catalog {
  return { status: "loading", entries: appCommands(project), mockGroups: [] };
}

function fileName(path: string): string {
  const parts = path.split("/");
  return parts[parts.length - 1] || path;
}

function cardEntry(project: string, card: CatalogCard, source: PaletteSource): PaletteEntry {
  const agent = card.agentId ?? "unassigned";
  return {
    id: card.id,
    kind: "card",
    title: card.title,
    detail: `${card.lane} · ${agent}`,
    href: `/board?project=${encodeURIComponent(project)}&card=${encodeURIComponent(card.id)}`,
    source,
  };
}

function agentEntry(project: string, agent: CatalogAgent, source: PaletteSource): PaletteEntry {
  return {
    id: agent.id,
    kind: "agent",
    title: agent.id,
    detail: agent.family || "agent",
    href: `/board?project=${encodeURIComponent(project)}&agent=${encodeURIComponent(agent.id)}`,
    source,
  };
}

function fileEntry(file: CatalogFile, source: PaletteSource): PaletteEntry {
  return {
    id: `file:${file.path}`,
    kind: "file",
    title: fileName(file.path),
    detail: file.path,
    href: null,
    source,
  };
}

export function buildCatalog(input: {
  project: string;
  forceMock: boolean;
  cards: readonly CatalogCard[] | null;
  agents: readonly CatalogAgent[] | null;
  files: readonly CatalogFile[] | null;
}): Catalog {
  const mockGroups: PaletteKind[] = [];
  const useMockCards = input.forceMock || input.cards === null;
  const useMockAgents = input.forceMock || input.agents === null;
  const useMockFiles = input.forceMock || input.files === null;
  if (useMockCards) mockGroups.push("card");
  if (useMockAgents) mockGroups.push("agent");
  if (useMockFiles) mockGroups.push("file");

  const cards = (useMockCards ? MOCK_CARDS : input.cards ?? []).map((card) =>
    cardEntry(input.project, card, useMockCards ? "mock" : "live"),
  );
  const agents = (useMockAgents ? MOCK_AGENTS : input.agents ?? []).map((agent) =>
    agentEntry(input.project, agent, useMockAgents ? "mock" : "live"),
  );
  const files = (useMockFiles ? MOCK_FILES : input.files ?? []).map((file) =>
    fileEntry(file, useMockFiles ? "mock" : "live"),
  );

  return {
    status: "ready",
    entries: [...cards, ...agents, ...files, ...appCommands(input.project)],
    mockGroups,
  };
}

function scoreEntry(entry: PaletteEntry, query: string): number {
  if (!query) return 1;
  const title = entry.title.toLowerCase();
  const detail = entry.detail.toLowerCase();
  const id = entry.id.toLowerCase();
  if (title === query || id === query) return 100;
  if (title.startsWith(query) || id.startsWith(query)) return 80;
  const words = title.split(/\s+/);
  if (words.some((word) => word.startsWith(query))) return 60;
  if (title.includes(query) || detail.includes(query) || id.includes(query)) return 40;
  return 0;
}

export function searchPalette(entries: readonly PaletteEntry[], rawQuery: string): PaletteEntry[] {
  const query = rawQuery.trim().toLowerCase();
  return entries
    .map((entry) => ({ entry, score: scoreEntry(entry, query) }))
    .filter((row) => row.score > 0)
    .sort((a, b) => {
      if (b.score !== a.score) return b.score - a.score;
      const kind = KIND_ORDER.indexOf(a.entry.kind) - KIND_ORDER.indexOf(b.entry.kind);
      if (kind !== 0) return kind;
      return a.entry.title.localeCompare(b.entry.title);
    })
    .map((row) => row.entry);
}

export function paletteResults(entries: readonly PaletteEntry[], rawQuery: string): PaletteEntry[] {
  const matched = searchPalette(entries, rawQuery);
  if (rawQuery.trim()) return matched.slice(0, 20);
  const grouped = new Map<PaletteKind, PaletteEntry[]>();
  for (const kind of KIND_ORDER) grouped.set(kind, []);
  for (const entry of matched) grouped.get(entry.kind)?.push(entry);
  return KIND_ORDER.flatMap((kind) => (grouped.get(kind) ?? []).slice(0, 6));
}

export function activationFor(
  entry: PaletteEntry,
  present: { card: boolean; agent: boolean },
): PaletteActivation {
  if (entry.kind === "command" && entry.href) return { action: "navigate", href: entry.href };
  if (entry.kind === "card") {
    if (present.card) return { action: "focus-card", id: entry.id };
    if (entry.href) return { action: "navigate", href: entry.href };
  }
  if (entry.kind === "agent") {
    if (present.agent) return { action: "focus-agent", id: entry.id };
    if (entry.href) return { action: "navigate", href: entry.href };
  }
  return { action: "reveal", id: entry.id, mock: entry.source === "mock" };
}

function cardsFromBody(body: unknown): CatalogCard[] | null {
  if (!body || typeof body !== "object") return null;
  const lanes = (body as { lanes?: unknown }).lanes;
  if (!Array.isArray(lanes)) return null;
  const cards: CatalogCard[] = [];
  for (const lane of lanes) {
    if (!lane || typeof lane !== "object") continue;
    const name = (lane as { lane?: unknown }).lane;
    const list = (lane as { cards?: unknown }).cards;
    if (!Array.isArray(list)) continue;
    for (const card of list) {
      if (!card || typeof card !== "object") continue;
      const id = (card as { id?: unknown }).id;
      const title = (card as { title?: unknown }).title;
      if (typeof id !== "string" || typeof title !== "string") continue;
      const agent = (card as { agent_id?: unknown }).agent_id;
      cards.push({
        id,
        title,
        lane: typeof name === "string" ? name : "",
        agentId: typeof agent === "string" ? agent : null,
      });
    }
  }
  return cards;
}

function agentsFromBody(body: unknown): CatalogAgent[] | null {
  if (!body || typeof body !== "object") return null;
  const list = (body as { agents?: unknown }).agents;
  if (!Array.isArray(list)) return null;
  const agents: CatalogAgent[] = [];
  for (const agent of list) {
    if (!agent || typeof agent !== "object") continue;
    const id = (agent as { id?: unknown }).id;
    if (typeof id !== "string" || id === "") continue;
    const family = (agent as { family?: unknown }).family;
    agents.push({ id, family: typeof family === "string" ? family : "" });
  }
  return agents;
}

async function readJson(response: Response): Promise<unknown> {
  try {
    return await response.json();
  } catch {
    return null;
  }
}

async function readCards(project: string, fetcher: typeof fetch): Promise<CatalogCard[] | null> {
  try {
    const response = await fetcher(`/v1/projects/${encodeURIComponent(project)}/board`, { cache: "no-store" });
    if (!response.ok) return null;
    return cardsFromBody(await readJson(response));
  } catch {
    return null;
  }
}

async function readAgents(fetcher: typeof fetch): Promise<CatalogAgent[] | null> {
  try {
    const response = await fetcher("/v1/agents", { cache: "no-store" });
    if (!response.ok) return null;
    return agentsFromBody(await readJson(response));
  } catch {
    return null;
  }
}

export async function loadCatalog(
  project: string,
  options: { forceMock: boolean; fetcher?: typeof fetch },
): Promise<Catalog> {
  if (options.forceMock) {
    return buildCatalog({ project, forceMock: true, cards: null, agents: null, files: null });
  }
  const fetcher = options.fetcher ?? fetch;
  const [cards, agents] = await Promise.all([readCards(project, fetcher), readAgents(fetcher)]);
  return buildCatalog({ project, forceMock: false, cards, agents, files: null });
}
