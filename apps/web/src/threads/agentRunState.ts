import type { Dispatch, SetStateAction } from "react";
import type { AgentToolTrace } from "../code/types";
import type { AgentStreamCallbacks } from "./agentStream";
import type { LiveAgentState } from "./AgentToolList";

/** Max live output lines kept in the browser per running tool (jarvisd caps too). */
const MAX_LIVE_LINES = 400;

export function newLiveAgentState(vmBackend: string | null, mode: "ask" | "auto" = "auto"): LiveAgentState {
  return {
    phase: "starting",
    step: 0,
    maxSteps: 6,
    vmBackend,
    retrievedFiles: [],
    activeTool: null,
    traces: [],
    streamText: "",
    hud: null,
    runId: null,
    mode,
    startedAt: Date.now(),
    activeToolStartedAt: null,
    pendingApproval: null,
    resolvedApprovals: [],
    liveOutput: null,
    edits: [],
    restoredFiles: [],
  };
}

type LiveCallbacks = Required<
  Pick<
    AgentStreamCallbacks,
    | "onStatus"
    | "onToolStart"
    | "onToolResult"
    | "onToolOutput"
    | "onEdit"
    | "onDelta"
    | "onApprovalRequired"
    | "onApprovalResolved"
  >
>;

/**
 * Reducer-style SSE callbacks shared by Threads and the Code workspace. Every field
 * they set comes from a real jarvisd event; nothing is synthesized in the browser.
 */
export function liveAgentCallbacks(
  setLive: Dispatch<SetStateAction<LiveAgentState | null>>,
): LiveCallbacks {
  const patch = (fn: (prev: LiveAgentState) => LiveAgentState) =>
    setLive((prev) => (prev ? fn(prev) : prev));
  return {
    onStatus: (s) =>
      patch((prev) => ({
        ...prev,
        phase: s.phase || prev.phase,
        step: s.step ?? prev.step,
        maxSteps: s.max_steps ?? prev.maxSteps,
        vmBackend: s.vm_backend ?? prev.vmBackend,
        retrievedFiles: s.retrieved_files ?? prev.retrievedFiles,
        runId: s.run_id ?? prev.runId,
        restoredFiles: s.restored_files ?? prev.restoredFiles,
        hud:
          s.hud || typeof s.ttft_ms === "number"
            ? {
                ...(prev.hud ?? {}),
                ...(s.hud ?? {}),
                ...(typeof s.ttft_ms === "number" ? { ttft_ms: s.ttft_ms } : {}),
              }
            : prev.hud,
      })),
    onToolStart: (t) =>
      patch((prev) => ({
        ...prev,
        activeTool: t,
        activeToolStartedAt: Date.now(),
        liveOutput: { step: t.step, tool: t.tool, lines: [], truncated: false },
      })),
    onToolResult: (trace: AgentToolTrace) =>
      patch((prev) => ({
        ...prev,
        activeTool: null,
        activeToolStartedAt: null,
        liveOutput: null,
        pendingApproval: null,
        traces: [...prev.traces, trace],
      })),
    onToolOutput: (o) =>
      patch((prev) => {
        const current =
          prev.liveOutput && prev.liveOutput.step === o.step && prev.liveOutput.tool === o.tool
            ? prev.liveOutput
            : { step: o.step, tool: o.tool, lines: [], truncated: false };
        if (o.truncated) return { ...prev, liveOutput: { ...current, truncated: true } };
        if (typeof o.line !== "string") return prev;
        const lines = [...current.lines, { stream: o.stream || "stdout", line: o.line }];
        return {
          ...prev,
          liveOutput: {
            ...current,
            lines: lines.length > MAX_LIVE_LINES ? lines.slice(-MAX_LIVE_LINES) : lines,
            truncated: current.truncated || lines.length > MAX_LIVE_LINES,
          },
        };
      }),
    onEdit: (ed) =>
      patch((prev) => ({
        ...prev,
        edits: [...(prev.edits ?? []), ed],
      })),
    onDelta: (text) => patch((prev) => ({ ...prev, streamText: prev.streamText + text })),
    onApprovalRequired: (a) =>
      patch((prev) => ({
        ...prev,
        runId: a.run_id || prev.runId,
        pendingApproval: { ...a, requestedAt: Date.now() },
      })),
    onApprovalResolved: (r) =>
      patch((prev) => ({
        ...prev,
        pendingApproval:
          prev.pendingApproval && prev.pendingApproval.approval_id === r.approval_id
            ? null
            : prev.pendingApproval,
        resolvedApprovals: [...(prev.resolvedApprovals ?? []), r],
      })),
  };
}
