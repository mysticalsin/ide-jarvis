/** Readings a caller might try to show. The page passes them through the labeler. */
export const UNLABELED_SAMPLE = {
  label: "live",
  metrics: [
    { id: "pass_rate", name: "Pass rate", current: "92%", candidate: "94%", delta: "+2" },
    { id: "cost", name: "Cost", current: "1.20", candidate: "0.80", delta: "-0.40" },
    { id: "tokens", name: "Tokens", current: "12000", candidate: "9000", delta: "-3000" },
    { id: "duration", name: "Duration", current: "40s", candidate: "28s", delta: "-12s" },
    { id: "rollout_share", name: "Rollout share", current: "50%", candidate: "50%", delta: "0" },
  ],
};

export const CANONICAL_FIXTURE = {
  label: "MOCK",
  note: "MOCK fixture. These rows are not measured live metrics.",
  source: "MOCK fixture",
  metrics: [
    { id: "pass_rate", name: "MOCK Pass rate", label: "MOCK", current: "MOCK", candidate: "MOCK", delta: "MOCK" },
    { id: "cost", name: "MOCK Cost", label: "MOCK", current: "MOCK", candidate: "MOCK", delta: "MOCK" },
    { id: "tokens", name: "MOCK Tokens", label: "MOCK", current: "MOCK", candidate: "MOCK", delta: "MOCK" },
    { id: "duration", name: "MOCK Duration", label: "MOCK", current: "MOCK", candidate: "MOCK", delta: "MOCK" },
    {
      id: "rollout_share",
      name: "MOCK Rollout share",
      label: "MOCK",
      current: "MOCK",
      candidate: "MOCK",
      delta: "MOCK",
    },
  ],
};
