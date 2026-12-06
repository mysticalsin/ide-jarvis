import { MOTION_FOLD_MS } from "../theme/astrocortex.ts";
import type {
  BankScope,
  BrainFoldRequest,
  BrainFoldResult,
  FoldedLobe,
  FoldedNeuron,
  LessonRecord,
  MemoryBank,
  Synapse,
} from "./types.ts";

const SCOPE_RANK: Record<BankScope, number> = {
  user: 0,
  project: 1,
  agent_role: 2,
};

/** Spec duration for the fold. The prep stub never plays it. */
export function foldDurationMs(reducedMotion: boolean): number {
  return reducedMotion ? 0 : MOTION_FOLD_MS;
}

export function lessonBrightness(effect: number, retiring: boolean): number {
  const magnitude = Number.isFinite(effect) ? Math.min(1, Math.max(0, Math.abs(effect))) : 0;
  const value = retiring ? magnitude * 0.25 : magnitude;
  return Math.round(value * 1000) / 1000;
}

function bankOrder(a: MemoryBank, b: MemoryBank): number {
  return SCOPE_RANK[a.scope] - SCOPE_RANK[b.scope] || a.id.localeCompare(b.id);
}

/**
 * Regroups the same stars by memory bank and lesson.
 * Banks and lessons are caller-supplied. This prep does not call a memory service.
 */
export function foldBrain(request: BrainFoldRequest): BrainFoldResult {
  const banks = [...request.banks].sort(bankOrder);
  const bankIds = new Set(banks.map((bank) => bank.id));
  const starIds = new Set(request.stars.map((star) => star.id));
  const lobes: FoldedLobe[] = banks.map((bank) => ({
    id: bank.id,
    scope: bank.scope,
    label: bank.label,
    x: SCOPE_RANK[bank.scope] * 40,
    y: 0,
    z: 0,
  }));
  const lessons = request.lessons
    .filter((lesson) => bankIds.has(lesson.bankId))
    .sort((a, b) => a.bankId.localeCompare(b.bankId) || a.id.localeCompare(b.id));
  const perBank = new Map<string, number>();
  const neurons: FoldedNeuron[] = [];
  for (const lesson of lessons) {
    const lobe = lobes.find((item) => item.id === lesson.bankId);
    if (!lobe) continue;
    const index = perBank.get(lesson.bankId) ?? 0;
    perBank.set(lesson.bankId, index + 1);
    const linked = request.links
      .filter((link) => link.lessonId === lesson.id && starIds.has(link.starId))
      .map((link) => link.starId)
      .sort();
    neurons.push(neuron(lesson, lobe, index, linked));
  }
  const neuronIds = new Set(neurons.map((neuron) => neuron.id));
  const synapses: Synapse[] = [];
  for (const recall of request.recalls) {
    const eventId = recall.eventId.trim();
    if (!eventId || !neuronIds.has(recall.lessonId) || !recall.agentId.trim()) continue;
    synapses.push({
      id: `recall:${recall.id}`,
      fromId: recall.agentId,
      toId: recall.lessonId,
      kind: "recall",
      eventId,
    });
  }
  for (const link of request.links) {
    if (!neuronIds.has(link.lessonId) || !starIds.has(link.starId)) continue;
    synapses.push({
      id: `link:${link.starId}:${link.lessonId}`,
      fromId: link.starId,
      toId: link.lessonId,
      kind: "link",
      eventId: null,
    });
  }
  const linkedStars = new Set(neurons.flatMap((neuron) => neuron.starIds));
  const unlinkedStarIds = request.stars
    .map((star) => star.id)
    .filter((id) => !linkedStars.has(id))
    .sort();
  return {
    stage: "stage-2-prep",
    stub: true,
    animated: false,
    durationMs: foldDurationMs(request.reducedMotion),
    lobes,
    neurons,
    synapses,
    unlinkedStarIds,
  };
}

function neuron(lesson: LessonRecord, lobe: FoldedLobe, index: number, starIds: string[]): FoldedNeuron {
  return {
    id: lesson.id,
    lobeId: lobe.id,
    title: lesson.title,
    kind: "lesson",
    brightness: lessonBrightness(lesson.measuredEffect, lesson.retiring),
    retiring: lesson.retiring,
    starIds,
    x: lobe.x,
    y: 16 + index * 16,
    z: 0,
  };
}

/** The fold a later memory-service adapter can replace. */
export interface BrainFold {
  fold(request: BrainFoldRequest): BrainFoldResult;
}

export const stage2BrainFold: BrainFold = {
  fold(request) {
    return foldBrain(request);
  },
};
