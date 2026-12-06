/** Fold of the overlap log.
 *
 * The same text produces the same picture. This module does not read a graph,
 * start an agent, or write an event. A caller graph or a conflict handoff is
 * shown only when the event itself is labeled MOCK.
 */

import type {
  AssignedConflict,
  CardOverlap,
  CardState,
  CodeEvent,
  CodeKind,
  Hold,
  OverlapPeer,
  OverlapProjection,
  ProjectRejection,
} from "./types.ts";

export interface ProjectedLog {
  events: CodeEvent[];
  projection: OverlapProjection;
  lines: string[];
}

export type ProjectResult = { ok: false; error: string } | ({ ok: true } & ProjectedLog);

export function projectCodeLog(jsonl: string): ProjectResult {
  const parsed = parseCodeLog(jsonl);
  if (!parsed.ok) return parsed;
  const projection = replay(parsed.events);
  return { ok: true, events: parsed.events, projection, lines: mockLines(projection) };
}

export function cardOverlap(card: CardState): CardOverlap {
  if (card.threshold_per_ten_thousand === null) return "not_recorded";
  const threshold = card.threshold_per_ten_thousand;
  return card.overlaps.some((peer) => peer.overlap_per_ten_thousand > threshold) ? "warning" : "clear";
}

export function peerOverlap(card: CardState, peer: OverlapPeer): "warning" | "clear" {
  const threshold = card.threshold_per_ten_thousand ?? 0;
  return peer.overlap_per_ten_thousand > threshold ? "warning" : "clear";
}

export function rejectionText(reason: ProjectRejection): string {
  switch (reason.type) {
    case "already_recorded":
      return "already recorded";
    case "empty_claim":
      return "empty claim";
    case "claim_held":
      return `claim held ${reason.path} by ${reason.holder}`;
    case "release_without_claim":
      return `release without claim ${reason.path}`;
    case "wait_without_holder":
      return `wait without holder ${reason.holder}`;
    case "unknown_card":
      return "unknown card";
    case "mock_label_required":
      return "MOCK label required";
    case "return_lane":
      return "return lane";
    case "conflict_owner_mismatch":
      return `conflict owner mismatch ${reason.path}`;
  }
}

export function cardPathText(card: CardState): string {
  return [
    card.id,
    card.spec_ref ?? "",
    ...card.touched,
    ...card.expanded,
    ...card.hold.paths,
    ...card.hold.modules,
    ...card.waiting_holders,
    ...card.waiting_paths,
    ...card.waiting_modules,
    ...card.sequenced_after,
    ...card.sequenced_paths,
    ...card.sequenced_modules,
    ...card.overlaps.flatMap((peer) => [peer.card_id, ...peer.shared_paths]),
    ...card.conflicts.map((conflict) => conflict.path),
  ]
    .join(" ")
    .toLowerCase();
}

export function coversPath(hold: Hold, path: string): boolean {
  return hold.paths.includes(path) || hold.modules.some((module) => underModule(path, module));
}

function parseCodeLog(jsonl: string): { ok: true; events: CodeEvent[] } | { ok: false; error: string } {
  const events: CodeEvent[] = [];
  const seen = new Set<string>();
  const lastSeq = new Map<string, number>();
  const lines = jsonl.split(/\n/);
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index] ?? "";
    if (line.trim() === "") continue;
    const where = `line ${index + 1}`;
    let value: unknown;
    try {
      value = JSON.parse(line);
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      return { ok: false, error: `${where}: ${message}` };
    }
    const event = readEvent(value);
    if (!event.ok) return { ok: false, error: `${where}: ${event.error}` };
    if (event.event.id === "") return { ok: false, error: `${where}: event id is empty` };
    if (seen.has(event.event.id)) {
      return { ok: false, error: `${where}: duplicate event id ${event.event.id}` };
    }
    const last = lastSeq.get(event.event.card_id) ?? 0;
    if (event.event.seq === 0 || event.event.seq <= last) {
      return {
        ok: false,
        error: `${where}: out of order event for card_id ${event.event.card_id} seq ${event.event.seq} last ${last}`,
      };
    }
    seen.add(event.event.id);
    lastSeq.set(event.event.card_id, event.event.seq);
    events.push(event.event);
  }
  return { ok: true, events };
}

