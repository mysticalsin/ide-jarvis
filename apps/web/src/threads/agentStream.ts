import type { AgentToolTrace, CodeThread, ThreadTurn } from "../code/types";

/** Measured stream metrics from jarvisd. `null` means the provider did not report it. */
export interface StreamHudData {
  ttft_ms?: number | null;
  tps?: number | null;
  total_ms?: number | null;
  tokens_in?: number | null;
  tokens_out?: number | null;
  cost_usd?: number | null;
  streamed?: boolean;
  stream_fallback?: string | null;
  model?: string | null;
  provider?: string | null;
  llm_calls?: number;
}

export interface AgentStatusEvent {
  phase: string;
  run_id?: string;
  step?: number;
  max_steps?: number;
  vm_backend?: string;
  retrieved_files?: string[];
  restored_files?: string[];
  approval_mode?: string;
  ttft_ms?: number | null;
  hud?: StreamHudData | null;
  harness?: { id: string; name: string; accent: string; mode: string } | null;
}

export interface ToolOutputEvent {
  step: number;
  tool: string;
  stream?: string;
  line?: string;
  truncated?: boolean;
}

export interface EditEvent {
  path: string;
  summary: string;
  applied: boolean;
  diff_preview?: string | null;
}

export interface ApprovalRequiredEvent {
  run_id: string;
  approval_id: string;
  step: number;
  tool: string;
  args_summary: string;
  command?: string;
  path?: string;
  summary?: string;
  diff_preview?: string | null;
  timeout_ms?: number;
}

export interface ApprovalResolvedEvent {
  run_id: string;
  approval_id: string;
  step: number;
  tool: string;
  decision: "approve" | "reject" | "edit" | "timeout" | "cancel" | string;
  edited_command?: string | null;
}

export interface AgentStreamCallbacks {
  onStatus?: (data: AgentStatusEvent) => void;
  onToolStart?: (data: { step: number; tool: string; args_summary: string }) => void;
  onToolOutput?: (data: ToolOutputEvent) => void;
  onToolResult?: (trace: AgentToolTrace) => void;
  onEdit?: (data: EditEvent) => void;
  onDelta?: (text: string) => void;
  onApprovalRequired?: (data: ApprovalRequiredEvent) => void;
  onApprovalResolved?: (data: ApprovalResolvedEvent) => void;
  onDone?: (data: {
    thread: CodeThread;
    vm_backend: string;
    hud?: StreamHudData | null;
    stopped?: boolean;
  }) => void;
  onError?: (error: string) => void;
}

/** Read an SSE response body frame by frame and hand each `event:`/`data:` pair over. */
export async function readSseStream(
  res: Response,
  onEvent: (eventName: string, data: Record<string, unknown>) => void,
): Promise<void> {
  if (!res.body) return;
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";

  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });

    let sepIndex: number;
    while ((sepIndex = buffer.indexOf("\n\n")) !== -1) {
      const frame = buffer.slice(0, sepIndex);
      buffer = buffer.slice(sepIndex + 2);
      parseSseFrame(frame, onEvent);
    }
  }
  if (buffer.trim()) {
    parseSseFrame(buffer, onEvent);
  }
}

function parseSseFrame(
  frame: string,
  onEvent: (eventName: string, data: Record<string, unknown>) => void,
) {
  let eventName = "message";
  const dataLines: string[] = [];
  for (const rawLine of frame.split("\n")) {
    const line = rawLine.replace(/\r$/, "");
    if (line.startsWith("event:")) {
      eventName = line.slice(6).trim();
    } else if (line.startsWith("data:")) {
      dataLines.push(line.slice(5).trimStart());
    }
  }
  if (dataLines.length === 0) return;
  let parsed: Record<string, unknown>;
  try {
    parsed = JSON.parse(dataLines.join("\n")) as Record<string, unknown>;
  } catch {
    return;
  }
  onEvent(eventName, parsed);
}

export async function runAutonomousAgentStream(
  threadId: string,
  payload: Record<string, unknown>,
  callbacks: AgentStreamCallbacks,
  signal?: AbortSignal,
): Promise<void> {
  const res = await fetch(`/v1/code/threads/${encodeURIComponent(threadId)}/agent-run`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(payload),
    signal,
  });

  if (!res.ok || !res.body) {
    const errText = await res.text().catch(() => `HTTP ${res.status}`);
    callbacks.onError?.(errText || `Agent run failed (${res.status})`);
    return;
  }

  await readSseStream(res, (eventName, parsed) => dispatchAgentEvent(eventName, parsed, callbacks));
}

