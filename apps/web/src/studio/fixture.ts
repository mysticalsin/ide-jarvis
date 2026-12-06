export interface HarnessVersion {
  id: string;
  label: string;
  instructions: string;
}

/** Fixture versions. The studio does not read a harness repo. */
export const HARNESS_VERSIONS: HarnessVersion[] = [
  {
    id: "1.0.0",
    label: "1.0.0 production",
    instructions: "Stop after the gate fails twice.\nAsk before a merge.",
  },
  {
    id: "1.1.0-rc",
    label: "1.1.0-rc candidate",
    instructions: "Stop after the gate fails twice.\nAsk before a merge.\nReplay the frozen set before a rollout.",
  },
];

export interface EvalFixtureRow {
  id: string;
  name: string;
  production: string;
  candidate: string;
}

/** No pass rate is recorded here. The cells say the figure was not measured. */
export const EVAL_FIXTURE: EvalFixtureRow[] = [
  {
    id: "gate-fail",
    name: "Gate failure stays in Working",
    production: "not measured",
    candidate: "not measured",
  },
  {
    id: "family-review",
    name: "Same-family review is rejected",
    production: "not measured",
    candidate: "not measured",
  },
];

export function harnessDiff(fromId: string, toId: string): string {
  const from = HARNESS_VERSIONS.find((version) => version.id === fromId);
  const to = HARNESS_VERSIONS.find((version) => version.id === toId);
  if (!from || !to) return "";
  if (from.id === to.id) return "Versions match. No fixture lines differ.";
  const left = from.instructions.split("\n");
  const right = to.instructions.split("\n");
  const lines = [`--- ${from.id}`, `+++ ${to.id}`];
  const count = Math.max(left.length, right.length);
  for (let index = 0; index < count; index += 1) {
    if (left[index] === right[index]) {
      lines.push(` ${left[index] ?? ""}`);
      continue;
    }
    if (left[index] != null) lines.push(`-${left[index]}`);
    if (right[index] != null) lines.push(`+${right[index]}`);
  }
  return lines.join("\n");
}
