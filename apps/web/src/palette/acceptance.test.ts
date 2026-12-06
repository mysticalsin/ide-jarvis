import {
  activationFor,
  buildCatalog,
  loadCatalog,
  mockBanner,
  paletteResults,
  searchPalette,
  type PaletteEntry,
} from "./catalog.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

const mock = buildCatalog({ project: "jarvis", forceMock: true, cards: null, agents: null, files: null });

check(
  "command palette indexes cards, agents, and files",
  ["card", "agent", "file"].every((kind) => mock.entries.some((entry) => entry.kind === kind)) &&
    mock.entries.filter((entry) => entry.kind === "card").length === 3 &&
    mock.entries.filter((entry) => entry.kind === "agent").length === 2 &&
    mock.entries.filter((entry) => entry.kind === "file").length === 3,
);

check(
  "command palette labels mock cards, agents, and files",
  mock.mockGroups.join(" ") === "card agent file" &&
    mockBanner(mock.mockGroups) === "MOCK cards, agents, files" &&
    mock.entries.filter((entry) => entry.kind !== "command").every((entry) => entry.source === "mock"),
);

check(
  "command palette search finds a card by title",
  paletteResults(mock.entries, "inspector").some((entry) => entry.id === "mock-card-inspector" && entry.kind === "card") &&
    paletteResults(mock.entries, "inspector").every((entry) => entry.kind === "card"),
);

check(
  "command palette search finds an agent by id",
  paletteResults(mock.entries, "mock-codex")[0]?.id === "mock-codex" &&
    paletteResults(mock.entries, "mock-codex")[0]?.kind === "agent",
);

check(
  "command palette search finds a file by path",
  paletteResults(mock.entries, "crates/jarvisd").some(
    (entry) => entry.kind === "file" && entry.detail === "crates/jarvisd/src/main.rs",
  ),
);

check(
  "command palette search is case insensitive",
  paletteResults(mock.entries, "CARD INSPECTOR").some((entry) => entry.id === "mock-card-inspector"),
);

const ranked: PaletteEntry[] = [
  {
    id: "later",
    kind: "card",
    title: "Gate runner",
    detail: "needs_you",
    href: null,
    source: "mock",
  },
  {
    id: "prefix",
    kind: "file",
    title: "Runner log",
    detail: "notes/runner-log.md",
    href: null,
    source: "mock",
  },
];
check(
  "command palette ranks a title prefix above a later substring",
  searchPalette(ranked, "run").map((entry) => entry.id).join(" ") === "prefix later",
);

check(
  "command palette query with no match returns no rows",
  paletteResults(mock.entries, "zzz-no-match").length === 0,
);

const empty = paletteResults(mock.entries, "");
check(
  "command palette empty query lists cards, agents, and files",
  empty.some((entry) => entry.kind === "card") &&
    empty.some((entry) => entry.kind === "agent") &&
    empty.some((entry) => entry.kind === "file") &&
    empty.some((entry) => entry.kind === "command"),
);

const live = buildCatalog({
  project: "jarvis",
  forceMock: false,
  cards: [{ id: "c-live", title: "Live card", lane: "working", agentId: "claude-code" }],
  agents: [{ id: "claude-code", family: "anthropic" }],
  files: null,
});
check(
  "command palette prefers live cards over mock cards",
  live.entries.some((entry) => entry.id === "c-live" && entry.source === "live") &&
    live.entries.every((entry) => entry.id !== "mock-card-board") &&
    !live.mockGroups.includes("card") &&
    !live.mockGroups.includes("agent") &&
    live.mockGroups.includes("file") &&
    mockBanner(live.mockGroups) === "MOCK files",
);

const emptyLive = buildCatalog({
  project: "jarvis",
  forceMock: false,
  cards: [],
  agents: [],
  files: null,
});
check(
  "command palette keeps an empty live board empty",
  emptyLive.entries.every((entry) => entry.kind !== "card" && entry.kind !== "agent") &&
    !emptyLive.mockGroups.includes("card"),
);

const card = mock.entries.find((entry) => entry.id === "mock-card-inspector");
const agent = mock.entries.find((entry) => entry.id === "mock-codex");
const file = mock.entries.find((entry) => entry.detail === "apps/web/src/board/BoardPage.tsx");
const command = mock.entries.find((entry) => entry.id === "go-registry");
const cardOnBoard = card ? activationFor(card, { card: true, agent: false }) : null;
const cardAway = card ? activationFor(card, { card: false, agent: false }) : null;
const agentOnBoard = agent ? activationFor(agent, { card: false, agent: true }) : null;
const agentAway = agent ? activationFor(agent, { card: false, agent: false }) : null;
const fileAway = file ? activationFor(file, { card: false, agent: false }) : null;
const commandAway = command ? activationFor(command, { card: false, agent: false }) : null;

check(
  "command palette activation focuses a card that is on the board",
  cardOnBoard?.action === "focus-card",
);
check(
  "command palette activation opens the board for a card that is not on screen",
  cardAway?.action === "navigate" && cardAway.href.includes("card=mock-card-inspector"),
);
check(
  "command palette activation focuses an agent that is on the board",
  agentOnBoard?.action === "focus-agent",
);
check(
  "command palette activation opens the board for an agent that is not on screen",
  agentAway?.action === "navigate" && agentAway.href.includes("agent=mock-codex"),
);
check(
  "command palette activation reveals a mock file instead of opening it",
  fileAway?.action === "reveal" && fileAway.mock === true,
);
check(
  "command palette activation navigates to a command",
  commandAway?.action === "navigate" && commandAway.href === "/registry",
);

const liveFetcher: typeof fetch = async (input) => {
  const url = String(input);
  if (url.includes("/board")) {
    return new Response(
      JSON.stringify({
        lanes: [{ lane: "working", cards: [{ id: "from-daemon", title: "Daemon card", agent_id: "codex" }] }],
      }),
      { status: 200, headers: { "content-type": "application/json" } },
    );
  }
  if (url.includes("/agents")) {
    return new Response(JSON.stringify({ agents: [{ id: "codex", family: "open_ai" }] }), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
  }
  return new Response("missing", { status: 404 });
};

const loaded = await loadCatalog("jarvis", { forceMock: false, fetcher: liveFetcher });
check(
  "command palette reads live cards and agents from the daemon",
  loaded.entries.some((entry) => entry.id === "from-daemon" && entry.source === "live" && entry.kind === "card") &&
    loaded.entries.some((entry) => entry.id === "codex" && entry.source === "live" && entry.kind === "agent") &&
    loaded.mockGroups.join(" ") === "file",
);

const downFetcher: typeof fetch = async () => {
  throw new Error("daemon down");
};
const fallen = await loadCatalog("jarvis", { forceMock: false, fetcher: downFetcher });
check(
  "command palette falls back to MOCK when the daemon is unreachable",
  fallen.mockGroups.join(" ") === "card agent file" &&
    fallen.entries.some((entry) => entry.id === "mock-card-board" && entry.source === "mock"),
);

let forcedCalls = 0;
const countingFetcher: typeof fetch = async () => {
  forcedCalls += 1;
  return new Response("no", { status: 500 });
};
const forced = await loadCatalog("jarvis", { forceMock: true, fetcher: countingFetcher });
check(
  "command palette mock mode does not call the daemon",
  forcedCalls === 0 && forced.mockGroups.join(" ") === "card agent file",
);

if (failed > 0) {
  throw new Error(`${failed} command palette acceptance checks failed`);
}
