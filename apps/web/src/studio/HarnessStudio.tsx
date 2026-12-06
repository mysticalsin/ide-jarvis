import { useEffect, useState } from "react";
import { EmptyState } from "../empty/EmptyState";

interface LoopBudgets {
  max_iterations: number;
  max_tokens: number;
}

interface HarnessFile {
  id: string;
  version: string;
  instructions: string;
  model_routing: string;
  context_policy: string;
  memory_policy: string;
  skills: string[];
  tools: string[];
  permissions: string[];
  loop_budgets: LoopBudgets;
  stop_conditions: string[];
}

interface VersionRecord {
  path: string;
  file: HarnessFile;
}

interface EvalCase {
  id: string;
  title: string;
  mandatory: boolean;
  input: string;
}

interface ReplayReport {
  candidate: string;
  baseline: string;
  candidate_passed: number;
  baseline_passed: number;
  case_count: number;
  candidate_cost: number;
  baseline_cost: number;
  candidate_tokens: number;
  baseline_tokens: number;
  candidate_duration_ms: number;
  baseline_duration_ms: number;
  model_calls: number;
  source: string;
  passed: boolean;
}

interface RolloutView {
  candidate: string;
  baseline: string;
  share_percent: number;
  live_fleet_metrics: string;
  live_agents_connected: boolean;
}

interface Approval {
  action: string;
  version: string;
  by: string;
  evidence: string;
  deployed_to_live_agents: boolean;
  effect: string;
}

interface Snapshot {
  production: string | null;
  versions: VersionRecord[];
  eval_set: { frozen: boolean; agents_can_edit: boolean; cases: EvalCase[] };
  offers: { id: string }[];
  replay: ReplayReport | null;
  rollout: RolloutView | null;
  approvals: Approval[];
  mock_live_fleet_metrics: string;
  mock_promotion_deploy: string;
  promotion_effect: string;
  deployed_to_live_agents: boolean;
}

interface FieldChange {
  field: string;
  before: string;
  after: string;
}

interface DiffReport {
  from: string;
  to: string;
  changes: FieldChange[];
}

function query(search: string): { project: string; from: string | null; to: string | null } {
  const params = new URLSearchParams(search);
  const from = params.get("from");
  const to = params.get("to");
  return {
    project: params.get("project") || "jarvis",
    from: from === "" ? null : from,
    to: to === "" ? null : to,
  };
}

function pair(
  snapshot: Snapshot,
  from: string | null,
  to: string | null,
): { from: string; to: string } | null {
  if (from && to) return { from, to };
  const versions = snapshot.versions.map((item) => item.file.version);
  if (versions.length < 2) return null;
  const production = snapshot.production ?? versions[0];
  const other = [...versions].reverse().find((version) => version !== production);
  if (!other) return null;
  return { from: production, to: other };
}

function list(values: string[]): string {
  return values.length === 0 ? "none" : values.join(", ");
}

function VersionDetail({ file }: { file: HarnessFile }) {
  return (
    <dl className="studio-def" data-harness-version={file.version}>
      <dt>Instructions</dt>
      <dd>{file.instructions}</dd>
      <dt>Model routing</dt>
      <dd>{file.model_routing}</dd>
      <dt>Context policy</dt>
      <dd>{file.context_policy}</dd>
      <dt>Memory policy</dt>
      <dd>{file.memory_policy}</dd>
      <dt>Skills</dt>
      <dd>{list(file.skills)}</dd>
      <dt>Tools</dt>
      <dd>{list(file.tools)}</dd>
      <dt>Permissions</dt>
      <dd>{list(file.permissions)}</dd>
      <dt>Loop budgets</dt>
      <dd>
        {file.loop_budgets.max_iterations} iterations, {file.loop_budgets.max_tokens} tokens
      </dd>
      <dt>Stop conditions</dt>
      <dd>{list(file.stop_conditions)}</dd>
    </dl>
  );
}

