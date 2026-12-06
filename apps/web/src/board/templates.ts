/**
 * Common factory ticket shapes.
 *
 * The five card machines in `factory/machines.json` (ROADMAP, EXECUTION,
 * AUTOPILOT, SHIP, PROPOSAL). Other machines are sessions, memory, or
 * infrastructure and are not card templates. Initial states and lanes match
 * `jarvis-board::factory::lane_for` for each machine's initial state.
 *
 * Choosing one does not write an RM ticket. The picker says MOCK.
 */

export interface CardTemplate {
  machine: string;
  title: string;
  summary: string;
  /** Initial state declared by the factory machine. */
  initial: string;
  /** Board lane for that initial state. */
  lane: string;
  laneLabel: string;
}

export const CARD_TEMPLATES: readonly CardTemplate[] = [
  {
    machine: "ROADMAP",
    title: "Roadmap ticket",
    summary: "An RM ticket the factory grooms from wanted.",
    initial: "wanted",
    lane: "ideas",
    laneLabel: "Ideas",
  },
  {
    machine: "EXECUTION",
    title: "Execution run",
    summary: "Research, plan, execute, then QA.",
    initial: "research",
    lane: "working",
    laneLabel: "Working",
  },
  {
    machine: "AUTOPILOT",
    title: "Autopilot ticket",
    summary: "A picked ticket the nightly autopilot drives.",
    initial: "picked",
    lane: "ready",
    laneLabel: "Ready",
  },
  {
    machine: "SHIP",
    title: "Ship ticket",
    summary: "Merge, deploy, then live.",
    initial: "merge",
    lane: "ready_to_merge",
    laneLabel: "Ready to merge",
  },
  {
    machine: "PROPOSAL",
    title: "Proposal",
    summary: "A decision waiting on approval.",
    initial: "pending",
    lane: "needs_you",
    laneLabel: "Needs you",
  },
];

const MACHINES = new Set(CARD_TEMPLATES.map((template) => template.machine));

export function isCardTemplate(machine: string): boolean {
  return MACHINES.has(machine);
}

export function cardTemplate(machine: string): CardTemplate | null {
  return CARD_TEMPLATES.find((template) => template.machine === machine) ?? null;
}
