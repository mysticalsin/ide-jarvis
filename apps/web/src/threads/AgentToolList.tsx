import { useEffect, useState } from "react";
import type { AgentToolTrace } from "../code/types";
import { AgentTimeline } from "./AgentTimeline";
import type {
  ApprovalRequiredEvent,
  ApprovalResolvedEvent,
  EditEvent,
  StreamHudData,
} from "./agentStream";
import { StreamHud } from "./StreamHud";
import { ParsedDiffView, RichMessage } from "./ThreadFormatting";

export interface LiveOutputState {
  step: number;
  tool: string;
  lines: Array<{ stream: string; line: string }>;
  truncated: boolean;
}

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
  runId: string | null;
  mode: "ask" | "auto";
  startedAt: number;
  activeToolStartedAt: number | null;
  pendingApproval: (ApprovalRequiredEvent & { requestedAt: number }) | null;
  resolvedApprovals: ApprovalResolvedEvent[];
  liveOutput: LiveOutputState | null;
  edits: EditEvent[];
  restoredFiles: string[];
}

export function AgentToolTraceList({
  traces,
  onOpenFile,
  onRetryStep,
  totalDurationMs = null,
  showTimeline = true,
}: {
  traces: AgentToolTrace[];
  onOpenFile?: (path: string) => void;
  onRetryStep?: (step: number) => void;
  totalDurationMs?: number | null;
  showTimeline?: boolean;
}) {
  if (!traces || traces.length === 0) return null;
  return (
    <div className="agent-tools-wrap">
      {showTimeline ? (
        <AgentTimeline live={false} traces={traces} totalDurationMs={totalDurationMs} />
      ) : null}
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
              open={!trace.ok || trace.tool === "run_command" || Boolean(trace.diff_preview)}
            >
              <summary className="agent-tool-head">
                <span
                  className={`agent-tool-dot ${trace.ok ? "is-pass" : "is-fail"}`}
                  aria-hidden="true"
                />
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
                  <div className="agent-tool-actions">
                    {isFileTool && onOpenFile ? (
                      <button
                        type="button"
                        className="code-mini-btn"
                        onClick={() => onOpenFile(trace.args_summary)}
                      >
                        Open file
                      </button>
                    ) : null}
                    {onRetryStep ? (
                      <button
                        type="button"
                        className="code-mini-btn"
                        data-agent-retry-step={trace.step}
                        onClick={() => onRetryStep(trace.step)}
                      >
                        Retry from step {trace.step}
                      </button>
                    ) : null}
                  </div>
                </div>
                {trace.diff_preview ? (
                  <div
                    className="agent-diff-peek"
                    data-agent-edit-diff={trace.args_summary || trace.tool}
                  >
                    <ParsedDiffView diff={trace.diff_preview} emptyMessage="" />
                  </div>
                ) : null}
                {trace.output_preview ? (
                  <pre className="agent-tool-preview mono">{trace.output_preview}</pre>
                ) : null}
              </div>
            </details>
          );
        })}
      </div>
    </div>
  );
}

function ApprovalCard({
  approval,
  onDecision,
}: {
  approval: ApprovalRequiredEvent & { requestedAt: number };
  onDecision?: (body: {
    approval_id?: string;
    decision: "approve" | "reject" | "edit";
    command?: string;
  }) => Promise<void> | void;
}) {
  const [commandDraft, setCommandDraft] = useState(approval.command ?? "");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    setCommandDraft(approval.command ?? "");
    setBusy(false);
    setErr(null);
  }, [approval.approval_id, approval.command]);

  const trimmedDraft = commandDraft.trim();
  const originalCmd = (approval.command ?? "").trim();
  const commandEdited =
    approval.tool === "run_command" && trimmedDraft.length > 0 && trimmedDraft !== originalCmd;

  async function submit(decision: "approve" | "reject" | "edit") {
    if (!onDecision || busy) return;
    setBusy(true);
    setErr(null);
    try {
      await onDecision({
        approval_id: approval.approval_id,
        decision,
        command: decision === "edit" ? trimmedDraft : undefined,
      });
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Failed to send approval decision");
      setBusy(false);
    }
  }

  return (
    <div
      className="agent-approval-card"
      data-agent-approval-card={approval.approval_id}
      data-approval-tool={approval.tool}
      role="region"
      aria-label={`Approval required for ${approval.tool}`}
    >
      <div className="agent-approval-head">
        <span className="agent-approval-pill">Approval required</span>
        <span className="agent-tool-name mono">{approval.tool}</span>
        <span className="muted mono">step {approval.step}</span>
      </div>
      {approval.tool === "run_command" ? (
        <div className="agent-approval-cmd-wrap">
          <label className="agent-approval-label muted" htmlFor={`apr-cmd-${approval.approval_id}`}>
            Command to run in isolated Project VM
          </label>
          <input
            id={`apr-cmd-${approval.approval_id}`}
            type="text"
            className="agent-approval-cmd-input mono"
            data-approval-edit-command=""
            value={commandDraft}
            disabled={busy}
            onChange={(e) => setCommandDraft(e.target.value)}
          />
        </div>
      ) : (
        <div className="agent-approval-edit-meta">
          <span className="mono">{approval.path || approval.args_summary}</span>
          {approval.summary ? <span className="muted">{approval.summary}</span> : null}
          {approval.diff_preview ? (
            <div className="agent-diff-peek" data-approval-diff-peek="">
              <ParsedDiffView diff={approval.diff_preview} emptyMessage="" />
            </div>
          ) : null}
        </div>
      )}
      {err ? (
        <p className="agent-approval-err" role="alert">
          {err}
        </p>
      ) : null}
      <div className="agent-approval-actions">
        <button
          type="button"
          className="btn-accent code-mini-btn"
          data-approval-approve=""
          disabled={busy}
          onClick={() => void submit("approve")}
        >
          {busy ? "Sending…" : "Approve"}
        </button>
        {approval.tool === "run_command" ? (
          <button
            type="button"
            className="code-mini-btn"
            data-approval-edit=""
            disabled={busy || !commandEdited}
            onClick={() => void submit("edit")}
          >
            Save &amp; Run
          </button>
        ) : null}
        <button
          type="button"
          className="code-mini-btn agent-approval-reject-btn"
          data-approval-reject=""
          disabled={busy}
          onClick={() => void submit("reject")}
        >
          Reject
        </button>
      </div>
    </div>
  );
}

