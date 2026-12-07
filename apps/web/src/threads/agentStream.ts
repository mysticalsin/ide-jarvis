import type { AgentToolTrace, CodeThread } from "../code/types";

export interface AgentStreamCallbacks {
  onStatus?: (data: {
    phase: string;
    step?: number;
    max_steps?: number;
    vm_backend?: string;
    retrieved_files?: string[];
    harness?: { id: string; name: string; accent: string; mode: string } | null;
  }) => void;
  onToolStart?: (data: { step: number; tool: string; args_summary: string }) => void;
  onToolResult?: (trace: AgentToolTrace) => void;
  onEdit?: (data: { path: string; summary: string; applied: boolean }) => void;
  onDelta?: (text: string) => void;
  onDone?: (data: { thread: CodeThread; vm_backend: string }) => void;
  onError?: (error: string) => void;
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
      dispatchSseFrame(frame, callbacks);
    }
  }
  if (buffer.trim()) {
    dispatchSseFrame(buffer, callbacks);
  }
}

function dispatchSseFrame(frame: string, callbacks: AgentStreamCallbacks) {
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
  const rawData = dataLines.join("\n");
  let parsed: Record<string, unknown>;
  try {
    parsed = JSON.parse(rawData) as Record<string, unknown>;
  } catch {
    return;
  }

  switch (eventName) {
    case "status":
      callbacks.onStatus?.(parsed as never);
      break;
    case "tool_start":
      callbacks.onToolStart?.(parsed as never);
      break;
    case "tool_result":
      callbacks.onToolResult?.(parsed as unknown as AgentToolTrace);
      break;
    case "edit":
      callbacks.onEdit?.(parsed as never);
      break;
    case "delta":
      if (typeof parsed.text === "string") callbacks.onDelta?.(parsed.text);
      break;
    case "done":
      callbacks.onDone?.(parsed as unknown as { thread: CodeThread; vm_backend: string });
      break;
    case "error":
      callbacks.onError?.(
        typeof parsed.error === "string" ? parsed.error : "Autonomous agent error",
      );
      break;
  }
}
