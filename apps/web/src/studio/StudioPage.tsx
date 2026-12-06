import { CANONICAL_FIXTURE, UNLABELED_SAMPLE } from "./fixture.ts";
import { presentStudioDocument, type MetricRow } from "./metrics.ts";

function MetricTable({
  source,
  caption,
  rows,
}: {
  source: string;
  caption: string;
  rows: MetricRow[];
}) {
  return (
    <table className="studio-metrics" data-live-metrics={source}>
      <caption>{caption}</caption>
      <thead>
        <tr>
          <th>Metric</th>
          <th>Current</th>
          <th>Candidate</th>
          <th>Delta</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row.id} data-live-metric={row.id} data-label={row.label}>
            <td data-metric-part="name">{row.name}</td>
            <td data-metric-part="current">{row.current}</td>
            <td data-metric-part="candidate">{row.candidate}</td>
            <td data-metric-part="delta">{row.delta}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export function StudioPage() {
  const fixture = presentStudioDocument(CANONICAL_FIXTURE);
  const supplied = presentStudioDocument(UNLABELED_SAMPLE);

  return (
    <main className="studio-page" data-studio="live-metrics" data-label="MOCK" data-measured="false">
      <header className="studio-banner">
        <h1>Harness Studio</h1>
        <p data-banner="stub">{fixture.banner}</p>
      </header>
      <MetricTable source="fixture" caption={fixture.caption} rows={fixture.rows} />
      <section aria-label="Supplied readings" data-supplied-readings="">
        <p data-banner="supplied">{supplied.note}</p>
        <MetricTable source="supplied" caption={supplied.caption} rows={supplied.rows} />
      </section>
      <ul className="studio-lines" data-metric-lines="">
        {fixture.rows.map((row) => (
          <li key={row.id} data-metric-line={row.id}>
            {row.line}
          </li>
        ))}
      </ul>
    </main>
  );
}
