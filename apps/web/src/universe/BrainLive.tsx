import { useEffect, useState } from "react";
import {
  brightnessFromMillis,
  foldSourceLabel,
  lobeLabel,
  parseDaemonFold,
  type DaemonFold,
  type DaemonNeuron,
} from "./daemonFold.ts";

export interface BrainLoad {
  status: "idle" | "loading" | "ready" | "error";
  error: string | null;
  fold: DaemonFold | null;
}

export function useDaemonFold(org: string, project: string, enabled: boolean): BrainLoad {
  const [load, setLoad] = useState<BrainLoad>({ status: "idle", error: null, fold: null });

  useEffect(() => {
    if (!enabled) {
      setLoad({ status: "idle", error: null, fold: null });
      return;
    }
    const controller = new AbortController();
    setLoad({ status: "loading", error: null, fold: null });
    const path = `/v1/orgs/${encodeURIComponent(org)}/projects/${encodeURIComponent(project)}/brain?t=${Date.now()}`;
    void (async () => {
      try {
        const response = await fetch(path, { cache: "no-store", signal: controller.signal });
        const body: unknown = await response.json().catch(() => null);
        if (controller.signal.aborted) return;
        if (!response.ok) {
          const message =
            body && typeof body === "object" && body !== null && "error" in body && typeof body.error === "string"
              ? body.error
              : `brain fold request failed: ${response.status}`;
          setLoad({ status: "error", error: message, fold: null });
          return;
        }
        const fold = parseDaemonFold(body);
        if (!fold) {
          setLoad({ status: "error", error: "brain fold is incomplete", fold: null });
          return;
        }
        setLoad({ status: "ready", error: null, fold });
      } catch (err) {
        if (controller.signal.aborted) return;
        setLoad({
          status: "error",
          error: err instanceof Error ? err.message : "brain fold request failed",
          fold: null,
        });
      }
    })();
    return () => controller.abort();
  }, [org, project, enabled]);

  return load;
}

export function BrainFoldBanner({ load }: { load: BrainLoad }) {
  if (load.status === "error") {
    return (
      <>
        <p data-banner="error">Brain fold failed</p>
        <p data-brain-note="">Nothing was invented. This is not a memory service.</p>
      </>
    );
  }
  const label = load.fold ? foldSourceLabel(load.fold.source) : null;
  return (
    <>
      <p data-banner={label?.mock ? "stub" : "reading"}>{label ? label.text : "Reading the brain fold."}</p>
      <p data-brain-note="">This is not a memory service. The list is the view.</p>
    </>
  );
}

export function BrainLobeList({ fold, status }: { fold: DaemonFold | null; status: BrainLoad["status"] }) {
  if (status === "loading") return <p>Reading memory banks.</p>;
  if (status === "error") return <p>Memory banks were not loaded.</p>;
  const lobes = fold?.lobes ?? [];
  if (lobes.length === 0) return <p data-lobes-empty="">No memory banks.</p>;
  return (
    <>
      {lobes.map((lobe) => (
        <p key={lobe.id} data-lobe={lobe.id} data-lobe-scope={lobe.scope.type}>
          {lobeLabel(lobe.scope)}
        </p>
      ))}
    </>
  );
}

