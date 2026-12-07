/**
 * Shape of `GET /v1/orgs/{org}/projects/{project}/brain`.
 *
 * The daemon already folds stored banks, memories, lessons, and recalls.
 * This module only reads that JSON. It does not invent a lobe, a neuron,
 * a synapse, or a spark, and it does not talk to a memory service.
 */

export interface DaemonScope {
  type: string;
  user_id?: string;
  project_id?: string;
  role?: string;
}

export interface DaemonLobe {
  id: string;
  scope: DaemonScope;
}

export interface DaemonNeuron {
  id: string;
  lobe_id: string;
  kind: "memory" | "lesson";
  title: string;
  card_id: string | null;
  brightness_millis: number;
  measured: boolean;
  dim: boolean;
  retired: boolean;
}

export interface DaemonSynapse {
  from_id: string;
  to_id: string;
  kind: "event" | "source_run" | "bank";
}

export interface DaemonSpark {
  id: string;
  agent_id: string;
  bank_id: string;
  memory_ids: string[];
}

export interface DaemonFold {
  org_id: string;
  project_id: string;
  source: string;
  lobes: DaemonLobe[];
  neurons: DaemonNeuron[];
  synapses: DaemonSynapse[];
  sparks: DaemonSpark[];
}

export interface LiveFoldTarget {
  org: string;
  project: string;
}

const NEURON_KINDS = new Set(["memory", "lesson"]);
const SYNAPSE_KINDS = new Set(["event", "source_run", "bank"]);

/** Both ids are required. A missing org or project stays on the fixture prep. */
export function liveFoldTarget(search: string): LiveFoldTarget | null {
  const raw = search.startsWith("?") ? search.slice(1) : search;
  const params = new URLSearchParams(raw);
  const org = params.get("org")?.trim() ?? "";
  const project = params.get("project")?.trim() ?? "";
  if (!org || !project) return null;
  return { org, project };
}

/** Thousandths from the daemon, shown as 0..1. Out-of-range values clamp. */
export function brightnessFromMillis(millis: number): number {
  if (!Number.isFinite(millis) || millis <= 0) return 0;
  const clamped = Math.min(1000, millis);
  return Math.round(clamped) / 1000;
}

export function lobeLabel(scope: DaemonScope): string {
  if (scope.type === "user" && scope.user_id) return `User ${scope.user_id}`;
  if (scope.type === "project" && scope.project_id) return `Project ${scope.project_id}`;
  if (scope.type === "agent_role" && scope.role) return `Role ${scope.role}`;
  return scope.type || "bank";
}

/**
 * The local file is a stub. The label says MOCK.
 * Any other source is shown by its name and is not called a memory service.
 */
export function foldSourceLabel(source: string): { mock: boolean; text: string } {
  if (source === "local_stub") {
    return { mock: true, text: "MOCK local memory stub" };
  }
  return { mock: false, text: source };
}

export function parseDaemonFold(value: unknown): DaemonFold | null {
  if (!isRecord(value)) return null;
  if (typeof value.org_id !== "string" || typeof value.project_id !== "string" || typeof value.source !== "string") {
    return null;
  }
  const lobes = parseLobes(value.lobes);
  const neurons = parseNeurons(value.neurons);
  const synapses = parseSynapses(value.synapses);
  const sparks = parseSparks(value.sparks);
  if (!lobes || !neurons || !synapses || !sparks) return null;
  return {
    org_id: value.org_id,
    project_id: value.project_id,
    source: value.source,
    lobes,
    neurons,
    synapses,
    sparks,
  };
}

function parseLobes(value: unknown): DaemonLobe[] | null {
  if (!Array.isArray(value)) return null;
  const lobes: DaemonLobe[] = [];
  for (const item of value) {
    if (!isRecord(item) || typeof item.id !== "string" || !isRecord(item.scope) || typeof item.scope.type !== "string") {
      return null;
    }
    lobes.push({
      id: item.id,
      scope: {
        type: item.scope.type,
        user_id: optionalString(item.scope.user_id),
        project_id: optionalString(item.scope.project_id),
        role: optionalString(item.scope.role),
      },
    });
  }
  return lobes;
}

function parseNeurons(value: unknown): DaemonNeuron[] | null {
  if (!Array.isArray(value)) return null;
  const neurons: DaemonNeuron[] = [];
  for (const item of value) {
    if (!isRecord(item)) return null;
    const kind = item.kind;
    if (typeof item.id !== "string" || typeof item.lobe_id !== "string" || typeof item.title !== "string") return null;
    if (typeof kind !== "string" || !NEURON_KINDS.has(kind)) return null;
    if (typeof item.brightness_millis !== "number" || !Number.isFinite(item.brightness_millis)) return null;
    if (typeof item.measured !== "boolean" || typeof item.dim !== "boolean" || typeof item.retired !== "boolean") {
      return null;
    }
    if (item.card_id !== null && typeof item.card_id !== "string") return null;
    neurons.push({
      id: item.id,
      lobe_id: item.lobe_id,
      kind: kind as DaemonNeuron["kind"],
      title: item.title,
      card_id: item.card_id,
      brightness_millis: item.brightness_millis,
      measured: item.measured,
      dim: item.dim,
      retired: item.retired,
    });
  }
  return neurons;
}

function parseSynapses(value: unknown): DaemonSynapse[] | null {
  if (!Array.isArray(value)) return null;
  const synapses: DaemonSynapse[] = [];
  for (const item of value) {
    if (!isRecord(item)) return null;
    const kind = item.kind;
    if (typeof item.from_id !== "string" || typeof item.to_id !== "string") return null;
    if (typeof kind !== "string" || !SYNAPSE_KINDS.has(kind)) return null;
    synapses.push({ from_id: item.from_id, to_id: item.to_id, kind: kind as DaemonSynapse["kind"] });
  }
  return synapses;
}

function parseSparks(value: unknown): DaemonSpark[] | null {
  if (!Array.isArray(value)) return null;
  const sparks: DaemonSpark[] = [];
  for (const item of value) {
    if (!isRecord(item)) return null;
    if (typeof item.id !== "string" || typeof item.agent_id !== "string" || typeof item.bank_id !== "string") {
      return null;
    }
    if (!Array.isArray(item.memory_ids) || item.memory_ids.some((id) => typeof id !== "string")) return null;
    sparks.push({
      id: item.id,
      agent_id: item.agent_id,
      bank_id: item.bank_id,
      memory_ids: item.memory_ids.filter((id): id is string => typeof id === "string"),
    });
  }
  return sparks;
}

function optionalString(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
