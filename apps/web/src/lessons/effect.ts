/** Before/after effect arithmetic. The result is a stub, labeled MOCK. */

export interface LessonScope {
  project?: string | null;
  repo?: string | null;
  language?: string | null;
  path?: string | null;
}

export interface LessonRecord {
  id: string;
  source_run: string;
  scope: LessonScope;
  root_cause: string;
  evidence: string;
  corrective_action: string;
  status: string;
  confidence_millis: number;
  version: number;
  date: string;
  observations: number;
  failures_in_prompt: number;
}

export type LessonLogKind =
  | { type: "recorded"; lesson: LessonRecord }
  | {
      type: "baseline";
      failure_happened: boolean;
      before_observations: number;
      before_failures: number;
    }
  | {
      type: "in_prompt";
      failure_happened: boolean;
      observations: number;
      failures_in_prompt: number;
      status: string;
      version: number;
    };

export interface LessonLogEntry {
  seq: number;
  org_id: string;
  project_id: string;
  lesson_id: string;
  ts_ms: number;
  kind: LessonLogKind;
}

export interface EffectStub {
  lesson_id: string;
  before_observations: number;
  before_failures: number;
  after_observations: number;
  after_failures: number;
  before_failure_millis: number | null;
  after_failure_millis: number | null;
  delta_millis: number | null;
  stub: true;
  label: "MOCK";
}

export function effectStub(
  lessonId: string,
  beforeObservations: number,
  beforeFailures: number,
  afterObservations: number,
  afterFailures: number,
): EffectStub {
  const before = failureRate(beforeFailures, beforeObservations);
  const after = failureRate(afterFailures, afterObservations);
  return {
    lesson_id: lessonId,
    before_observations: beforeObservations,
    before_failures: beforeFailures,
    after_observations: afterObservations,
    after_failures: afterFailures,
    before_failure_millis: before,
    after_failure_millis: after,
    delta_millis: before != null && after != null ? before - after : null,
    stub: true,
    label: "MOCK",
  };
}

export function logLine(entry: LessonLogEntry): string {
  const kind = entry.kind;
  if (kind.type === "recorded") {
    return `recorded ${kind.lesson.id} ${kind.lesson.root_cause}`;
  }
  if (kind.type === "baseline") {
    const happened = kind.failure_happened ? "yes" : "no";
    return `baseline failure ${happened} ${kind.before_failures}/${kind.before_observations}`;
  }
  const happened = kind.failure_happened ? "yes" : "no";
  return `in prompt failure ${happened} ${kind.status}`;
}

function failureRate(failures: number, observations: number): number | null {
  if (!Number.isInteger(observations) || observations <= 0) return null;
  if (!Number.isInteger(failures) || failures < 0 || failures > observations) return null;
  return Math.floor((failures * 1000) / observations);
}
