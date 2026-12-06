import { cometsFromActivity } from "./comets.ts";
import { filamentsForStars } from "./filaments.ts";
import type { LayoutRequest, LayoutResult, PlacedStar, StarRecord } from "./types.ts";

/** Star size from line count. The stub clamps the range; it is not a renderer. */
export function starSize(lines: number): number {
  const count = Number.isFinite(lines) && lines > 0 ? lines : 1;
  const scaled = count / 400;
  const clamped = Math.min(4, Math.max(0.4, scaled));
  return Math.round(clamped * 100) / 100;
}

export function starBrightness(churn: number): number {
  if (!Number.isFinite(churn)) return 0;
  return Math.round(Math.min(1, Math.max(0, churn)) * 1000) / 1000;
}

function compareStars(a: StarRecord, b: StarRecord): number {
  return (
    a.repoId.localeCompare(b.repoId) ||
    a.folder.localeCompare(b.folder) ||
    a.path.localeCompare(b.path) ||
    a.id.localeCompare(b.id)
  );
}

/**
 * Deterministic stand-in for the force layout. Galaxies sit on a ring,
 * folders on arms, files along an arm. The worker stub calls this.
 * It does not animate and it does not invent stars.
 */
export function layoutStars(request: LayoutRequest): LayoutResult {
  const stars = [...request.stars].sort(compareStars);
  const repos = [...new Set(stars.map((star) => star.repoId))];
  const foldersByRepo = new Map<string, string[]>();
  for (const repoId of repos) {
    const folders = [...new Set(stars.filter((star) => star.repoId === repoId).map((star) => star.folder))].sort();
    foldersByRepo.set(repoId, folders);
  }
  const fileIndex = new Map<string, number>();
  const placed: PlacedStar[] = [];
  for (const star of stars) {
    const repoIndex = repos.indexOf(star.repoId);
    const folders = foldersByRepo.get(star.repoId) ?? [];
    const folderIndex = Math.max(0, folders.indexOf(star.folder));
    const key = `${star.repoId}\0${star.folder}`;
    const alongArm = fileIndex.get(key) ?? 0;
    fileIndex.set(key, alongArm + 1);
    const galaxyAngle = repos.length === 0 ? 0 : (repoIndex / repos.length) * Math.PI * 2;
    const gx = Math.round(Math.cos(galaxyAngle) * 80);
    const gy = Math.round(Math.sin(galaxyAngle) * 80);
    const armAngle = folderIndex * (Math.PI / 6);
    const radius = 12 + alongArm * 6;
    placed.push({
      id: star.id,
      repoId: star.repoId,
      folder: star.folder,
      path: star.path,
      x: gx + Math.round(Math.cos(armAngle) * radius),
      y: gy + Math.round(Math.sin(armAngle) * radius),
      z: 0,
      size: starSize(star.lines),
      brightness: starBrightness(star.churn),
    });
  }
  const starIds = new Set(placed.map((star) => star.id));
  const filaments = filamentsForStars(request.filaments, starIds);
  const comets = cometsFromActivity(request.activity, placed);
  return {
    stage: "stage-2-prep",
    stub: true,
    solver: "stub",
    animated: false,
    reducedMotion: request.reducedMotion,
    stars: placed,
    filaments: filaments.kept,
    comets: comets.comets,
    droppedFilaments: filaments.dropped,
    droppedActivity: comets.dropped,
  };
}

export function runLayoutJob(request: LayoutRequest): LayoutResult {
  return layoutStars(request);
}
