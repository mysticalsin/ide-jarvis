import type { UsageTotals } from "../board/types.ts";
import { costChipText, formatMicroUsd } from "./chip.ts";
import { costTelemetryEnabled } from "./flags.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

const sample: UsageTotals = {
  label: "MOCK",
  calls: 1,
  input_tokens: 100,
  output_tokens: 40,
  cost_micro_usd: 250_000,
};

check("feature flag defaults off", costTelemetryEnabled("", undefined) === false);
check("feature flag defaults off for other values", costTelemetryEnabled("?cost=0", "true") === false);
check("feature flag query enables the chip", costTelemetryEnabled("?cost=1", undefined) === true);
check("feature flag env enables the chip", costTelemetryEnabled("", "1") === true);

check("micro-USD formats whole dollars and fractional stub amounts", formatMicroUsd(0) === "$0.00" && formatMicroUsd(25) === "$0.000025" && formatMicroUsd(1_000_000) === "$1.00" && formatMicroUsd(1_500_000) === "$1.50" && formatMicroUsd(250_000) === "$0.25");

check(
  "UI chip is absent while the flag is off",
  costChipText(sample, false) === null && costChipText(undefined, false) === null,
);

check(
  "UI chip shows MOCK, the token total, and the cost while the flag is on",
  costChipText(sample, true) === "MOCK 140 tok $0.25",
);

check(
  "UI chip is absent when the totals are not labeled MOCK",
  costChipText({ ...sample, label: "live" }, true) === null && costChipText({ ...sample, calls: 0 }, true) === null,
);

const summed: UsageTotals = {
  label: "MOCK",
  calls: 2,
  input_tokens: 110,
  output_tokens: 40,
  cost_micro_usd: 260_000,
};
check(
  "UI chip text is the summed card totals",
  costChipText(summed, true) === "MOCK 150 tok $0.26" && costChipText(summed, true) === costChipText(summed, true),
);

if (failed > 0) {
  throw new Error(`${failed} cost telemetry checks failed`);
}
console.log("cost telemetry acceptance checks passed");
