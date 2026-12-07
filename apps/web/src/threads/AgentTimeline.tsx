import { useEffect, useMemo, useState } from "react";
import type { AgentToolTrace } from "../code/types";

export type TimelineStageId = "plan" | "search" | "read" | "edit" | "run" | "verify";
export type TimelineStageState = "idle" | "active" | "done" | "fail";

const STAGES: ReadonlyArray<{ id: TimelineStageId; label: string }> = [
  { id: "plan", label: "Plan" },
  { id: "search", label: "Search" },
  { id: "read", label: "Read" },
  { id: "edit", label: "Edit" },
  { id: "run", label: "Run" },
  { id: "verify", label: "Verify" },
];

function stageForTool(tool: string): TimelineStageId | null {
  if (tool === "list_files" || tool === "search_code") return "search";
  if (tool === "read_file" || tool === "git_diff") return "read";
  if (tool === "edit_file") return "edit";
  if (tool === "run_command") return "run";
  return null;
}

export function formatDurationMs(ms: number | null | undefined): string {
  if (typeof ms !== "number" || !Number.isFinite(ms) || ms < 0) return "0ms";
  if (ms < 1000) return `${Math.round(ms)}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

/**
 * 6-stage agent execution ribbon (`Plan -> Search -> Read -> Edit -> Run -> Verify`),
 * derived strictly from real `status`, `tool_start`, and `tool_result` data.
 */
export function AgentTimeline({
  live = false,
  phase = "done",
  startedAt,
  activeTool = null,
  traces,
  retrievedFiles = [],
  totalDurationMs = null,
  awaitingApproval = false,
  streamText = "",
}: {
  live?: boolean;
  phase?: string;
  startedAt?: number;
  activeTool?: { step: number; tool: string; args_summary: string } | null;
  traces: AgentToolTrace[];
  retrievedFiles?: string[];
  totalDurationMs?: number | null;
  awaitingApproval?: boolean;
  streamText?: string;
}) {
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (!live) return;
    setNowMs(Date.now());
    const id = window.setInterval(() => {
      setNowMs(Date.now());
    }, 200);
    return () => window.clearInterval(id);
  }, [live, startedAt]);

  const stageInfo = useMemo(() => {
    const activeStage = activeTool ? stageForTool(activeTool.tool) : null;
    return STAGES.map((stage) => {
      if (stage.id === "plan") {
        let state: TimelineStageState = "done";
        if (
          live &&
          traces.length === 0 &&
          !activeTool &&
          (phase === "starting" ||
            phase === "started" ||
            phase === "thinking" ||
            phase === "codebase_context" ||
            phase === "restored_checkpoint")
        ) {
          state = "active";
        }
        return { ...stage, state, ms: null as number | null };
      }

      if (stage.id === "verify") {
        const anyFailed = traces.some((t) => !t.ok);
        const lastRun = [...traces].reverse().find((t) => t.tool === "run_command");
        let state: TimelineStageState = "idle";
        if (!live) {
          if (lastRun && !lastRun.ok) state = "fail";
          else if (anyFailed && !lastRun) state = "fail";
          else if (traces.length > 0 || streamText.trim().length > 0) state = "done";
        } else if (
          traces.length > 0 &&
          !activeTool &&
          !awaitingApproval &&
          (phase === "streaming" || phase === "llm_done" || streamText.length > 0)
        ) {
          state = "active";
        }
        return { ...stage, state, ms: null as number | null };
      }

      const stageTraces = traces.filter((t) => stageForTool(t.tool) === stage.id);
      const ms = stageTraces.length > 0 ? stageTraces.reduce((acc, t) => acc + t.duration_ms, 0) : null;

      let state: TimelineStageState = "idle";
      if (live && activeStage === stage.id) {
        state = "active";
      } else if (stageTraces.length > 0) {
        const anyFailed = stageTraces.some((t) => !t.ok);
        state = anyFailed ? "fail" : "done";
      } else if (stage.id === "search" && retrievedFiles.length > 0) {
        state = "done";
      }

      return { ...stage, state, ms };
    });
  }, [live, phase, activeTool, traces, retrievedFiles.length, awaitingApproval, streamText]);

  const elapsedMs = live
    ? typeof startedAt === "number"
      ? Math.max(0, nowMs - startedAt)
      : 0
    : typeof totalDurationMs === "number"
      ? totalDurationMs
      : traces.reduce((acc, t) => acc + t.duration_ms, 0);

  return (
    <div className="agent-timeline" data-agent-timeline="">
      <ol className="agent-timeline-list">
        {stageInfo.map((stage) => (
          <li
            key={stage.id}
            className={`agent-timeline-step is-${stage.state}`}
            data-stage={stage.id}
            data-stage-state={stage.state}
            title={
              stage.ms !== null ? `${stage.label}: ${formatDurationMs(stage.ms)}` : stage.label
            }
          >
            <span className="agent-stage-dot" aria-hidden="true" />
            <span className="agent-stage-label">{stage.label}</span>
            {stage.state === "fail" ? (
              <span className="agent-stage-fail" aria-label="Failed">
                !
              </span>
            ) : null}
            {stage.ms !== null ? (
              <span className="agent-stage-ms mono muted">{formatDurationMs(stage.ms)}</span>
            ) : null}
          </li>
        ))}
      </ol>
      <span className="agent-timeline-elapsed mono muted" data-agent-elapsed="">
        {formatDurationMs(elapsedMs)}
      </span>
    </div>
  );
}