function replay(events: CodeEvent[]): OverlapProjection {
  const projection: OverlapProjection = { cards: [], sequence_order: [], rejected: [] };
  for (const event of events) apply(projection, event);
  projection.cards.sort((left, right) => cmp(left.id, right.id));
  return projection;
}

function apply(projection: OverlapProjection, event: CodeEvent): void {
  const kind = event.kind;
  switch (kind.type) {
    case "spec_touched_paths_recorded": {
      const existing = findCard(projection, event.card_id);
      if (existing && existing.touched.length > 0) {
        reject(projection, event, { type: "already_recorded" });
        return;
      }
      const card = cardMut(projection, event.card_id);
      card.spec_ref = kind.spec_ref;
      card.touched = toSet(kind.paths);
      return;
    }
    case "overlap_predicted": {
      if (kind.graph_label !== "MOCK") {
        reject(projection, event, { type: "mock_label_required" });
        return;
      }
      const existing = findCard(projection, event.card_id);
      if (!existing || existing.touched.length === 0) {
        reject(projection, event, { type: "unknown_card" });
        return;
      }
      const card = cardMut(projection, event.card_id);
      card.graph_label = kind.graph_label;
      card.expanded = toSet(kind.expanded_paths);
      card.overlaps = kind.overlaps.map((peer) => ({ ...peer, shared_paths: [...peer.shared_paths] }));
      card.threshold_per_ten_thousand = kind.threshold_per_ten_thousand;
      card.warned = kind.warned;
      return;
    }
    case "files_claimed": {
      const paths = toSet(kind.paths);
      const modules = toSet(kind.modules);
      if (paths.length === 0 && modules.length === 0) {
        reject(projection, event, { type: "empty_claim" });
        return;
      }
      const held = firstHoldConflict(projection, event.card_id, paths, modules);
      if (held) {
        reject(projection, event, { type: "claim_held", path: held.path, holder: held.holder });
        return;
      }
      const card = cardMut(projection, event.card_id);
      card.waiting_paths = card.waiting_paths.filter((path) => !paths.includes(path));
      card.sequenced_paths = card.sequenced_paths.filter((path) => !paths.includes(path));
      card.waiting_modules = card.waiting_modules.filter((module) => !modules.includes(module));
      card.sequenced_modules = card.sequenced_modules.filter((module) => !modules.includes(module));
      if (card.waiting_paths.length === 0 && card.waiting_modules.length === 0) card.waiting_holders = [];
      if (card.sequenced_paths.length === 0 && card.sequenced_modules.length === 0) card.sequenced_after = [];
      card.hold = {
        paths: toSet([...card.hold.paths, ...paths]),
        modules: toSet([...card.hold.modules, ...modules]),
      };
      return;
    }
    case "claim_waiting": {
      if (!holdersCover(projection, kind.holders, kind.paths, kind.modules)) {
        reject(projection, event, { type: "wait_without_holder", holder: kind.holders[0] ?? "" });
        return;
      }
      const card = cardMut(projection, event.card_id);
      card.waiting_holders = toSet(kind.holders);
      card.waiting_paths = toSet(kind.paths);
      card.waiting_modules = toSet(kind.modules);
      return;
    }
    case "claim_sequenced": {
      if (!holdersCover(projection, kind.after, kind.paths, kind.modules)) {
        reject(projection, event, { type: "wait_without_holder", holder: kind.after[0] ?? "" });
        return;
      }
      if (!projection.sequence_order.includes(event.card_id)) projection.sequence_order.push(event.card_id);
      const card = cardMut(projection, event.card_id);
      card.sequenced_after = toSet(kind.after);
      card.sequenced_paths = toSet(kind.paths);
      card.sequenced_modules = toSet(kind.modules);
      return;
    }
    case "claim_released": {
      const existing = findCard(projection, event.card_id);
      if (!existing) {
        reject(projection, event, { type: "unknown_card" });
        return;
      }
      const missingPath = kind.paths.find((path) => !existing.hold.paths.includes(path));
      if (missingPath) {
        reject(projection, event, { type: "release_without_claim", path: missingPath });
        return;
      }
      const missingModule = kind.modules.find((module) => !existing.hold.modules.includes(module));
      if (missingModule) {
        reject(projection, event, { type: "release_without_claim", path: missingModule });
        return;
      }
      const card = cardMut(projection, event.card_id);
      card.hold = {
        paths: card.hold.paths.filter((path) => !kind.paths.includes(path)),
        modules: card.hold.modules.filter((module) => !kind.modules.includes(module)),
      };
      return;
    }
    case "card_closed": {
      if (!findCard(projection, event.card_id)) {
        reject(projection, event, { type: "unknown_card" });
        return;
      }
      const card = cardMut(projection, event.card_id);
      card.closed = true;
      card.hold = { paths: [], modules: [] };
      return;
    }
    case "conflict_assigned": {
      if (kind.label !== "MOCK") {
        reject(projection, event, { type: "mock_label_required" });
        return;
      }
      if (kind.return_lane !== "working") {
        reject(projection, event, { type: "return_lane" });
        return;
      }
      const existing = findCard(projection, event.card_id);
      if (!existing) {
        reject(projection, event, { type: "unknown_card" });
        return;
      }
      if (existing.closed || !coversPath(existing.hold, kind.path)) {
        reject(projection, event, { type: "conflict_owner_mismatch", path: kind.path });
        return;
      }
      const card = cardMut(projection, event.card_id);
      const assigned: AssignedConflict = {
        path: kind.path,
        base: kind.base,
        ours: kind.ours,
        theirs: kind.theirs,
        label: kind.label,
        return_lane: kind.return_lane,
      };
      card.conflicts.push(assigned);
      return;
    }
  }
}

