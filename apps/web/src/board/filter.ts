import { familyLabel } from "./format";
import type { BoardResponse, Card } from "./types";

/** Empty strings mean "all". The filter is a view; it never writes events. */
export interface BoardFilter {
  agent: string;
  model: string;
}

export function boardFilterActive(filter: BoardFilter): boolean {
  return filter.agent !== "" || filter.model !== "";
}

/** Agent match is exact, so `devon` does not include `devon-2`. Model is the card's model family. */
export function cardMatchesFilter(card: Card, filter: BoardFilter): boolean {
  if (filter.agent !== "" && card.agent_id !== filter.agent) return false;
  if (filter.model !== "" && familyLabel(card.author_family) !== filter.model) return false;
  return true;
}

/** Keep every lane. Hide cards that miss the agent, the model, or both. */
export function applyBoardFilter(board: BoardResponse, filter: BoardFilter): BoardResponse {
  if (!boardFilterActive(filter)) return board;
  return {
    ...board,
    lanes: board.lanes.map((column) => ({
      ...column,
      cards: column.cards.filter((card) => cardMatchesFilter(card, filter)),
    })),
  };
}

export function filterAgentOptions(board: BoardResponse): string[] {
  const ids = new Set<string>();
  for (const column of board.lanes) {
    for (const card of column.cards) {
      if (card.agent_id) ids.add(card.agent_id);
    }
  }
  return [...ids].sort((left, right) => left.localeCompare(right));
}

export function filterModelOptions(board: BoardResponse): string[] {
  const models = new Set<string>();
  for (const column of board.lanes) {
    for (const card of column.cards) {
      const label = familyLabel(card.author_family);
      if (label !== "—") models.add(label);
    }
  }
  return [...models].sort((left, right) => left.localeCompare(right));
}

export function visibleCardCount(board: BoardResponse): number {
  return board.lanes.reduce((sum, column) => sum + column.cards.length, 0);
}