export function HarnessStudio({ search }: { search: string }) {
  const { project, from, to } = query(search);
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [diff, setDiff] = useState<DiffReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/harness`);
        if (!response.ok) throw new Error(await response.text());
        const body = (await response.json()) as Snapshot;
        if (cancelled) return;
        setSnapshot(body);
        const ends = pair(body, from, to);
        if (!ends) return;
        const diffResponse = await fetch(
          `/v1/projects/${encodeURIComponent(project)}/harness/diff?from=${encodeURIComponent(ends.from)}&to=${encodeURIComponent(ends.to)}`,
        );
        if (!diffResponse.ok) throw new Error(await diffResponse.text());
        const report = (await diffResponse.json()) as DiffReport;
        if (!cancelled) setDiff(report);
      } catch (err) {
        if (!cancelled) setError(err instanceof Error ? err.message : "harness studio unavailable");
      } finally {
        if (!cancelled) setReady(true);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [project, from, to]);

  if (!ready || !snapshot) {
    return (
      <main className="studio-page" data-surface="harness-studio" data-ready={ready ? "yes" : "no"}>
        <h1>Harness Studio</h1>
        <p data-error={error ? "yes" : "no"}>{error ?? "Loading harness studio…"}</p>
      </main>
    );
  }

  const detail = snapshot.versions.find((item) => item.file.version === diff?.to) ?? snapshot.versions.at(-1);
  const emptyLog =
    snapshot.versions.length === 0 &&
    !snapshot.eval_set.frozen &&
    snapshot.eval_set.cases.length === 0 &&
    snapshot.replay == null &&
    snapshot.rollout == null;
  const status = emptyLog ? "empty harness log" : "connected";

  return (
    <main className="studio-page" data-surface="harness-studio" data-ready="yes">
      <header className="board-bar">
        <h1>Harness Studio</h1>
        <p className="muted">Project {project}. Projection of the harness log.</p>
        <p className="status-pill" data-studio-status={status}>
          {status}
        </p>
      </header>
      {error ? <p data-error="yes">{error}</p> : null}
      <p data-production>{snapshot.production ?? "none"}</p>
      <section>
        <h2>Versions</h2>
        {snapshot.versions.length === 0 ? (
          <EmptyState
            surface="versions"
            title="No harness versions"
            detail="The harness log has no version records."
          />
        ) : (
          <>
            <ul>
              {snapshot.versions.map((item) => (
                <li key={item.file.version} data-version={item.file.version}>
                  {item.path}
                  {snapshot.production === item.file.version ? " production" : ""}
                </li>
              ))}
            </ul>
            {detail ? <VersionDetail file={detail.file} /> : null}
          </>
        )}
      </section>
      <section>
        <h2>
          Diff {diff ? `${diff.from} to ${diff.to}` : ""}
        </h2>
        {diff && diff.changes.length > 0 ? (
          <table className="diff">
            <thead>
              <tr>
                <th>Field</th>
                <th>Before</th>
                <th>After</th>
              </tr>
            </thead>
            <tbody>
              {diff.changes.map((change) => (
                <tr key={change.field} data-diff-field={change.field}>
                  <th>{change.field}</th>
                  <td data-diff-before>{change.before}</td>
                  <td data-diff-after>{change.after}</td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <p>No differences.</p>
        )}
      </section>
      <section>
        <h2>Frozen evaluation set</h2>
        {snapshot.eval_set.frozen || snapshot.eval_set.cases.length > 0 ? (
          <>
            <p data-agents-can-edit={snapshot.eval_set.agents_can_edit ? "yes" : "no"}>
              {snapshot.eval_set.frozen
                ? "Frozen evaluation set. Agents cannot edit."
                : "No frozen evaluation set."}
            </p>
            <ul>
              {snapshot.eval_set.cases.map((item) => (
                <li key={item.id} data-eval-case={item.id}>
                  {item.title}
                  {item.mandatory ? " mandatory" : ""}: {item.input}
                </li>
              ))}
            </ul>
          </>
        ) : (
          <EmptyState
            surface="evals"
            title="No evaluation set"
            detail="The harness log has no frozen evaluation set."
          />
        )}
        <p data-regression-offers>{snapshot.offers.length}</p>
      </section>
      <section>
        <h2>Recorded replay</h2>
        {snapshot.replay ? (
          <div data-replay>
            <p data-replay-model-calls>{snapshot.replay.model_calls}</p>
            <p data-replay-source>{snapshot.replay.source}</p>
            <p>
              Pass {snapshot.replay.baseline_passed}/{snapshot.replay.case_count} to{" "}
              {snapshot.replay.candidate_passed}/{snapshot.replay.case_count}. Cost{" "}
              {snapshot.replay.baseline_cost} to {snapshot.replay.candidate_cost}. Tokens{" "}
              {snapshot.replay.baseline_tokens} to {snapshot.replay.candidate_tokens}. Duration{" "}
              {snapshot.replay.baseline_duration_ms} to {snapshot.replay.candidate_duration_ms} ms.
              Candidate {snapshot.replay.candidate} against {snapshot.replay.baseline}{" "}
              {snapshot.replay.passed ? "passed" : "did not pass"}.
            </p>
          </div>
        ) : (
          <EmptyState surface="replay" title="No replay" detail="The harness log has no replay." />
        )}
      </section>
      <section>
        <h2>Gray rollout</h2>
        {snapshot.rollout ? (
          <>
            <p data-rollout-share>{snapshot.rollout.share_percent}</p>
            <p>
              {snapshot.rollout.share_percent}% of new cards use {snapshot.rollout.candidate}. The rest
              stay on {snapshot.rollout.baseline}.
            </p>
          </>
        ) : (
          <EmptyState surface="rollout" title="No rollout" detail="The harness log has no rollout." />
        )}
        <p>
          <strong data-mock="live-fleet">{snapshot.mock_live_fleet_metrics}</strong> No live fleet is
          connected, so live pass rate, cost, tokens, and duration are not shown.
          {snapshot.rollout && !snapshot.rollout.live_agents_connected ? " Live agents connected: no." : ""}
        </p>
      </section>
      <section>
        <h2>Promotion</h2>
        <p>
          <strong data-mock="promotion-deploy">{snapshot.mock_promotion_deploy}</strong> Promotion
          deploy is a stub. A human approval with evidence updates the recorded production pointer
          only.
        </p>
        <p data-promotion-effect>{snapshot.promotion_effect}</p>
        <p data-deployed-to-live-agents>{snapshot.deployed_to_live_agents ? "true" : "false"}</p>
        <ul>
          {snapshot.approvals.map((approval, index) => (
            <li key={`${approval.action}-${approval.version}-${index}`} data-approval={approval.version}>
              {approval.action} {approval.version} by {approval.by}: {approval.evidence} (
              {approval.effect}, deployed {approval.deployed_to_live_agents ? "true" : "false"})
            </li>
          ))}
        </ul>
      </section>
    </main>
  );
}
