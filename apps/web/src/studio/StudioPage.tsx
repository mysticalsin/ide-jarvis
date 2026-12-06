import { useState } from "react";
import { nextIndex } from "../a11y/keys";
import { EVAL_FIXTURE, HARNESS_VERSIONS, harnessDiff } from "./fixture";

export function StudioPage({ search }: { search: string }) {
  const project = new URLSearchParams(search).get("project") || "jarvis";
  const [fromId, setFromId] = useState(HARNESS_VERSIONS[0]?.id ?? "");
  const [toId, setToId] = useState(HARNESS_VERSIONS[1]?.id ?? HARNESS_VERSIONS[0]?.id ?? "");
  const diff = harnessDiff(fromId, toId);

  return (
    <main id="main" tabIndex={-1} className="studio-page" data-studio="">
      <header className="topbar" data-topbar="">
        <h1>Harness Studio</h1>
        <p className="stream" data-project={project}>
          {project}
        </p>
      </header>
      <p className="mock-banner" data-mock="studio">
        MOCK fixture. Replay figures were not measured. Nothing here changes a harness.
      </p>
      <div className="studio-body">
        <div className="studio-tools">
          <VersionGroup label="From version" group="from" value={fromId} onChange={setFromId} />
          <VersionGroup label="To version" group="to" value={toId} onChange={setToId} />
        </div>
        <section className="studio-diff" aria-labelledby="harness-diff-heading">
          <h2 id="harness-diff-heading">Diff</h2>
          <pre data-harness-diff="">{diff}</pre>
        </section>
        <section className="studio-evals" aria-labelledby="eval-heading">
          <h2 id="eval-heading">Evaluation fixture</h2>
          <table>
            <caption>MOCK evaluation fixture. These results were not measured.</caption>
            <thead>
              <tr>
                <th scope="col">Case</th>
                <th scope="col">Production</th>
                <th scope="col">Candidate</th>
              </tr>
            </thead>
            <tbody>
              {EVAL_FIXTURE.map((row) => (
                <tr key={row.id} data-eval={row.id}>
                  <th scope="row">{row.name}</th>
                  <td>{row.production}</td>
                  <td>{row.candidate}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
        <section className="studio-actions" aria-labelledby="rollout-heading">
          <h2 id="rollout-heading">Rollout</h2>
          <p id="promote-reason">
            The spec default share is 50%. Promotion and rollback need a human approval on a real harness repo.
            This MOCK preview cannot apply either.
          </p>
          <button type="button" data-promote="" disabled aria-describedby="promote-reason">
            Promote
          </button>
          <button type="button" data-rollback="" disabled aria-describedby="promote-reason">
            Roll back
          </button>
        </section>
      </div>
    </main>
  );
}

function VersionGroup({
  label,
  group,
  value,
  onChange,
}: {
  label: string;
  group: string;
  value: string;
  onChange: (id: string) => void;
}) {
  function select(id: string) {
    onChange(id);
    window.requestAnimationFrame(() => {
      document.querySelector<HTMLElement>(`[data-version-group="${group}"] [data-version="${id}"]`)?.focus();
    });
  }

  return (
    <div role="radiogroup" aria-label={label} data-version-group={group} className="version-group">
      <span className="rail-label">{label}</span>
      {HARNESS_VERSIONS.map((version, index) => (
        <button
          key={version.id}
          type="button"
          role="radio"
          aria-checked={value === version.id}
          tabIndex={value === version.id ? 0 : -1}
          data-version={version.id}
          onClick={() => onChange(version.id)}
          onKeyDown={(event) => {
            const next = nextIndex(index, HARNESS_VERSIONS.length, event.key);
            if (next == null) return;
            event.preventDefault();
            const id = HARNESS_VERSIONS[next]?.id;
            if (id) select(id);
          }}
        >
          {version.label}
        </button>
      ))}
    </div>
  );
}
