import { useEffect, useState } from "react";
import { acceptCostHud, COST_SCOPES, scopeFigures, type CostHudDoc, type CostScope } from "./types";

type Source = "loading" | "ledger" | "unavailable" | "refused";

const REFUSED_NOTE = "MOCK ledger refused. Figures are not measured.";
const UNAVAILABLE_NOTE = "MOCK. The cost ledger is not reachable. Figures are not measured.";

export function CostHud({ project }: { project: string }) {
  const [doc, setDoc] = useState<CostHudDoc | null>(null);
  const [source, setSource] = useState<Source>("loading");

  useEffect(() => {
    let cancelled = false;
    const load = () => {
      void fetch(`/v1/projects/${encodeURIComponent(project)}/cost`, { cache: "no-store" })
        .then(async (response) => {
          if (cancelled) return;
          if (!response.ok) {
            setDoc(null);
            setSource("refused");
            return;
          }
          const body = (await response.json()) as CostHudDoc;
          if (cancelled) return;
          if (!acceptCostHud(body)) {
            setDoc(null);
            setSource("refused");
            return;
          }
          setDoc(body);
          setSource("ledger");
        })
        .catch(() => {
          if (!cancelled) {
            setDoc(null);
            setSource("unavailable");
          }
        });
    };
    load();
    const timer = window.setInterval(load, 2000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [project]);

  const note =
    source === "ledger" && doc
      ? doc.note
      : source === "refused"
        ? REFUSED_NOTE
        : source === "unavailable"
          ? UNAVAILABLE_NOTE
          : "MOCK. No live meter is connected. Figures are not measured.";

  return (
    <section
      className="cost-hud"
      data-cost-hud=""
      data-cost-label="MOCK"
      data-cost-measured="false"
      data-cost-source={source}
      aria-label="Cost and tokens, mock"
    >
      <strong className="cost-hud-badge" data-cost-badge="">
        MOCK
      </strong>
      <p className="cost-hud-note" data-cost-note="" title={note}>
        {note}
      </p>
      <ul className="cost-hud-scopes">
        {COST_SCOPES.map((name) => (
          <Scope key={name} name={name} doc={source === "ledger" ? doc : null} />
        ))}
      </ul>
    </section>
  );
}

function Scope({ name, doc }: { name: CostScope; doc: CostHudDoc | null }) {
  const rows = doc?.scopes[name];
  const value = scopeFigures(rows);
  const state = value === "not measured" ? "not-measured" : "figures";
  return (
    <li data-cost-scope={name} data-cost-state={state}>
      <span className="cost-hud-scope">{name}</span>
      <span data-cost-scope-value="">{value}</span>
    </li>
  );
}
