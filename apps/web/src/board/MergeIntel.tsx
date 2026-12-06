import { conflictText, evidenceWord, intelOf } from "./format";
import type { Card, Evidence, MergeIntel } from "./types";

/**
 * Compact status rows: pass, fail, and muted for a signal the log has not
 * recorded. Monospace readouts. No motion. Missing evidence stays muted.
 */
export function SignalRow({
  cardId,
  intel,
  scope = "card",
}: {
  cardId: string;
  intel: MergeIntel;
  scope?: "card" | "panel" | "factory";
}) {
  const conflict = intel.conflict.level;
  const marker =
    scope === "factory"
      ? { "data-factory-intel": cardId }
      : scope === "panel"
        ? { "data-merge-panel-intel": cardId }
        : { "data-merge-intel": cardId };
  return (
    <div className="signal-row" {...marker}>
      <span className="signal" data-conflict={conflict} data-state={conflict}>
        conflict {conflictText(intel.conflict)}
      </span>
      <EvidenceBadge name="agent_finished" label="agent" state={intel.review.agent_finished} />
      <EvidenceBadge name="gates" label="gates" state={intel.review.gates} />
      <EvidenceBadge name="cross_family_review" label="review" state={intel.review.cross_family_review} />
      <EvidenceBadge name="qa" label="qa" state={intel.review.qa} />
      <EvidenceBadge name="ci" label="ci" state={intel.review.ci} />
    </div>
  );
}

function EvidenceBadge({ name, label, state }: { name: string; label: string; state: Evidence }) {
  return (
    <span className="signal" data-signal={name} data-state={state}>
      {label} {evidenceWord(state)}
    </span>
  );
}

export function MergePanel({ cards }: { cards: Card[] }) {
  const ordered = [...cards].sort((left, right) => (left.id < right.id ? -1 : left.id > right.id ? 1 : 0));
  return (
    <section className="merge-intel" data-merge-panel="">
      <h2>Merge intelligence</h2>
      <p className="muted">Read from the event log. A signal with no event stays not recorded.</p>
      {ordered.length === 0 ? (
        <p className="surface-inline" data-surface-state="empty" data-merge-empty="">
          No cards
        </p>
      ) : null}
      {ordered.map((card) => (
        <div key={card.id} className="merge-row">
          <span className="merge-id">{card.id}</span>
          <SignalRow cardId={card.id} intel={intelOf(card)} scope="panel" />
        </div>
      ))}
    </section>
  );
}

export function FactoryMergePanel({
  status,
  tickets,
  cards,
}: {
  status: string;
  tickets: Array<{ id: string; version: string; status: string }>;
  cards: Card[];
}) {
  const byId = new Map(cards.map((card) => [card.id, card]));
  return (
    <section className="merge-intel" data-factory-merge="">
      <h2>Factory</h2>
      <p className="muted" data-factory-panel-status={status}>
        {status}
      </p>
      {tickets.length === 0 ? (
        <p className="surface-inline" data-surface-state="empty" data-factory-tickets="none">
          No factory tickets on the board
        </p>
      ) : null}
      {tickets.map((ticket) => {
        const card = byId.get(ticket.id);
        return (
          <div key={ticket.id} className="merge-row" data-factory-ticket={ticket.id}>
            <span className="merge-id">
              {ticket.id} {ticket.status}
            </span>
            {card ? (
              <SignalRow cardId={ticket.id} intel={intelOf(card)} scope="factory" />
            ) : (
              <p data-factory-missing={ticket.id}>not on the board</p>
            )}
          </div>
        );
      })}
    </section>
  );
}
