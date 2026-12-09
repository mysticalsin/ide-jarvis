import { cardHistoryUrl, cardPath, cardShareHref, readRoute } from "./routes.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`ok ${name}`);
}

const search = "?project=jarvis&now=1";

check(
  "pathname /board/cards/{id} selects that card",
  readRoute({ pathname: "/board/cards/pty-pool", hash: "", search }).cardId === "pty-pool" &&
    readRoute({ pathname: "/board/cards/pty-pool", hash: "", search }).kind === "board",
);

check(
  "hash #/board/cards/{id} selects that card",
  readRoute({ pathname: "/", hash: "#/board/cards/pty-pool", search }).cardId === "pty-pool" &&
    readRoute({ pathname: "/", hash: "#/board/cards/pty-pool", search }).hashMode === true,
);

check(
  "a board route keeps the project query",
  readRoute({ pathname: "/board/cards/pty-pool", hash: "", search }).search === search,
);

check(
  "encoded card ids round-trip",
  readRoute({ pathname: cardPath("RM 9/a"), hash: "", search: "" }).cardId === "RM 9/a" &&
    cardPath("RM 9/a") === "/board/cards/RM%209%2Fa",
);

check(
  "/board has no card",
  readRoute({ pathname: "/board", hash: "", search }).cardId === null &&
    readRoute({ pathname: "/board/", hash: "", search }).cardId === null,
);

check(
  "a trailing slash does not invent a card",
  readRoute({ pathname: "/board/cards/", hash: "", search }).cardId === null &&
    readRoute({ pathname: "/board/cards/", hash: "", search }).kind === "board",
);

check(
  "a non-board path is not a card route",
  readRoute({ pathname: "/factory", hash: "", search }).kind === "factory" &&
    readRoute({ pathname: "/factory", hash: "", search }).cardId === null &&
    readRoute({ pathname: "/overview", hash: "", search }).kind === "overview" &&
    readRoute({ pathname: "/inbox", hash: "", search }).kind === "inbox" &&
    readRoute({ pathname: "/tasks", hash: "", search }).kind === "tasks" &&
    readRoute({ pathname: "/activity", hash: "", search }).kind === "activity" &&
    readRoute({ pathname: "/control-room", hash: "", search }).kind === "control-room" &&
    readRoute({ pathname: "/settings", hash: "", search }).kind === "settings" &&
    readRoute({ pathname: "/", hash: "", search: "" }).kind === "home",
);

check(
  "hash mode history url leaves the query on the search",
  cardHistoryUrl({ search, cardId: "pty-pool", hashMode: true }) === "#/board/cards/pty-pool" &&
    cardShareHref({ search, cardId: "pty-pool", hashMode: true }) === `${search}#/board/cards/pty-pool`,
);

check(
  "pathname history url keeps the query on the card",
  cardHistoryUrl({ search, cardId: "pty-pool", hashMode: false }) === `/board/cards/pty-pool${search}` &&
    cardHistoryUrl({ search, cardId: null, hashMode: false }) === `/board${search}`,
);

check(
  "a malformed escape does not invent a card id",
  readRoute({ pathname: "/board/cards/%E0%A4%A", hash: "", search }).cardId === null &&
    readRoute({ pathname: "/board/cards/%E0%A4%A", hash: "", search }).kind === "board",
);

check(
  "an extra path segment is not a card id",
  readRoute({ pathname: "/board/cards/pty-pool/extra", hash: "", search }).cardId === null,
);

check(
  "window search wins over a query stuffed into the hash",
  readRoute({
    pathname: "/",
    hash: "#/board/cards/pty-pool?project=other",
    search: "?project=jarvis",
  }).search === "?project=jarvis" &&
    readRoute({
      pathname: "/",
      hash: "#/board/cards/pty-pool?project=other",
      search: "",
    }).search === "?project=other",
);

if (failed > 0) {
  throw new Error(`${failed} route acceptance checks failed`);
}
console.log("route acceptance checks finished");