export function LiveAgentRunCard({
  state,
  onCancel,
  onOpenFile,
  onApprovalDecision,
}: {
  state: LiveAgentState;
  onCancel?: () => void;
  onOpenFile?: (path: string) => void;
  onApprovalDecision?: (body: {
    approval_id?: string;
    decision: "approve" | "reject" | "edit";
    command?: string;
  }) => Promise<void> | void;
}) {
  const tracedEditKeys = new Set(
    state.traces.filter((t) => t.tool === "edit_file").map((t) => t.args_summary),
  );
  const liveDiffEdits = state.edits.filter(
    (e) => Boolean(e.diff_preview) && !tracedEditKeys.has(e.path),
  );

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
          <button
            type="button"
            className="code-mini-btn"
            data-agent-stop=""
            onClick={onCancel}
          >
            Stop
          </button>
        ) : null}
      </div>
      <StreamHud hud={state.hud} live />
      <AgentTimeline
        live
        phase={state.phase}
        startedAt={state.startedAt}
        activeTool={state.activeTool}
        traces={state.traces}
        retrievedFiles={state.retrievedFiles}
        awaitingApproval={Boolean(state.pendingApproval)}
        streamText={state.streamText}
      />
      {state.restoredFiles.length > 0 ? (
        <div className="agent-retrieved-row" data-agent-restored-files="">
          <span className="muted">Restored checkpoint:</span>
          {state.restoredFiles.map((f) => (
            <span key={f} className="code-ctx-chip mono">
              {f}
            </span>
          ))}
        </div>
      ) : null}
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
      <AgentToolTraceList traces={state.traces} onOpenFile={onOpenFile} showTimeline={false} />
      {liveDiffEdits.map((ed, idx) => (
        <div
          key={`${ed.path}-${idx}`}
          className="agent-diff-peek"
          data-agent-edit-diff={ed.path}
        >
          <div className="agent-diff-peek-head mono">
            <span>{ed.path}</span>
            <span className="muted">{ed.summary}</span>
          </div>
          <ParsedDiffView diff={ed.diff_preview ?? ""} emptyMessage="" />
        </div>
      ))}
      {state.pendingApproval ? (
        <ApprovalCard approval={state.pendingApproval} onDecision={onApprovalDecision} />
      ) : null}
      {state.activeTool ? (
        <div className="agent-active-block">
          <div className="agent-tool-running mono" data-agent-tool-active={state.activeTool.tool}>
            <span className="agent-spinner" aria-hidden="true" />
            <span>
              {state.pendingApproval ? "Awaiting approval for " : "Running "}
              <strong>{state.activeTool.tool}</strong> {state.activeTool.args_summary}…
            </span>
          </div>
          {state.liveOutput && (state.liveOutput.lines.length > 0 || state.liveOutput.truncated) ? (
            <pre className="agent-live-output mono" data-agent-live-output="">
              {state.liveOutput.lines.map((entry, idx) => (
                <span
                  key={idx}
                  className={entry.stream === "stderr" ? "is-stderr" : "is-stdout"}
                >
                  {entry.line}
                  {"\n"}
                </span>
              ))}
              {state.liveOutput.truncated ? (
                <span className="muted">… [live output capped]</span>
              ) : null}
            </pre>
          ) : null}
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
