import { useEffect, useMemo, useState } from "react";
import { MockBadge } from "../chrome/MockBadge";
import type { KeyboardEvent } from "react";
import { BrainFoldBanner, BrainFoldInspector, BrainFoldLists, BrainLobeList, useDaemonFold } from "./BrainLive.tsx";
import { foldDurationMs, stage2BrainFold } from "./brain.ts";
import { liveFoldTarget, type LiveFoldTarget } from "./daemonFold.ts";
import { stubFoldRequest, stubLayoutRequest } from "./fixture.ts";
import { universeBrainEnabled } from "./flags.ts";
import {
  BRAIN_PAINT,
  STUB_SKY_ALERTS,
  UNIVERSE_PAINT,
  countSkyAlerts,
  plotPercents,
  repositoryArms,
  skyMarkFor,
  tokenId,
} from "./paint.ts";
import type { SkyAlertCounts } from "./paint.ts";
import type { CodeGraphFilament, Comet, LayoutReply, LayoutResult, PlacedStar } from "./types.ts";

type SkyMode = "universe" | "brain";

interface UniversePageProps {
  search: string;
  envFlag: string | undefined;
  initialMode: SkyMode;
}

function readReducedMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function UniversePage({ search, envFlag, initialMode }: UniversePageProps) {
  if (!universeBrainEnabled(search, envFlag)) {
    return (
      <main className="home" data-universe-flag="off">
        <header className="topbar" data-topbar="">
          <h1>Universe and Brain are off</h1>
        </header>
        <div className="home-body">
          <p>Stage 2 prep stays behind the universe flag.</p>
        </div>
      </main>
    );
  }
  return <SkyShell initialMode={initialMode} live={liveFoldTarget(search)} />;
}

