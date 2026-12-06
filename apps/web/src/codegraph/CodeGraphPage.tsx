import { useEffect, useMemo, useState } from "react";
import type { KeyboardEvent } from "react";
import { cardOverlap, cardPathText, peerOverlap, projectCodeLog, rejectionText } from "./fold.ts";
import { FIXTURE_JSONL } from "./fixture.ts";
import type { CardState } from "./types.ts";

function readReducedMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function CodeGraphPage() {
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [reducedMotion, setReducedMotion] = useState(readReducedMotion);
  const projected = useMemo(() => projectCodeLog(FIXTURE_JSONL), []);

  useEffect(() => {
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const onChange = () => setReducedMotion(media.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, []);

  const needle = query.trim().toLowerCase();
  const cards = projected.ok ? projected.projection.cards : [];
  const visible = cards.filter((card) => !needle || cardPathText(card).includes(needle));
  const selected = cards.find((card) => card.id === selectedId) ?? null;
  const warningPeers = cards.reduce(
    (count, card) => count + card.overlaps.filter((peer) => peerOverlap(card, peer) === "warning").length,
    0,
  );

  function select(id: string) {
    setSelectedId(id);
  }

  function onRowKey(event: KeyboardEvent<HTMLTableRowElement>, id: string) {
    if (event.key !== "Enter" && event.key !== " ") return;
    event.preventDefault();
    select(id);
  }

  return (
    <main
      className="cg-page"
      data-codegraph="conflict-prediction"
      data-source="mock-fixture"
      data-stub="MOCK"
      data-animated="false"
      data-motion={reducedMotion ? "reduce" : "allow"}
      data-event-count={projected.ok ? String(projected.events.length) : "0"}
    >
      <header className="topbar" data-topbar="">
        <h1>Conflict prediction</h1>
        <a href="/board">Board</a>
        <p className="stream">Overlap log</p>
      </header>
      <div className="cg-layout">
        <section className="cg-center" aria-label="Overlap projection">
          <p data-banner="stub">MOCK fixture. This view folds the overlap log. The caller graph is a fixture.</p>
          <p className="muted">
            Assigned conflicts copy the base and both diffs onto the owning card. Return lane working.
          </p>
          {projected.ok ? (
            <p className="cg-counts" data-counts="">
              <span data-warning-peers={warningPeers}>{warningPeers} overlap warnings</span>
              <span data-claims={cards.filter((card) => card.hold.paths.length > 0 || card.hold.modules.length > 0).length}>
                {cards.filter((card) => card.hold.paths.length > 0 || card.hold.modules.length > 0).length} claims
              </span>
              <span data-sequenced={cards.filter((card) => card.sequenced_after.length > 0).length}>
                {cards.filter((card) => card.sequenced_after.length > 0).length} sequenced
              </span>
              <span data-assigned={cards.reduce((count, card) => count + card.conflicts.length, 0)}>
                {cards.reduce((count, card) => count + card.conflicts.length, 0)} assigned back
              </span>
              <span data-rejected={projected.projection.rejected.length}>
                {projected.projection.rejected.length} rejected
              </span>
            </p>
          ) : (
            <p data-log-error="">{projected.error}</p>
          )}
          <label className="cg-search">
            Paths
            <input
              data-path-search=""
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
          {projected.ok && cards.length === 0 ? <p data-codegraph-empty="">No overlap events</p> : null}
          {projected.ok && cards.length > 0 && visible.length === 0 ? <p data-filter-empty="">No paths match.</p> : null}
          {visible.length > 0 ? (
            <div className="cg-table-wrap">
              <table className="cg-table" data-list="overlaps">
                <caption>File overlap from the overlap log</caption>
                <thead>
                  <tr>
                    <th>Card</th>
                    <th>Prediction</th>
                    <th>Hold</th>
                    <th>Order</th>
                  </tr>
                </thead>
                <tbody>
                  {visible.map((card) => (
                    <CardRow
                      key={card.id}
                      card={card}
                      selected={selectedId === card.id}
                      onSelect={select}
                      onKeyDown={onRowKey}
                    />
                  ))}
                </tbody>
              </table>
            </div>
          ) : null}
          {projected.ok ? (
            <section className="cg-assigned" aria-label="Assigned conflicts">
              <h2>Assigned back</h2>
              {cards.every((card) => card.conflicts.length === 0) ? (
                <p data-conflicts="none">No conflict has been assigned.</p>
              ) : (
                cards.flatMap((card) =>
                  card.conflicts.map((conflict) => (
                    <article
                      key={`${card.id}:${conflict.path}:${conflict.base}`}
                      className="cg-conflict"
                      data-assigned-conflict={card.id}
                      data-conflict-path={conflict.path}
                      data-return-lane={conflict.return_lane}
                      data-conflict-label={conflict.label}
                    >
                      <h3>
                        {card.id} · {conflict.path}
                      </h3>
                      <p>
                        Label {conflict.label}. Return lane {conflict.return_lane}.
                      </p>
                      <div className="cg-diffs">
                        <div>
                          <h4>Base</h4>
                          <pre data-base="">{conflict.base}</pre>
                        </div>
                        <div>
                          <h4>Ours</h4>
                          <pre data-ours="">{conflict.ours}</pre>
                        </div>
                        <div>
                          <h4>Theirs</h4>
                          <pre data-theirs="">{conflict.theirs}</pre>
                        </div>
                      </div>
                    </article>
                  )),
                )
              )}
            </section>
          ) : null}
          {projected.ok && projected.projection.rejected.length > 0 ? (
            <section aria-label="Rejected overlap events">
              <h2>Rejected</h2>
              <ul data-rejected="">
                {projected.projection.rejected.map((item) => (
                  <li key={item.id} data-rejected-id={item.id}>
                    {item.id}: {rejectionText(item.reason)}
                  </li>
                ))}
              </ul>
            </section>
          ) : null}
          {projected.ok ? (
            <section aria-label="Log fold">
              <h2>Log fold</h2>
              <ol data-mock-lines="">
                {projected.lines.map((line) => (
                  <li key={line} data-mock-line="">
                    {line}
                  </li>
                ))}
              </ol>
            </section>
          ) : null}
          <section aria-label="Overlap log">
            <h2>Overlap log</h2>
            <pre className="cg-log" data-source-log="">
              {FIXTURE_JSONL}
            </pre>
          </section>
        </section>
        <aside className="cg-inspector" aria-label="Inspector">
          <h2>Inspector</h2>
          {selected ? <CardDetail card={selected} /> : <p>Select a card.</p>}
        </aside>
      </div>
    </main>
  );
}

function CardRow({
  card,
  selected,
  onSelect,
  onKeyDown,
}: {
  card: CardState;
  selected: boolean;
  onSelect: (id: string) => void;
  onKeyDown: (event: KeyboardEvent<HTMLTableRowElement>, id: string) => void;
}) {
  const overlap = cardOverlap(card);
  return (
    <tr
      data-card-id={card.id}
      data-card-overlap={overlap}
      data-warned={card.warned ? "yes" : "no"}
      data-graph-label={card.graph_label ?? ""}
      data-selected={selected ? "yes" : "no"}
      data-hold={join(card.hold.paths, card.hold.modules)}
      data-sequenced-after={card.sequenced_after.join(" ")}
      data-sequenced-paths={card.sequenced_paths.join(" ")}
      data-waiting-on={card.waiting_holders.join(" ")}
      aria-selected={selected}
      tabIndex={0}
      onClick={() => onSelect(card.id)}
      onKeyDown={(event) => onKeyDown(event, card.id)}
    >
      <th scope="row">{card.id}</th>
      <td>
        {card.overlaps.length === 0 ? (
          <p data-overlap={overlap}>{overlap === "not_recorded" ? "not recorded" : "no shared paths"}</p>
        ) : (
          <ul>
            {card.overlaps.map((peer) => {
              const state = peerOverlap(card, peer);
              return (
                <li
                  key={peer.card_id}
                  data-overlap={state}
                  data-peer={peer.card_id}
                  data-ratio={peer.overlap_per_ten_thousand}
                  data-threshold={card.threshold_per_ten_thousand ?? 0}
                  data-shared={peer.shared_paths.join(",")}
                >
                  {peer.card_id} · {peer.shared_paths.join(", ")} · {peer.overlap_per_ten_thousand}/10000
                </li>
              );
            })}
          </ul>
        )}
      </td>
      <td>{join(card.hold.paths, card.hold.modules) || "—"}</td>
      <td>
        {card.sequenced_after.length > 0 ? `after ${card.sequenced_after.join(", ")}` : null}
        {card.waiting_holders.length > 0 ? `waits on ${card.waiting_holders.join(", ")}` : null}
        {card.sequenced_after.length === 0 && card.waiting_holders.length === 0 ? "—" : null}
      </td>
    </tr>
  );
}

function CardDetail({ card }: { card: CardState }) {
  return (
    <div data-inspector-card={card.id}>
      <p data-inspector-label={card.graph_label ?? ""}>Graph label {card.graph_label ?? "not recorded"}</p>
      <p>Touched {card.touched.join(", ") || "—"}</p>
      <p>Expanded {card.expanded.join(", ") || "—"}</p>
      <p>Hold {join(card.hold.paths, card.hold.modules) || "—"}</p>
      {card.sequenced_after.length > 0 ? (
        <p data-inspector-sequence="">
          Sequenced after {card.sequenced_after.join(", ")} for {card.sequenced_paths.join(", ") || "—"}
        </p>
      ) : null}
      {card.waiting_holders.length > 0 ? (
        <p data-inspector-wait="">
          Waits on {card.waiting_holders.join(", ")} for {card.waiting_paths.join(", ") || "—"}
        </p>
      ) : null}
      <ul>
        {card.overlaps.map((peer) => (
          <li key={peer.card_id} data-inspector-peer={peer.card_id}>
            {peer.card_id} {peer.shared_paths.join(", ")} {peer.overlap_per_ten_thousand}/10000
          </li>
        ))}
      </ul>
      {card.conflicts.map((conflict) => (
        <div key={conflict.path}>
          <p>
            {conflict.path} label {conflict.label} return lane {conflict.return_lane}
          </p>
          <pre data-inspector-base="">{conflict.base}</pre>
          <pre data-inspector-ours="">{conflict.ours}</pre>
          <pre data-inspector-theirs="">{conflict.theirs}</pre>
        </div>
      ))}
    </div>
  );
}

function join(paths: string[], modules: string[]): string {
  const parts = [...paths];
  if (modules.length > 0) parts.push(`modules ${modules.join(", ")}`);
  return parts.join("; ");
}
