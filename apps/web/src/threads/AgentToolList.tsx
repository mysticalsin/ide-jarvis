import type { AgentToolTrace } from "../code/types";
import type { StreamHudData } from "./agentStream";
import { StreamHud } from "./StreamHud";
import { RichMessage } from "./ThreadFormatting";

export interface LiveAgentState {
  phase: string;
  step: number;
  maxSteps: number;
  vmBackend: string | null;
  retrievedFiles: string[];
  activeTool: { step: number; tool: string; args_summary: string } | null;
  traces: AgentToolTrace[];
  streamText: string;
  /** Measured by jarvisd (ttft on first token, full HUD after each LLM call). */
  hud?: StreamHudData | null;
}

export function AgentToolTraceList({
  traces,
  onOpenFile,
}: {
  traces: AgentToolTrace[];
  onOpenFile?: (path: string) => void;
}) {
  if (!traces || traces.length === 0) return null;
  return (
    <div className="agent-tools-list" data-agent-tools-list="">
      {traces.map((trace, idx) => {
        const isFileTool =
          (trace.tool === "read_file" || trace.tool === "edit_file") &&
          Boolean(trace.args_summary) &&
          !trace.args_summary.includes(" ");
        return (
          <details
            key={`${trace.step}-${trace.tool}-${idx}`}
            className={`agent-tool-card ${trace.ok ? "is-ok" : "is-fail"}`}
            data-agent-tool-trace={trace.tool}
            open={!trace.ok || trace.tool === "run_command"}
          >
            <summary className="agent-tool-head">
              <span className={`agent-tool-dot ${trace.ok ? "is-pass" : "is-fail"}`} aria-hidden="true" />
              <span className="agent-tool-name mono">{trace.tool}</span>
              <span className="agent-tool-args mono muted" title={trace.args_summary}>
                {trace.args_summary}
              </span>
              {trace.vm_isolated ? (
                <span className="agent-vm-badge mono" data-agent-vm-badge="">
                  VM · {trace.vm_backend || "sandbox"}
                </span>
              ) : null}
              <span className="agent-tool-dur mono muted">{trace.duration_ms}ms</span>
            </summary>
            <div className="agent-tool-body">
              <div className="agent-tool-summary">
                <span>{trace.summary}</span>
                {isFileTool && onOpenFile ? (
                  <button
                    type="button"
                    className="code-mini-btn"
                    onClick={() => onOpenFile(trace.args_summary)}
                  >
                    Open file
                  </button>
                ) : null}
              </div>
              {trace.output_preview ? (
                <pre className="agent-tool-preview mono">{trace.output_preview}</pre>
              ) : null}
            </div>
          </details>
        );
      })}
    </div>
  );
}

export function LiveAgentRunCard({
  state,
  onCancel,
  onOpenFile,
}: {
  state: LiveAgentState;
  onCancel?: () => void;
  onOpenFile?: (path: string) => void;
}) {
  return (
    <article className="agent-stream-live" data-agent-live="">
      <div className="agent-stream-head">
        <span className="vm-dot is-on" aria-hidden="true" />
        <strong>Autonomous Agent</strong>
        <span className="mono muted">
          {state.phase}
          {state.step > 0 ? ` · step ${state.step}/${state.maxSteps}` : ""}
        </span>
        {state.vmBackend ? (
          <span className="agent-vm-badge mono">VM · {state.vmBackend}</span>
        ) : null}
        {onCancel ? (
          <button type="button" className="code-mini-btn" onClick={onCancel}>
            Stop
          </button>
        ) : null}
      </div>
      <StreamHud hud={state.hud} live />
      {state.retrievedFiles.length > 0 ? (
        <div className="agent-retrieved-row">
          <span className="muted">@codebase:</span>
          {state.retrievedFiles.map((f) => (
            <span key={f} className="code-ctx-chip mono">
              {f}
            </span>
          ))}
        </div>
      ) : null}
      <AgentToolTraceList traces={state.traces} onOpenFile={onOpenFile} />
      {state.activeTool ? (
        <div className="agent-tool-running mono" data-agent-tool-active={state.activeTool.tool}>
          <span className="agent-spinner" aria-hidden="true" />
          <span>
            Running <strong>{state.activeTool.tool}</strong> {state.activeTool.args_summary}…
          </span>
        </div>
      ) : null}
      {state.streamText ? (
        <div className="agent-stream-text">
          <RichMessage text={state.streamText} />
        </div>
      ) : null}
    </article>
  );
}
