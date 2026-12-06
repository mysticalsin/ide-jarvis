import type { BrainFoldRequest, LayoutRequest, PlacedStar } from "./types.ts";

/** MOCK data for the prep screen. It is not a live project, agent, or memory bank. */
export const STUB_FIXTURE = {
  label: "MOCK",
  stars: [
    {
      id: "file-board",
      repoId: "ide-jarvis",
      folder: "crates",
      path: "crates/jarvis-board/src/lib.rs",
      lines: 800,
      churn: 0.9,
    },
    {
      id: "file-events",
      repoId: "ide-jarvis",
      folder: "crates",
      path: "crates/jarvis-events/src/lib.rs",
      lines: 280,
      churn: 0.2,
    },
    {
      id: "file-app",
      repoId: "ide-jarvis",
      folder: "apps",
      path: "apps/web/src/App.tsx",
      lines: 60,
      churn: 1.4,
    },
  ],
  filamentEdges: [
    {
      fromStarId: "file-events",
      toStarId: "file-board",
      kind: "call",
      symbol: "apply",
    },
    {
      fromStarId: "file-events",
      toStarId: "file-app",
      kind: "owns",
      symbol: "nope",
    },
  ],
  activity: [
    { eventId: "evt-1", agentId: "agent-1", starId: "file-board", action: "write" as const },
    { eventId: "", agentId: "agent-1", starId: "file-events", action: "read" as const },
  ],
  banks: [
    { id: "bank-project", scope: "project" as const, label: "Project" },
    { id: "bank-user", scope: "user" as const, label: "User" },
  ],
  lessons: [
    {
      id: "lesson-log",
      bankId: "bank-project",
      title: "Keep the event log append-only",
      measuredEffect: 0.8,
      retiring: false,
    },
    {
      id: "lesson-old",
      bankId: "bank-user",
      title: "Retiring note",
      measuredEffect: 0.4,
      retiring: true,
    },
    {
      id: "lesson-missing-bank",
      bankId: "bank-missing",
      title: "Dropped lesson",
      measuredEffect: 1,
      retiring: false,
    },
  ],
  recalls: [
    { id: "recall-1", agentId: "agent-1", lessonId: "lesson-log", eventId: "evt-recall-1" },
    { id: "recall-blank", agentId: "agent-1", lessonId: "lesson-log", eventId: "" },
  ],
  links: [
    { starId: "file-events", lessonId: "lesson-log" },
    { starId: "file-missing", lessonId: "lesson-log" },
  ],
};

export function stubLayoutRequest(reducedMotion: boolean): LayoutRequest {
  return {
    stars: STUB_FIXTURE.stars,
    filaments: STUB_FIXTURE.filamentEdges,
    activity: STUB_FIXTURE.activity,
    reducedMotion,
  };
}

export function stubFoldRequest(stars: PlacedStar[], reducedMotion: boolean): BrainFoldRequest {
  return {
    banks: STUB_FIXTURE.banks,
    lessons: STUB_FIXTURE.lessons,
    recalls: STUB_FIXTURE.recalls,
    links: STUB_FIXTURE.links,
    stars,
    reducedMotion,
  };
}
