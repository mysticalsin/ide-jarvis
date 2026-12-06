import { familyLabel, formatMs, intelOf } from "./format";
import { SignalRow } from "./MergeIntel";
import { authorFamilyKey, NO_OTHER_FAMILY, reviewQueue, type QueueAgent, type ReviewQueueRow } from "./reviewQueue";
import type { BoardResponse } from "./types";

/**
 * Cross-family review queue. Every row is a projection of the board document.
 * The queue does not invent a verdict, a SHA, or a reviewer who is not registered.
 */
export function ReviewQueue({
  board,
  agents,
  nowMs,
  onRequest,
}: {
  board: BoardResponse;
  agents: QueueAgent[];
  nowMs: number;
  onRequest: (cardId: string) => void;
}) {
  const rows = reviewQueue(board, agents, nowMs);
  return (
    <section
      className="review-queue"
      data-review-queue=""
      data-review-queue-source="event-log"
      data-review-queue-count={rows.length}
      data-review-queue-order={rows.map((row) => row.card.id).join(",")}
      aria-label="Cross-family review queue"
    >
      <div className="review-queue-head">
        <h2>Review queue</h2>
        <span className="review-queue-count">{rows.length}</span>
      </div>
      <p className="muted">
        In review cards waiting for a reviewer from another model family. Order is conflict risk, then
        gate failures, then longest wait. Each packet is the event log.
      </p>
      {rows.length === 0 ? (
        <p data-review-queue-empty="">No cards waiting for a cross-family review</p>
      ) : (
        <ol className="review-queue-list">
          {rows.map((row) => (
            <QueueRow key={row.card.id} row={row} onRequest={onRequest} />
          ))}
        </ol>
      )}
    </section>
  );
}

function QueueRow({ row, onRequest }: { row: ReviewQueueRow; onRequest: (cardId: string) => void }) {
  const { card, reviewer } = row;
  const author = authorFamilyKey(card.author_family);
  const gates = card.gates ?? [];
  const ready = reviewer != null;
  return (
    <li
      className={`review-queue-row review-queue-${row.risk}`}
      data-review-queue-row={card.id}
      data-rank={row.rank}
      data-risk={row.risk}
    >
      <div className="review-queue-title">
        <span className="review-rank" data-queue-rank={row.rank}>
          {row.rank}
        </span>
        <h3 data-queue-title={card.title}>{card.title}</h3>
        <span className="wait-badge" data-queue-wait={formatMs(row.waitMs)}>
          {formatMs(row.waitMs)}
        </span>
      </div>
      <p className="meta" data-queue-author={author} data-queue-id={card.id}>
        {card.id}
        {author ? ` · ${familyLabel(card.author_family)}` : ""}
        {card.branch ? ` · ${card.branch}` : ""}
        {` · ${card.gate_failures} gate failures`}
      </p>
      <p className="sr-only" data-queue-gate-failures={card.gate_failures}>
        {card.gate_failures}
      </p>
      <SignalRow cardId={card.id} intel={intelOf(card)} scope="queue" />
      <div className="review-packet" data-evidence-packet={card.id}>
        <p className="review-packet-label">Evidence packet</p>
        {gates.length === 0 ? (
          <p data-queue-gates="none">no gate results recorded</p>
        ) : (
          <ul>
            {gates.map((gate) => (
              <li key={gate.id} data-queue-gate={gate.id} data-queue-gate-passed={gateFlag(gate.passed)}>
                {gate.id} {gateWord(gate.passed)}
                {gate.evidence ? ` · ${gate.evidence}` : ""}
              </li>
            ))}
          </ul>
        )}
        {card.gates_note ? <p data-queue-gates-note={card.gates_note}>{card.gates_note}</p> : null}
        {row.sameFamily.length === 0 ? null : (
          <ul>
            {row.sameFamily.map((rejected) => (
              <li key={rejected.event_id} data-queue-same-family="SameFamilyReview" data-queue-rejection={rejected.event_id}>
                SameFamilyReview {rejected.event_id}
              </li>
            ))}
          </ul>
        )}
      </div>
      {reviewer ? (
        <p data-queue-reviewer={reviewer.id} data-queue-reviewer-family={reviewer.family}>
          Other family: {reviewer.id} {reviewer.family}
        </p>
      ) : (
        <p data-queue-reviewer="none">{NO_OTHER_FAMILY}</p>
      )}
      <button
        type="button"
        data-queue-request={card.id}
        data-review-ready={ready ? "yes" : "no"}
        disabled={!ready}
        title={ready ? "Request review" : NO_OTHER_FAMILY}
        onClick={() => onRequest(card.id)}
      >
        Request review
      </button>
    </li>
  );
}

function gateWord(passed: boolean | null): string {
  if (passed === true) return "passed";
  if (passed === false) return "failed";
  return "not recorded";
}

function gateFlag(passed: boolean | null): string {
  if (passed === true) return "true";
  if (passed === false) return "false";
  return "not_recorded";
}
