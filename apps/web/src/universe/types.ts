/** Stage 2 prep types for the Universe and Brain projections. */

export interface StarRecord {
  id: string;
  repoId: string;
  folder: string;
  path: string;
  lines: number;
  /** Recent churn in the range 0..1. Values outside the range are clamped. */
  churn: number;
}

export type FilamentKind = "import" | "call";

/** A code-graph edge drawn as a filament between two file stars. */
export interface CodeGraphFilament {
  id: string;
  kind: FilamentKind;
  fromStarId: string;
  toStarId: string;
  symbol: string;
}

export interface RawFilamentEdge {
  fromStarId: string;
  toStarId: string;
  kind: string;
  symbol?: string;
}

export type CometAction = "read" | "write";

/** An activity record. A comet exists only when this record has an event id. */
export interface ActivityRecord {
  eventId: string;
  agentId: string;
  starId: string;
  action: CometAction;
}

export interface PlacedStar {
  id: string;
  repoId: string;
  folder: string;
  path: string;
  x: number;
  y: number;
  z: number;
  size: number;
  brightness: number;
}

export interface Comet {
  id: string;
  agentId: string;
  starId: string;
  eventId: string;
  action: CometAction;
  x: number;
  y: number;
  z: number;
}

export interface LayoutRequest {
  stars: StarRecord[];
  filaments: RawFilamentEdge[];
  activity: ActivityRecord[];
  reducedMotion: boolean;
}

export interface LayoutResult {
  stage: "stage-2-prep";
  stub: true;
  solver: "stub";
  animated: false;
  reducedMotion: boolean;
  stars: PlacedStar[];
  filaments: CodeGraphFilament[];
  comets: Comet[];
  droppedFilaments: number;
  droppedActivity: number;
}

export interface LayoutJob {
  id: number;
  request: LayoutRequest;
}

export interface LayoutReply {
  id: number;
  result: LayoutResult;
}

export type BankScope = "user" | "project" | "agent_role";

export interface MemoryBank {
  id: string;
  scope: BankScope;
  label: string;
}

export interface LessonRecord {
  id: string;
  bankId: string;
  title: string;
  /** Measured effect in -1..1. Brightness uses the absolute value. */
  measuredEffect: number;
  retiring: boolean;
}

export interface RecallRecord {
  id: string;
  agentId: string;
  lessonId: string;
  eventId: string;
}

export interface StarLessonLink {
  starId: string;
  lessonId: string;
}

export interface BrainFoldRequest {
  banks: MemoryBank[];
  lessons: LessonRecord[];
  recalls: RecallRecord[];
  links: StarLessonLink[];
  stars: PlacedStar[];
  reducedMotion: boolean;
}

export interface FoldedLobe {
  id: string;
  scope: BankScope;
  label: string;
  x: number;
  y: number;
  z: number;
}

export interface FoldedNeuron {
  id: string;
  lobeId: string;
  title: string;
  kind: "lesson";
  brightness: number;
  retiring: boolean;
  starIds: string[];
  x: number;
  y: number;
  z: number;
}

export interface Synapse {
  id: string;
  fromId: string;
  toId: string;
  kind: "recall" | "link";
  eventId: string | null;
}

export interface BrainFoldResult {
  stage: "stage-2-prep";
  stub: true;
  animated: false;
  durationMs: number;
  lobes: FoldedLobe[];
  neurons: FoldedNeuron[];
  synapses: Synapse[];
  unlinkedStarIds: string[];
}