function mockLines(projection: OverlapProjection): string[] {
  const lines: string[] = [];
  for (const card of projection.cards) {
    const threshold = card.threshold_per_ten_thousand ?? 0;
    for (const peer of card.overlaps) {
      const kind = peer.overlap_per_ten_thousand > threshold ? "overlap warning" : "overlap";
      const shared = peer.shared_paths.join(", ");
      lines.push(
        `MOCK ${kind}: ${card.id} shares ${shared} with ${peer.card_id} (${peer.overlap_per_ten_thousand}/10000, threshold ${threshold}/10000)`,
      );
    }
    if (card.waiting_holders.length > 0) {
      lines.push(
        `MOCK claim waiting: ${card.id} waits on ${card.waiting_holders.join(", ")} for ${joinClaim(card.waiting_paths, card.waiting_modules)}`,
      );
    }
    if (card.sequenced_after.length > 0) {
      lines.push(
        `MOCK claim sequenced: ${card.id} after ${card.sequenced_after.join(", ")} for ${joinClaim(card.sequenced_paths, card.sequenced_modules)}`,
      );
    }
    if (card.hold.paths.length > 0 || card.hold.modules.length > 0) {
      lines.push(`MOCK file claim: ${card.id} holds ${joinClaim(card.hold.paths, card.hold.modules)}`);
    }
    for (const conflict of card.conflicts) {
      lines.push(
        `MOCK conflict assigned back to ${card.id} on ${conflict.path}; return lane ${conflict.return_lane}`,
      );
    }
  }
  return lines;
}

function reject(projection: OverlapProjection, event: CodeEvent, reason: ProjectRejection): void {
  projection.rejected.push({ id: event.id, reason });
}

function findCard(projection: OverlapProjection, id: string): CardState | undefined {
  return projection.cards.find((card) => card.id === id);
}

function cardMut(projection: OverlapProjection, id: string): CardState {
  const existing = findCard(projection, id);
  if (existing) return existing;
  const card = emptyCard(id);
  projection.cards.push(card);
  return card;
}

function emptyCard(id: string): CardState {
  return {
    id,
    spec_ref: null,
    touched: [],
    expanded: [],
    hold: { paths: [], modules: [] },
    waiting_holders: [],
    waiting_paths: [],
    waiting_modules: [],
    sequenced_after: [],
    sequenced_paths: [],
    sequenced_modules: [],
    closed: false,
    threshold_per_ten_thousand: null,
    overlaps: [],
    warned: false,
    graph_label: null,
    conflicts: [],
  };
}

function toSet(values: string[]): string[] {
  return [...new Set(values)].sort(cmp);
}

