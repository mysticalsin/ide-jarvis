export function percentileNearestRank(sorted, p) {
  if (!Array.isArray(sorted) || sorted.length === 0) {
    throw new Error("percentile requires a non-empty sorted array");
  }
  const rank = Math.ceil((p / 100) * sorted.length);
  const index = Math.min(sorted.length, Math.max(1, rank)) - 1;
  return sorted[index];
}

export function summarizeLatencies(samples) {
  if (samples.some((value) => typeof value !== "number" || !Number.isFinite(value) || value < 0)) {
    throw new Error("latency samples must be finite numbers >= 0");
  }
  const sorted = [...samples].sort((a, b) => a - b);
  const sum = sorted.reduce((total, value) => total + value, 0);
  return {
    count: sorted.length,
    min: sorted[0],
    max: sorted[sorted.length - 1],
    mean: sum / sorted.length,
    p50: percentileNearestRank(sorted, 50),
    p95: percentileNearestRank(sorted, 95),
    p99: percentileNearestRank(sorted, 99),
  };
}

export function selfCheckPercentile() {
  const samples = Array.from({ length: 1000 }, (_, index) => index + 1);
  const p50 = percentileNearestRank(samples, 50);
  const p95 = percentileNearestRank(samples, 95);
  const p99 = percentileNearestRank(samples, 99);
  if (p50 !== 500 || p95 !== 950 || p99 !== 990) {
    throw new Error(`percentile self-check failed: p50=${p50} p95=${p95} p99=${p99}`);
  }
}
