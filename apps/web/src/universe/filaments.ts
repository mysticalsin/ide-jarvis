import type { CodeGraphFilament, FilamentKind, RawFilamentEdge } from "./types.ts";

export function isFilamentKind(kind: string): kind is FilamentKind {
  return kind === "import" || kind === "call";
}

/** Build a filament from a code-graph edge. Edges that are not import or call are refused. */
export function codeGraphFilament(edge: RawFilamentEdge): CodeGraphFilament | null {
  if (!isFilamentKind(edge.kind)) return null;
  const fromStarId = edge.fromStarId.trim();
  const toStarId = edge.toStarId.trim();
  if (!fromStarId || !toStarId || fromStarId === toStarId) return null;
  const symbol = (edge.symbol ?? "").trim();
  return {
    id: `${edge.kind}:${fromStarId}:${toStarId}:${symbol}`,
    kind: edge.kind,
    fromStarId,
    toStarId,
    symbol,
  };
}

export function filamentsForStars(
  edges: RawFilamentEdge[],
  starIds: ReadonlySet<string>,
): { kept: CodeGraphFilament[]; dropped: number } {
  const kept: CodeGraphFilament[] = [];
  let dropped = 0;
  for (const edge of edges) {
    const filament = codeGraphFilament(edge);
    if (!filament || !starIds.has(filament.fromStarId) || !starIds.has(filament.toStarId)) {
      dropped += 1;
      continue;
    }
    kept.push(filament);
  }
  kept.sort((a, b) => a.id.localeCompare(b.id));
  return { kept, dropped };
}