function cmp(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}

function underModule(path: string, module: string): boolean {
  if (path === module) return true;
  return path.startsWith(`${module}/`);
}

function holdsConflict(hold: Hold, paths: string[], modules: string[]): boolean {
  if (paths.some((path) => coversPath(hold, path))) return true;
  return modules.some(
    (module) =>
      hold.paths.some((path) => underModule(path, module)) ||
      hold.modules.some((existing) => underModule(existing, module) || underModule(module, existing)),
  );
}

function firstHoldConflict(
  projection: OverlapProjection,
  selfId: string,
  paths: string[],
  modules: string[],
): { path: string; holder: string } | null {
  const cards = [...projection.cards].sort((left, right) => cmp(left.id, right.id));
  for (const card of cards) {
    if (card.id === selfId || card.closed || !holdsConflict(card.hold, paths, modules)) continue;
    const path = paths.find((candidate) => coversPath(card.hold, candidate));
    if (path) return { path, holder: card.id };
    const module = modules.find((candidate) => holdsConflict(card.hold, [], [candidate]));
    if (module) return { path: module, holder: card.id };
  }
  return null;
}

function holdersCover(projection: OverlapProjection, holders: string[], paths: string[], modules: string[]): boolean {
  if (holders.length === 0 || (paths.length === 0 && modules.length === 0)) return false;
  const pathSet = toSet(paths);
  const moduleSet = toSet(modules);
  return holders.every((holder) => {
    const card = findCard(projection, holder);
    return card !== undefined && !card.closed && holdsConflict(card.hold, pathSet, moduleSet);
  });
}

function joinClaim(paths: string[], modules: string[]): string {
  const parts: string[] = [];
  if (paths.length > 0) parts.push(paths.join(", "));
  if (modules.length > 0) parts.push(`modules ${modules.join(", ")}`);
  return parts.length === 0 ? "(nothing)" : parts.join("; ");
}

function readEvent(value: unknown): { ok: true; event: CodeEvent } | { ok: false; error: string } {
  if (!isRecord(value)) return { ok: false, error: "event is not an object" };
  if (!sameKeys(value, ["id", "seq", "ts_ms", "org_id", "project_id", "card_id", "kind"])) {
    return { ok: false, error: "event fields do not match the overlap log" };
  }
  if (typeof value.id !== "string") return { ok: false, error: "event id is not a string" };
  if (!isSafeInt(value.seq)) return { ok: false, error: "event seq is not an integer" };
  if (!isSafeInt(value.ts_ms)) return { ok: false, error: "event ts_ms is not an integer" };
  if (typeof value.org_id !== "string" || typeof value.project_id !== "string" || typeof value.card_id !== "string") {
    return { ok: false, error: "event ids are not strings" };
  }
  const kind = readKind(value.kind);
  if (!kind.ok) return kind;
  return {
    ok: true,
    event: {
      id: value.id,
      seq: value.seq,
      ts_ms: value.ts_ms,
      org_id: value.org_id,
      project_id: value.project_id,
      card_id: value.card_id,
      kind: kind.kind,
    },
  };
}

