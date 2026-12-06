/** Raw daemon label when the software-factory checkout is missing. */
export const FACTORY_DISCONNECTED = "factory not connected";

/** A checkout is on disk and no sync has read it yet. */
export const FACTORY_NOT_CHECKED = "factory not checked";

/** A sync read `roadmap_items` through the sidecar. */
export const FACTORY_CONNECTED = "connected";

const UNREAD = "Factory tickets were not read.";

/**
 * Banner copy for a missing checkout.
 * The factory view is an event-log projection, so the banner does not say MOCK.
 */
export function factoryDisconnectedBanner(surface: "board" | "factory"): string {
  const base = `${FACTORY_DISCONNECTED}. The software factory checkout was not read.`;
  if (surface === "factory") {
    return `${base} No live roadmap was loaded. This canvas is the event log, not factory tickets.`;
  }
  return base;
}

/** Ticket line. Anything other than a completed sync is not an empty live roadmap. */
export function factoryTicketsNote(status: string, ticketCount: number): string {
  if (status !== FACTORY_CONNECTED) return UNREAD;
  return ticketCount === 0 ? "No factory tickets on the board" : "";
}
