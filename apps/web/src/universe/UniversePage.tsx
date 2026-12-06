import { useEffect, useMemo, useState } from "react";
import type { KeyboardEvent } from "react";
import { SurfaceState } from "../chrome/SurfaceState";
import { ThemeSwitch } from "../theme/ThemeSwitch";
import { stage2BrainFold } from "./brain.ts";
import { stubFoldRequest, stubLayoutRequest } from "./fixture.ts";
import { universeBrainEnabled } from "./flags.ts";
import type { LayoutReply, LayoutResult } from "./types.ts";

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
        <header className="topbar">
          <h1>Universe and Brain are off</h1>
        </header>
        <p>Stage 2 prep stays behind the universe flag.</p>
        <ThemeSwitch />
        <SurfaceState
          kind="empty"
          title="Stage 2 prep stays behind the universe flag."
          detail="This is not a live fleet. The prep screen, when enabled, is a MOCK fixture."
        />
      </main>
    );
  }
  return <SkyShell initialMode={initialMode} />;
}

function SkyShell({ initialMode }: { initialMode: SkyMode }) {
  const [mode, setMode] = useState<SkyMode>(initialMode);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [reducedMotion, setReducedMotion] = useState(readReducedMotion);
  const [layout, setLayout] = useState<LayoutResult | null>(null);
  const [layoutSource, setLayoutSource] = useState<"waiting" | "worker" | "error">("waiting");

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

  const needle = query.trim().toLowerCase();
  const stars = (layout?.stars ?? []).filter((star) => !needle || star.path.toLowerCase().includes(needle));
  const neurons = (folded?.neurons ?? []).filter(
    (neuron) => !needle || neuron.title.toLowerCase().includes(needle) || neuron.id.toLowerCase().includes(needle),
  );
  const selectedStar = layout?.stars.find((star) => star.id === selectedId) ?? null;
  const selectedNeuron = folded?.neurons.find((neuron) => neuron.id === selectedId) ?? null;
  const repos = [...new Set((layout?.stars ?? []).map((star) => star.repoId))];

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.target instanceof HTMLInputElement) return;
    if (event.key === "7") setMode("universe");
    if (event.key === "8") setMode("brain");
  }

  return (
    <div
      className="sky-shell"
      data-universe-flag="on"
      data-stage="stage-2-prep"
      data-stub="MOCK"
      data-mode={mode}
      data-layout-source={layoutSource}
      data-solver={layout?.solver ?? ""}
      data-animated="false"
      data-fold-duration={folded ? String(folded.durationMs) : ""}
      data-worker-reduced-motion={layout ? String(layout.reducedMotion) : ""}
      tabIndex={0}
      onKeyDown={onKeyDown}
    >
      <aside className="sky-rail" aria-label="Rail">
        <p className="rail-label">{mode === "universe" ? "Repositories" : "Memory banks"}</p>
        {mode === "universe"
          ? repos.map((repoId) => (
              <p key={repoId} data-repo={repoId}>
                {repoId}
              </p>
            ))
          : (folded?.lobes ?? []).map((lobe) => (
              <p key={lobe.id} data-lobe={lobe.id} data-lobe-scope={lobe.scope}>
                {lobe.label}
              </p>
            ))}
      </aside>
      <section className="sky-center" aria-label="List view">
        <header className="sky-banner">
          <h1>Universe and Brain</h1>
          <p data-banner="stub">
            MOCK fixture · STUB layout worker · Stage 2 prep
          </p>
          <p>No live agents. No memory service. The list is the view.</p>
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
          <ThemeSwitch />
        </div>
        <p id="replay-note" className="muted">
          Replay from the event log is not in this prep.
        </p>
        {layoutSource === "error" ? (
          <>
            <p data-layout-error="">Layout worker stub failed.</p>
            <SurfaceState
              kind="error"
              kicker="MOCK"
              title="Layout worker stub failed."
              detail="This prep screen is a MOCK fixture. It does not invent a layout."
              layoutError
            />
          </>
        ) : null}
        {layoutSource === "waiting" ? (
          <>
            <p data-loading="universe" role="status">
              Loading layout… MOCK fixture
            </p>
            <p>Layout worker stub running.</p>
            <SurfaceState
              kind="loading"
              kicker="MOCK"
              title="Layout worker stub running."
              detail="MOCK fixture. No live agents and no memory service."
            />
          </>
        ) : null}
        {mode === "universe" && layout ? (
          <>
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
                    <td>{star.path}</td>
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
                  data-filament-kind={filament.kind}
                  data-filament-from={filament.fromStarId}
                  data-filament-to={filament.toStarId}
                  data-filament-symbol={filament.symbol}
                >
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
        {mode === "brain" && folded ? (
          <>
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
                    <td>{neuron.title}</td>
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
            <p data-inspector-star={selectedStar.id}>{selectedStar.path}</p>
            <p>
              {selectedStar.x}, {selectedStar.y}, {selectedStar.z}
            </p>
            <ul>
              {(layout?.filaments ?? [])
                .filter((filament) => filament.fromStarId === selectedStar.id || filament.toStarId === selectedStar.id)
                .map((filament) => (
                  <li key={filament.id}>
                    {filament.kind} {filament.symbol}
                  </li>
                ))}
            </ul>
          </>
        ) : null}
        {mode === "brain" && selectedNeuron ? (
          <>
            <p data-inspector-lesson={selectedNeuron.id}>{selectedNeuron.title}</p>
            <p>Brightness {selectedNeuron.brightness}</p>
            <p>Memory service is not connected.</p>
          </>
        ) : null}
        {mode === "universe" && !selectedStar ? <p>Select a star.</p> : null}
        {mode === "brain" && !selectedNeuron ? <p>Select a lesson. Memory service is not connected.</p> : null}
      </aside>
    </div>
  );
}