export function BrainFoldLists({
  load,
  query,
  selectedId,
  onSelect,
}: {
  load: BrainLoad;
  query: string;
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  if (load.status === "loading") return <p data-brain-status="loading">Reading the brain fold.</p>;
  if (load.status === "error") {
    return (
      <p data-brain-status="error" data-brain-error="">
        {load.error}
      </p>
    );
  }
  const fold = load.fold;
  if (!fold) return <p data-brain-status="error">brain fold is incomplete</p>;
  const needle = query.trim().toLowerCase();
  const neurons = fold.neurons.filter(
    (neuron) => !needle || neuron.title.toLowerCase().includes(needle) || neuron.id.toLowerCase().includes(needle),
  );
  return (
    <div data-brain-status="ready" data-brain-source={fold.source} data-neuron-total={fold.neurons.length}>
      {fold.neurons.length === 0 ? <p data-brain-empty="">No neurons.</p> : null}
      <table data-list="neurons">
        <caption>Memories and lessons from the brain fold</caption>
        <thead>
          <tr>
            <th>Kind</th>
            <th>Title</th>
            <th>Bank</th>
            <th>Brightness</th>
            <th>Card</th>
          </tr>
        </thead>
        <tbody>
          {neurons.map((neuron) => (
            <NeuronRow key={neuron.id} neuron={neuron} selected={selectedId === neuron.id} onSelect={onSelect} />
          ))}
        </tbody>
      </table>
      <ul data-synapses="">
        {fold.synapses.map((synapse, index) => (
          <li
            key={`${synapse.kind}:${synapse.from_id}:${synapse.to_id}:${index}`}
            data-synapse-kind={synapse.kind}
            data-synapse-from={synapse.from_id}
            data-synapse-to={synapse.to_id}
          >
            {synapse.kind} {synapse.from_id} {synapse.to_id}
          </li>
        ))}
      </ul>
      <ul data-sparks="">
        {fold.sparks.map((spark) => (
          <li
            key={spark.id}
            data-spark={spark.id}
            data-spark-agent={spark.agent_id}
            data-spark-bank={spark.bank_id}
            data-spark-memories={spark.memory_ids.join(" ")}
          >
            {spark.agent_id} {spark.memory_ids.join(", ")}
          </li>
        ))}
      </ul>
    </div>
  );
}

function NeuronRow({
  neuron,
  selected,
  onSelect,
}: {
  neuron: DaemonNeuron;
  selected: boolean;
  onSelect: (id: string) => void;
}) {
  const brightness = brightnessFromMillis(neuron.brightness_millis);
  return (
    <tr
      data-neuron={neuron.id}
      data-neuron-kind={neuron.kind}
      data-lesson-bank={neuron.lobe_id}
      data-brightness={brightness}
      data-brightness-millis={neuron.brightness_millis}
      data-measured={neuron.measured ? "yes" : "no"}
      data-dim={neuron.dim ? "yes" : "no"}
      data-retired={neuron.retired ? "yes" : "no"}
      data-selected={selected ? "yes" : "no"}
      tabIndex={0}
      onClick={() => onSelect(neuron.id)}
      onKeyDown={(event) => {
        if (event.key !== "Enter" && event.key !== " ") return;
        event.preventDefault();
        onSelect(neuron.id);
      }}
    >
      <td>{neuron.kind}</td>
      <td>{neuron.title}</td>
      <td>{neuron.lobe_id}</td>
      <td>
        <span className="brightness-meter" aria-hidden="true">
          <span style={{ width: `${brightness * 100}%` }} />
        </span>
        {brightness}
      </td>
      <td>{neuron.card_id ?? ""}</td>
    </tr>
  );
}

export function BrainFoldInspector({ load, selectedId }: { load: BrainLoad; selectedId: string | null }) {
  const neuron = load.fold?.neurons.find((item) => item.id === selectedId) ?? null;
  if (load.status === "error") return <p>The fold did not load. Nothing was invented.</p>;
  if (!neuron) return <p>Select a memory or a lesson.</p>;
  const label = load.fold ? foldSourceLabel(load.fold.source) : null;
  return (
    <>
      <p data-inspector-neuron={neuron.id}>{neuron.title}</p>
      <p data-inspector-kind={neuron.kind}>{neuron.kind}</p>
      <p data-inspector-brightness={brightnessFromMillis(neuron.brightness_millis)}>
        Brightness {brightnessFromMillis(neuron.brightness_millis)}
      </p>
      <p data-inspector-dim={neuron.dim ? "yes" : "no"}>{neuron.dim ? "Dim" : "Not dim"}</p>
      <p data-inspector-retired={neuron.retired ? "yes" : "no"}>{neuron.retired ? "Retired" : "Not retired"}</p>
      <p>{neuron.card_id ? `Card ${neuron.card_id}` : "No card"}</p>
      {label?.mock ? <p data-inspector-source="local_stub">MOCK local memory stub. This is not a memory service.</p> : null}
    </>
  );
}
