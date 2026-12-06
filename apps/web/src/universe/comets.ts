import type { ActivityRecord, Comet, PlacedStar } from "./types.ts";

/**
 * Comets are placed only on activity records that name an event and a placed star.
 * An empty list yields no comets.
 */
export function cometsFromActivity(
  events: ActivityRecord[],
  placed: readonly PlacedStar[],
): { comets: Comet[]; dropped: number } {
  const byId = new Map(placed.map((star) => [star.id, star]));
  const comets: Comet[] = [];
  let dropped = 0;
  for (const event of events) {
    const eventId = event.eventId.trim();
    const star = byId.get(event.starId);
    if (!eventId || !event.agentId.trim() || !star) {
      dropped += 1;
      continue;
    }
    if (event.action !== "read" && event.action !== "write") {
      dropped += 1;
      continue;
    }
    comets.push({
      id: `comet:${eventId}`,
      agentId: event.agentId,
      starId: star.id,
      eventId,
      action: event.action,
      x: star.x,
      y: star.y,
      z: star.z,
    });
  }
  return { comets, dropped };
}
