import type { StreamHudData } from "./agentStream";

/**
 * Live stream HUD. Every number comes from jarvisd: TTFT and tokens/s are measured
 * there from real timings, tokens and cost are shown only when the provider reported
 * them. Anything missing reads "n/a" — nothing is estimated in the browser.
 */
export function StreamHud({
  hud,
  live = false,
  compact = false,
}: {
  hud: StreamHudData | null | undefined;
  live?: boolean;
  compact?: boolean;
}) {
  const data = hud ?? {};
  const ttft = typeof data.ttft_ms === "number" ? `${data.ttft_ms} ms` : null;
  const tps = typeof data.tps === "number" ? `${data.tps.toFixed(1)} tok/s` : null;
  const tin = typeof data.tokens_in === "number" ? String(data.tokens_in) : null;
  const tout = typeof data.tokens_out === "number" ? String(data.tokens_out) : null;
  const cost = typeof data.cost_usd === "number" ? `$${data.cost_usd.toFixed(6)}` : null;
  const mode = data.stream_fallback
    ? "fallback"
    : data.streamed === true
      ? "streamed"
      : data.streamed === false
        ? "non-stream"
        : live
          ? "streaming"
          : null;

  return (
    <div
      className={`stream-hud mono ${compact ? "is-compact" : ""}`}
      data-stream-hud=""
      data-hud-ttft={typeof data.ttft_ms === "number" ? String(data.ttft_ms) : "n/a"}
      data-hud-tps={typeof data.tps === "number" ? String(data.tps) : "n/a"}
      data-hud-tokens-in={tin ?? "n/a"}
      data-hud-tokens-out={tout ?? "n/a"}
      data-hud-cost={cost ?? "n/a"}
      title={data.stream_fallback ? `Stream fallback: ${data.stream_fallback}` : "Measured by jarvisd"}
    >
      <span className="stream-hud-item">
        <span className="muted">TTFT</span> {ttft ?? (live ? "…" : "n/a")}
      </span>
      <span className="stream-hud-item">
        <span className="muted">speed</span> {tps ?? "n/a"}
      </span>
      <span className="stream-hud-item">
        <span className="muted">in/out</span> {tin ?? "n/a"}/{tout ?? "n/a"}
      </span>
      <span className="stream-hud-item">
        <span className="muted">cost</span> {cost ?? "n/a"}
      </span>
      {mode ? <span className={`stream-hud-mode is-${mode}`}>{mode}</span> : null}
    </div>
  );
}