export async function sendAgentApprovalDecision(
  threadId: string,
  runId: string,
  body: { approval_id?: string; decision: "approve" | "reject" | "edit"; command?: string; content?: string },
): Promise<{ ok: boolean; decision?: string; error?: string }> {
  const res = await fetch(
    `/v1/code/threads/${encodeURIComponent(threadId)}/agent-run/${encodeURIComponent(runId)}/decision`,
    {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    },
  );
  const parsed = (await res.json().catch(() => ({}))) as { ok?: boolean; decision?: string; error?: string };
  if (!res.ok) {
    throw new Error(parsed.error || `Approval decision failed (${res.status})`);
  }
  return { ok: true, decision: parsed.decision };
}

export async function cancelAgentRun(threadId: string, runId: string): Promise<boolean> {
  try {
    const res = await fetch(
      `/v1/code/threads/${encodeURIComponent(threadId)}/agent-run/${encodeURIComponent(runId)}/cancel`,
      { method: "POST" },
    );
    return res.ok;
  } catch {
    return false;
  }
}

function dispatchAgentEvent(
  eventName: string,
  parsed: Record<string, unknown>,
  callbacks: AgentStreamCallbacks,
) {
  switch (eventName) {
    case "status":
      callbacks.onStatus?.(parsed as unknown as AgentStatusEvent);
      break;
    case "tool_start":
      callbacks.onToolStart?.(parsed as never);
      break;
    case "tool_output":
      callbacks.onToolOutput?.(parsed as unknown as ToolOutputEvent);
      break;
    case "tool_result":
      callbacks.onToolResult?.(parsed as unknown as AgentToolTrace);
      break;
    case "edit":
      callbacks.onEdit?.(parsed as unknown as EditEvent);
      break;
    case "approval_required":
      callbacks.onApprovalRequired?.(parsed as unknown as ApprovalRequiredEvent);
      break;
    case "approval_resolved":
      callbacks.onApprovalResolved?.(parsed as unknown as ApprovalResolvedEvent);
      break;
    case "delta":
      if (typeof parsed.text === "string") callbacks.onDelta?.(parsed.text);
      break;
    case "done":
      callbacks.onDone?.(
        parsed as unknown as {
          thread: CodeThread;
          vm_backend: string;
          hud?: StreamHudData | null;
          stopped?: boolean;
        },
      );
      break;
    case "error":
      callbacks.onError?.(
        typeof parsed.error === "string" ? parsed.error : "Autonomous agent error",
      );
      break;
  }
}

export interface ThreadSendResult {
  ok?: boolean;
  thread: CodeThread;
  reply?: ThreadTurn;
  hud?: StreamHudData | null;
}

/**
 * `POST /v1/code/threads/{id}/send` with `Accept: text/event-stream`: real upstream
 * deltas arrive through `onDelta` while the provider streams; resolves with the same
 * JSON body the non-streaming call returns.
 */
export async function sendThreadMessageStream(
  threadId: string,
  payload: Record<string, unknown>,
  callbacks: { onDelta?: (text: string) => void; onStatus?: (data: AgentStatusEvent) => void },
  signal?: AbortSignal,
): Promise<ThreadSendResult> {
  const res = await fetch(`/v1/code/threads/${encodeURIComponent(threadId)}/send`, {
    method: "POST",
    headers: { "content-type": "application/json", accept: "text/event-stream" },
    body: JSON.stringify(payload),
    signal,
  });
  const contentType = res.headers.get("content-type") || "";
  if (!contentType.includes("text/event-stream")) {
    const body = (await res.json().catch(() => ({}))) as Record<string, unknown>;
    if (!res.ok) {
      throw new Error(typeof body.error === "string" ? body.error : `Request failed (${res.status})`);
    }
    return body as unknown as ThreadSendResult;
  }
  let result: ThreadSendResult | null = null;
  let failure: string | null = null;
  await readSseStream(res, (eventName, parsed) => {
    if (eventName === "delta" && typeof parsed.text === "string") {
      callbacks.onDelta?.(parsed.text);
    } else if (eventName === "status") {
      callbacks.onStatus?.(parsed as unknown as AgentStatusEvent);
    } else if (eventName === "done") {
      result = parsed as unknown as ThreadSendResult;
    } else if (eventName === "error") {
      failure = typeof parsed.error === "string" ? parsed.error : "Request failed";
    }
  });
  if (failure) throw new Error(failure);
  if (!result) throw new Error("stream ended without a reply");
  return result;
}