function SkyShell({ initialMode, live }: { initialMode: SkyMode; live: LiveFoldTarget | null }) {
  const [mode, setMode] = useState<SkyMode>(initialMode);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [reducedMotion, setReducedMotion] = useState(readReducedMotion);
  const [layout, setLayout] = useState<LayoutResult | null>(null);
  const [layoutSource, setLayoutSource] = useState<"waiting" | "worker" | "error">("waiting");
  const [folding, setFolding] = useState(false);
  const brainLoad = useDaemonFold(live?.org ?? "", live?.project ?? "", live !== null);

  useEffect(() => {
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const onChange = () => setReducedMotion(media.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    const worker = new Worker(new URL("./star-layout.worker.ts", import.meta.url), { type: "module" });
    const request = stubLayoutRequest(reducedMotion);
    const onMessage = (event: MessageEvent<LayoutReply>) => {
      const result = event.data?.result;
      if (!result || result.stub !== true || result.solver !== "stub") return;
      setLayout(result);
      setLayoutSource("worker");
    };
    const onError = () => setLayoutSource("error");
    worker.addEventListener("message", onMessage);
    worker.addEventListener("error", onError);
    worker.postMessage({ id: 1, request });
    return () => {
      worker.removeEventListener("message", onMessage);
      worker.removeEventListener("error", onError);
      worker.terminate();
    };
  }, [reducedMotion]);

  const folded = useMemo(
    () => (layout ? stage2BrainFold.fold(stubFoldRequest(layout.stars, reducedMotion)) : null),
    [layout, reducedMotion],
  );
  const liveBrain = live !== null && mode === "brain";

  useEffect(() => {
    if (!liveBrain || brainLoad.status !== "ready" || reducedMotion) {
      setFolding(false);
      return;
    }
    setFolding(true);
    const timer = window.setTimeout(() => setFolding(false), foldDurationMs(false));
    return () => window.clearTimeout(timer);
  }, [liveBrain, brainLoad.status, reducedMotion, live?.org, live?.project]);

  const needle = query.trim().toLowerCase();
  const stars = (layout?.stars ?? []).filter((star) => !needle || star.path.toLowerCase().includes(needle));
  const neurons = (folded?.neurons ?? []).filter(
    (neuron) => !needle || neuron.title.toLowerCase().includes(needle) || neuron.id.toLowerCase().includes(needle),
  );
  const selectedStar = layout?.stars.find((star) => star.id === selectedId) ?? null;
  const selectedNeuron = folded?.neurons.find((neuron) => neuron.id === selectedId) ?? null;
  const arms = repositoryArms(stars);
  const repos = [...new Set(arms.map((arm) => arm.repoId))];
  const alerts = countSkyAlerts(STUB_SKY_ALERTS);

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.target instanceof HTMLInputElement) return;
    if (event.key === "7") setMode("universe");
    if (event.key === "8") setMode("brain");
  }

  return (
    <div
      className="sky-shell"
      data-universe-flag="on"
      data-stage={liveBrain ? "brain-fold" : "stage-2-prep"}
      data-stub={liveBrain ? (brainLoad.fold?.source === "local_stub" ? "MOCK" : "pending") : "MOCK"}
      data-mode={mode}
      data-layout-source={layoutSource}
      data-solver={layout?.solver ?? ""}
      data-animated={liveBrain && folding ? "true" : "false"}
      data-fold-duration={liveBrain ? String(foldDurationMs(reducedMotion)) : folded ? String(folded.durationMs) : ""}
      data-worker-reduced-motion={layout ? String(layout.reducedMotion) : ""}
      tabIndex={0}
      onKeyDown={onKeyDown}
    >
      <aside className="sky-rail" aria-label="Rail">
        <p className="rail-label">{mode === "universe" ? "Repositories" : "Memory banks"}</p>
        {mode === "universe" ? (
          arms.length === 0 ? (
            <p>No matching repository.</p>
          ) : (
            repos.map((repoId) => (
              <div key={repoId} className="sky-repo" data-repo={repoId}>
                <p>{repoId}</p>
                <ul className="sky-arms">
                  {arms
                    .filter((arm) => arm.repoId === repoId)
                    .map((arm) => (
                      <li key={`${repoId}/${arm.folder}`} data-folder={arm.folder}>
                        {arm.folder}
                      </li>
                    ))}
                </ul>
              </div>
            ))
          )
        ) : liveBrain ? (
          <BrainLobeList fold={brainLoad.fold} status={brainLoad.status} />
        ) : (
          (folded?.lobes ?? []).map((lobe) => (
            <p key={lobe.id} data-lobe={lobe.id} data-lobe-scope={lobe.scope}>
              {lobe.label}
            </p>
          ))
        )}
      </aside>
      <section className="sky-center" aria-label="List view">
        <header className="sky-banner">
          <h1>Universe and Brain</h1>
          {liveBrain ? (
            <BrainFoldBanner load={brainLoad} />
          ) : (
            <>
              <p data-banner="stub">
                <MockBadge /> fixture · STUB layout worker · Stage 2 prep
              </p>
              <p>No live agents. No memory service. The list is the view.</p>
            </>
          )}
        </header>
        <div className="sky-tools">
          <button type="button" data-mode-button="universe" aria-pressed={mode === "universe"} onClick={() => setMode("universe")}>
            Universe
          </button>
          <button type="button" data-mode-button="brain" aria-pressed={mode === "brain"} onClick={() => setMode("brain")}>
            Brain
          </button>
          <label>
            Search
            <input
              data-sky-search=""
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
          <button type="button" data-replay="disabled" disabled aria-describedby="replay-note">
            Watch it grow
          </button>
        </div>
        <p id="replay-note" className="muted">
          Replay from the event log is not in this prep.
        </p>
        {layoutSource === "error" ? <p data-layout-error="">Layout worker stub failed.</p> : null}
        {layoutSource === "waiting" ? (
          <>
            <p data-loading="universe" role="status">
              Loading layout… MOCK fixture
            </p>
            <p>Layout worker stub running.</p>
          </>
        ) : null}
        {mode === "universe" && layout ? (
          <>
            <TokenLegend heading="MOCK sky tokens" rows={UNIVERSE_PAINT} alerts={alerts} />
            <p data-sky-alerts="MOCK">MOCK · the stub log has no needs-you, gate-failure, or overlap event.</p>
            <SkyPlot stars={stars} filaments={layout.filaments} comets={layout.comets} />
            <table data-list="stars">
              <caption>Stars from the layout worker stub</caption>
              <thead>
                <tr>
                  <th>Path</th>
                  <th>x</th>
                  <th>y</th>
                  <th>z</th>
                  <th>Size</th>
                  <th>Brightness</th>
                </tr>
              </thead>
              <tbody>
                {stars.map((star) => (
                  <tr
                    key={star.id}
                    data-star-id={star.id}
                    data-size={star.size}
                    data-brightness={star.brightness}
                    data-x={star.x}
                    data-y={star.y}
                    data-z={star.z}
                    data-selected={selectedId === star.id ? "yes" : "no"}
                    tabIndex={0}
                    onClick={() => setSelectedId(star.id)}
                    onKeyDown={(event) => {
                      if (event.key !== "Enter" && event.key !== " ") return;
                      event.preventDefault();
                      setSelectedId(star.id);
                    }}
                  >
                    <td>
                      <span
                        className="sky-star-mark"
                        data-token="universe-star"
                        style={{ opacity: star.brightness, width: `${Math.round(8 + star.size * 4)}px` }}
                      />
                      {star.path}
                    </td>
                    <td>{star.x}</td>
                    <td>{star.y}</td>
                    <td>{star.z}</td>
                    <td>{star.size}</td>
                    <td>{star.brightness}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <ul data-filaments="">
              {layout.filaments.map((filament) => (
                <li
                  key={filament.id}
                  className="sky-filament"
                  data-filament-kind={filament.kind}
                  data-filament-from={filament.fromStarId}
                  data-filament-to={filament.toStarId}
                  data-filament-symbol={filament.symbol}
                >
                  <span className="sky-swatch" data-token="universe-filament" />
                  {filament.kind} {filament.symbol} {filament.fromStarId} {filament.toStarId}
                </li>
              ))}
            </ul>
            <ul data-comets="">
              {layout.comets.map((comet) => (
                <li key={comet.id} data-comet-event={comet.eventId} data-comet-action={comet.action} data-comet-star={comet.starId}>
                  {comet.action} {comet.starId} {comet.eventId}
                </li>
              ))}
            </ul>
            <p data-dropped-filaments={layout.droppedFilaments}>Dropped filaments {layout.droppedFilaments}</p>
            <p data-dropped-activity={layout.droppedActivity}>Dropped activity {layout.droppedActivity}</p>
          </>
        ) : null}
        {liveBrain ? (
          <div className="brain-fold-layer" data-fold-layer="" data-folding={folding ? "yes" : "no"}>
            <BrainFoldLists load={brainLoad} query={query} selectedId={selectedId} onSelect={setSelectedId} />
          </div>
        ) : null}
        {mode === "brain" && !liveBrain && folded ? (
          <>
            <TokenLegend heading="MOCK brain tokens" rows={BRAIN_PAINT} alerts={null} />
            <p data-fold-paint="brain-fold">MOCK · fold token {folded.durationMs}ms · not played</p>
            <table data-list="neurons">
              <caption>Lessons folded by memory bank</caption>
              <thead>
                <tr>
                  <th>Lesson</th>
                  <th>Bank</th>
                  <th>Brightness</th>
                  <th>Stars</th>
                </tr>
              </thead>
              <tbody>
                {neurons.map((neuron) => (
                  <tr
                    key={neuron.id}
                    data-lesson={neuron.id}
                    data-lesson-bank={neuron.lobeId}
                    data-brightness={neuron.brightness}
                    data-retiring={neuron.retiring ? "yes" : "no"}
                    data-lesson-stars={neuron.starIds.join(" ")}
                    data-selected={selectedId === neuron.id ? "yes" : "no"}
                    tabIndex={0}
                    onClick={() => setSelectedId(neuron.id)}
                    onKeyDown={(event) => {
                      if (event.key !== "Enter" && event.key !== " ") return;
                      event.preventDefault();
                      setSelectedId(neuron.id);
                    }}
                  >
                    <td>
                      <span
                        className="sky-neuron-mark"
                        data-token="brain-neuron"
                        style={{ opacity: neuron.brightness }}
                      />
                      <span className="lesson-name" data-paint={neuron.retiring ? "brain-lesson-dim" : "brain-lesson"}>
                        {neuron.title}
                      </span>
                    </td>
                    <td>{neuron.lobeId}</td>
                    <td>{neuron.brightness}</td>
                    <td>{neuron.starIds.join(", ")}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <ul data-synapses="">
              {folded.synapses.map((synapse) => (
                <li
                  key={synapse.id}
                  data-synapse-kind={synapse.kind}
                  data-synapse-from={synapse.fromId}
                  data-synapse-to={synapse.toId}
                  data-synapse-event={synapse.eventId ?? ""}
                >
                  <span className="sky-swatch" data-token={synapse.kind === "recall" ? "brain-spark" : "brain-synapse"} />
                  {synapse.kind} {synapse.fromId} {synapse.toId}
                </li>
              ))}
            </ul>
            <p data-unlinked-stars={folded.unlinkedStarIds.join(" ")}>Unlinked {folded.unlinkedStarIds.join(", ")}</p>
          </>
        ) : null}
      </section>
      <aside className="sky-inspector" aria-label="Inspector">
        <h2>Inspector</h2>
        {mode === "universe" && selectedStar ? (
          <>
            <p data-inspector-star={selectedStar.id}>
              <span className="sky-star-mark" data-token="universe-star" style={{ opacity: selectedStar.brightness }} />
              {selectedStar.path}
            </p>
            <p>
              {selectedStar.x}, {selectedStar.y}, {selectedStar.z}
            </p>
            <ul>
              {(layout?.filaments ?? [])
                .filter((filament) => filament.fromStarId === selectedStar.id || filament.toStarId === selectedStar.id)
                .map((filament) => (
                  <li key={filament.id} className="sky-filament">
                    <span className="sky-swatch" data-token="universe-filament" />
                    {filament.kind} {filament.symbol}
                  </li>
                ))}
            </ul>
          </>
        ) : null}
        {liveBrain ? <BrainFoldInspector load={brainLoad} selectedId={selectedId} /> : null}
        {mode === "brain" && !liveBrain && selectedNeuron ? (
          <>
            <p
              data-inspector-lesson={selectedNeuron.id}
              data-paint={selectedNeuron.retiring ? "brain-lesson-dim" : "brain-lesson"}
            >
              {selectedNeuron.title}
            </p>
            <p>Brightness {selectedNeuron.brightness}</p>
            <p>Memory service is not connected.</p>
          </>
        ) : null}
        {mode === "universe" && !selectedStar ? <p>Select a star.</p> : null}
        {mode === "brain" && !liveBrain && !selectedNeuron ? <p>Select a lesson. Memory service is not connected.</p> : null}
      </aside>
    </div>
  );
}

function TokenLegend({
  heading,
  rows,
  alerts,
}: {
  heading: string;
  rows: readonly { cssVar: string; label: string }[];
  alerts: SkyAlertCounts | null;
}) {
  return (
    <section className="sky-legend-wrap" aria-label={heading}>
      <h2>{heading}</h2>
      <ul className="sky-legend" data-token-legend="MOCK">
        {rows.map((row) => {
          const mark = skyMarkFor(row.cssVar);
          const count = mark && alerts ? alerts[mark.countKey] : null;
          return (
            <li key={row.cssVar}>
              <span className="sky-swatch" data-token={tokenId(row.cssVar)} />
              <span>{row.label}</span>
              {mark && count !== null ? (
                <span data-mark={mark.id} data-mark-count={count}>
                  {count}
                </span>
              ) : null}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function SkyPlot({
  stars,
  filaments,
  comets,
}: {
  stars: PlacedStar[];
  filaments: CodeGraphFilament[];
  comets: Comet[];
}) {
  const points = plotPercents(stars);
  const at = new Map(stars.map((star, index) => [star.id, points[index]]));
  return (
    <figure className="sky-plot-wrap" data-sky-plot="MOCK">
      <figcaption>MOCK plot of stub coordinates. The list is the view.</figcaption>
      <svg className="sky-plot" viewBox="0 0 100 100" aria-hidden="true">
        {filaments.map((filament) => {
          const from = at.get(filament.fromStarId);
          const to = at.get(filament.toStarId);
          if (!from || !to) return null;
          return (
            <line
              key={filament.id}
              className="sky-plot-filament"
              data-plot-filament={filament.id}
              x1={from.left}
              y1={from.top}
              x2={to.left}
              y2={to.top}
            />
          );
        })}
        {stars.map((star, index) => {
          const point = points[index];
          if (!point) return null;
          return (
            <circle
              key={star.id}
              className="sky-plot-star"
              data-plot-star={star.id}
              cx={point.left}
              cy={point.top}
              r={Math.round((1.1 + star.size * 0.8) * 10) / 10}
              opacity={star.brightness}
            />
          );
        })}
        {comets.map((comet) => {
          const point = at.get(comet.starId);
          if (!point) return null;
          return (
            <circle
              key={comet.id}
              className="sky-plot-comet"
              data-plot-comet={comet.id}
              data-plot-comet-action={comet.action}
              cx={round1(point.left + 5)}
              cy={round1(point.top - 5)}
              r="1.8"
            />
          );
        })}
      </svg>
    </figure>
  );
}

function round1(value: number): number {
  return Math.round(value * 10) / 10;
}
