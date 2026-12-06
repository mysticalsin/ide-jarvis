/** Cost and token telemetry stays off unless this Stage 2 flag is set. */
export const COST_TELEMETRY_QUERY = "cost";

function params(search: string): URLSearchParams {
  const raw = search.startsWith("?") ? search.slice(1) : search;
  return new URLSearchParams(raw);
}

export function costTelemetryEnabled(search: string, envValue?: string | null): boolean {
  if (params(search).get(COST_TELEMETRY_QUERY) === "1") return true;
  return envValue === "1";
}
