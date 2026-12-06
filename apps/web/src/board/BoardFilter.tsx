import {
  applyBoardFilter,
  boardFilterActive,
  filterAgentOptions,
  filterModelOptions,
  visibleCardCount,
  type BoardFilter,
} from "./filter";
import type { BoardResponse } from "./types";

interface BoardFilterBarProps {
  board: BoardResponse;
  filter: BoardFilter;
  onChange: (next: BoardFilter) => void;
}

function withCurrent(options: string[], current: string): string[] {
  if (current === "" || options.includes(current)) return options;
  return [...options, current].sort((left, right) => left.localeCompare(right));
}

/** Lane filter over the board projection. Options come from the unfiltered log. */
export function BoardFilterBar({ board, filter, onChange }: BoardFilterBarProps) {
  const agents = withCurrent(filterAgentOptions(board), filter.agent);
  const models = withCurrent(filterModelOptions(board), filter.model);
  const total = visibleCardCount(board);
  const visible = visibleCardCount(applyBoardFilter(board, filter));
  const active = boardFilterActive(filter);
  return (
    <form
      className="board-filter"
      data-board-filter=""
      data-filter-active={active ? "yes" : "no"}
      data-filter-agent-value={filter.agent}
      data-filter-model-value={filter.model}
      data-filter-visible={visible}
      data-filter-total={total}
      data-filter-scope="lanes"
      onSubmit={(event) => event.preventDefault()}
    >
      <label>
        Agent
        <select
          data-filter-agent=""
          aria-label="Filter by agent"
          value={filter.agent}
          onChange={(event) => onChange({ ...filter, agent: event.target.value })}
        >
          <option value="">All agents</option>
          {agents.map((id) => (
            <option key={id} value={id}>
              {id}
            </option>
          ))}
        </select>
      </label>
      <label>
        Model
        <select
          data-filter-model=""
          aria-label="Filter by model"
          value={filter.model}
          onChange={(event) => onChange({ ...filter, model: event.target.value })}
        >
          <option value="">All models</option>
          {models.map((model) => (
            <option key={model} value={model}>
              {model}
            </option>
          ))}
        </select>
      </label>
      <p data-filter-summary="">
        {active ? `Showing ${visible} of ${total} · lanes only` : `${total} cards`}
      </p>
      {active ? (
        <button type="button" data-filter-clear="" onClick={() => onChange({ agent: "", model: "" })}>
          Clear
        </button>
      ) : null}
    </form>
  );
}
