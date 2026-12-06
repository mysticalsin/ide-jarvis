/** Universe and Brain stay off unless this Stage 2 prep flag is set. */
export const UNIVERSE_BRAIN_QUERY = "universe";

function params(search: string): URLSearchParams {
  const raw = search.startsWith("?") ? search.slice(1) : search;
  return new URLSearchParams(raw);
}

export function universeBrainEnabled(search: string, envValue?: string | null): boolean {
  if (params(search).get(UNIVERSE_BRAIN_QUERY) === "1") return true;
  return envValue === "1";
}

/** Home-page link. Null while the flag is off, so the prep is not offered as a view. */
export function universePrepHref(search: string, envValue?: string | null): string | null {
  if (!universeBrainEnabled(search, envValue)) return null;
  if (params(search).get(UNIVERSE_BRAIN_QUERY) === "1") return "/universe?universe=1";
  return "/universe";
}
