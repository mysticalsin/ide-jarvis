import type { LessonLogEntry, LessonRecord } from "./effect.ts";

/** MOCK records for the studio fixture. They are not a stored lesson or a live run. */
export const mockLesson: LessonRecord = {
  id: "import-gap",
  source_run: "run-1",
  scope: {
    project: "jarvis",
    repo: "ide-jarvis",
    language: "rust",
    path: "crates/jarvisd/src/lib.rs",
  },
  root_cause: "missing import",
  evidence: "rustc error on the build",
  corrective_action: "add the import before the call",
  status: "active",
  confidence_millis: 700,
  version: 1,
  date: "2026-12-06",
  observations: 5,
  failures_in_prompt: 1,
};

const recorded: LessonRecord = { ...mockLesson, observations: 0, failures_in_prompt: 0 };

export const mockLog: LessonLogEntry[] = [
  {
    seq: 1,
    org_id: "local",
    project_id: "jarvis",
    lesson_id: mockLesson.id,
    ts_ms: 1,
    kind: { type: "recorded", lesson: recorded },
  },
  {
    seq: 2,
    org_id: "local",
    project_id: "jarvis",
    lesson_id: mockLesson.id,
    ts_ms: 2,
    kind: {
      type: "baseline",
      failure_happened: true,
      before_observations: 1,
      before_failures: 1,
    },
  },
  {
    seq: 3,
    org_id: "local",
    project_id: "jarvis",
    lesson_id: mockLesson.id,
    ts_ms: 3,
    kind: {
      type: "in_prompt",
      failure_happened: false,
      observations: 1,
      failures_in_prompt: 0,
      status: "active",
      version: 1,
    },
  },
];

export const mockCounts = {
  beforeObservations: 5,
  beforeFailures: 4,
  afterObservations: 5,
  afterFailures: 1,
};