function readKind(value: unknown): { ok: true; kind: CodeKind } | { ok: false; error: string } {
  if (!isRecord(value) || typeof value.type !== "string") return { ok: false, error: "event kind is missing" };
  switch (value.type) {
    case "spec_touched_paths_recorded": {
      if (!sameKeys(value, ["type", "spec_ref", "paths"])) return { ok: false, error: "spec fields do not match" };
      if (typeof value.spec_ref !== "string" || !isStringArray(value.paths)) {
        return { ok: false, error: "spec fields do not match" };
      }
      return { ok: true, kind: { type: value.type, spec_ref: value.spec_ref, paths: value.paths } };
    }
    case "overlap_predicted": {
      if (
        !sameKeys(value, [
          "type",
          "graph_label",
          "expanded_paths",
          "overlaps",
          "threshold_per_ten_thousand",
          "warned",
        ])
      ) {
        return { ok: false, error: "overlap fields do not match" };
      }
      if (typeof value.graph_label !== "string" || !isStringArray(value.expanded_paths)) {
        return { ok: false, error: "overlap fields do not match" };
      }
      if (!isU32(value.threshold_per_ten_thousand) || typeof value.warned !== "boolean" || !Array.isArray(value.overlaps)) {
        return { ok: false, error: "overlap fields do not match" };
      }
      const overlaps: OverlapPeer[] = [];
      for (const peer of value.overlaps) {
        const read = readPeer(peer);
        if (!read.ok) return read;
        overlaps.push(read.peer);
      }
      return {
        ok: true,
        kind: {
          type: value.type,
          graph_label: value.graph_label,
          expanded_paths: value.expanded_paths,
          overlaps,
          threshold_per_ten_thousand: value.threshold_per_ten_thousand,
          warned: value.warned,
        },
      };
    }
    case "files_claimed":
    case "claim_released": {
      if (!sameKeys(value, ["type", "paths", "modules"])) return { ok: false, error: "claim fields do not match" };
      if (!isStringArray(value.paths) || !isStringArray(value.modules)) {
        return { ok: false, error: "claim fields do not match" };
      }
      return { ok: true, kind: { type: value.type, paths: value.paths, modules: value.modules } };
    }
    case "claim_waiting": {
      if (!sameKeys(value, ["type", "holders", "paths", "modules"])) return { ok: false, error: "wait fields do not match" };
      if (!isStringArray(value.holders) || !isStringArray(value.paths) || !isStringArray(value.modules)) {
        return { ok: false, error: "wait fields do not match" };
      }
      return {
        ok: true,
        kind: { type: value.type, holders: value.holders, paths: value.paths, modules: value.modules },
      };
    }
    case "claim_sequenced": {
      if (!sameKeys(value, ["type", "after", "paths", "modules"])) {
        return { ok: false, error: "sequence fields do not match" };
      }
      if (!isStringArray(value.after) || !isStringArray(value.paths) || !isStringArray(value.modules)) {
        return { ok: false, error: "sequence fields do not match" };
      }
      return { ok: true, kind: { type: value.type, after: value.after, paths: value.paths, modules: value.modules } };
    }
    case "card_closed": {
      if (!sameKeys(value, ["type", "reason"]) || typeof value.reason !== "string") {
        return { ok: false, error: "close fields do not match" };
      }
      return { ok: true, kind: { type: value.type, reason: value.reason } };
    }
    case "conflict_assigned": {
      if (!sameKeys(value, ["type", "path", "base", "ours", "theirs", "label", "return_lane"])) {
        return { ok: false, error: "conflict fields do not match" };
      }
      if (
        typeof value.path !== "string" ||
        typeof value.base !== "string" ||
        typeof value.ours !== "string" ||
        typeof value.theirs !== "string" ||
        typeof value.label !== "string" ||
        typeof value.return_lane !== "string"
      ) {
        return { ok: false, error: "conflict fields do not match" };
      }
      return {
        ok: true,
        kind: {
          type: value.type,
          path: value.path,
          base: value.base,
          ours: value.ours,
          theirs: value.theirs,
          label: value.label,
          return_lane: value.return_lane,
        },
      };
    }
    default:
      return { ok: false, error: "event kind is missing" };
  }
}

function readPeer(value: unknown): { ok: true; peer: OverlapPeer } | { ok: false; error: string } {
  if (!isRecord(value) || !sameKeys(value, ["card_id", "shared_paths", "overlap_per_ten_thousand"])) {
    return { ok: false, error: "overlap peer fields do not match" };
  }
  if (typeof value.card_id !== "string" || !isStringArray(value.shared_paths) || !isU32(value.overlap_per_ten_thousand)) {
    return { ok: false, error: "overlap peer fields do not match" };
  }
  return {
    ok: true,
    peer: {
      card_id: value.card_id,
      shared_paths: value.shared_paths,
      overlap_per_ten_thousand: value.overlap_per_ten_thousand,
    },
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function sameKeys(value: Record<string, unknown>, keys: string[]): boolean {
  const got = Object.keys(value).sort(cmp);
  const want = [...keys].sort(cmp);
  return got.length === want.length && got.every((key, index) => key === want[index]);
}

function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

function isSafeInt(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value);
}

function isU32(value: unknown): value is number {
  return isSafeInt(value) && value >= 0 && value <= 0xffffffff;
}
