import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { navigateSpa } from "../chrome/Shell";
import { CodeEditorPane } from "../code/CodeEditorPane";
import { CodeTerminalDrawer } from "../code/CodeTerminalDrawer";
import {
  countDiffStats,
  fileAccentColor,
  type CodeThread,
  type GitSummary,
  type InlineEditProposal,
  type LlmModelChoice,
  type OpenFileTab,
  type PermissionMode,
  type ProposedEdit,
  type TreeEntry,
  type WorkspaceEntry,
  type WorkspaceMode,
} from "../code/types";
import {
  fetchHarnessCatalog,
  selectHarnessForTask,
  type HarnessProfile,
  type TaskSelectionResult,
} from "../studio/types";
import { AgentToolTraceList, LiveAgentRunCard, type LiveAgentState } from "./AgentToolList";
import { liveAgentCallbacks, newLiveAgentState } from "./agentRunState";
import {
  cancelAgentRun,
  runAutonomousAgentStream,
  sendAgentApprovalDecision,
  sendThreadMessageStream,
  type StreamHudData,
  type ThreadSendResult,
} from "./agentStream";
import { StreamHud } from "./StreamHud";
import { ParsedDiffView, RichMessage, StudioIcon } from "./ThreadFormatting";
import { ProjectVmModal, ProjectVmPill, type ProjectVmResponse } from "../vm/ProjectVmModal";
import { FIRST_TASKS } from "../onboarding/WelcomeFlow";

type InspectorTab = "diff" | "files" | "terminal" | "preview";
type DiffScope = "turn" | "unstaged";

const PERMISSION_MODES: ReadonlyArray<{
  id: PermissionMode;
  label: string;
  hint: string;
}> = [
  { id: "plan", label: "Plan", hint: "Analyze and outline steps without editing files" },
  { id: "ask", label: "Ask", hint: "Propose 1-click file changes for review" },
  { id: "auto_edit", label: "Auto-Edit", hint: "Apply edits directly with per-turn checkpoints" },
  { id: "full_auto", label: "Full Auto", hint: "Autonomous multi-file edits with checkpoints" },
];

/** P0-4 starter templates: the label is shown, the full prompt fills the composer (never auto-sent). */
const STARTER_PROMPTS = FIRST_TASKS;

function focusThreadPrompt() {
  const field = document.querySelector<HTMLTextAreaElement>("[data-threads-prompt]");
  field?.focus();
  field?.setSelectionRange(field.value.length, field.value.length);
}

function parseQuery(search: string): {
  project: string;
  initialThreadId: string | null;
  initialPrompt: string;
  initialAutorun: boolean;
} {
  const params = new URLSearchParams(search);
  return {
    project: params.get("project") || "jarvis",
    initialThreadId: params.get("thread") || null,
    initialPrompt: (params.get("prompt") ?? "").slice(0, 4000),
    initialAutorun: params.get("autorun") === "1",
  };
}

const HARNESS_ACCENT_HEX: Record<string, string> = {
  blue: "#38bdf8",
  amber: "#f59e0b",
  emerald: "#10b981",
  violet: "#a78bfa",
  rose: "#fb7185",
  cyan: "#22d3ee",
};

function harnessAccentColor(accent: string | null | undefined): string {
  if (!accent) return "var(--accent)";
  return HARNESS_ACCENT_HEX[accent] ?? accent;
}

function stripEditBlocks(text: string): string {
  return text.replace(/```edit:[^\n]*\n[\s\S]*?```/g, "").trim();
}

function shortTime(ts: number): string {
  try {
    const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
    if (diffSec < 60) return "just now";
    if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m ago`;
    if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h ago`;
    return `${Math.floor(diffSec / 86400)}d ago`;
  } catch {
    return "";
  }
}

export function ThreadsWorkspace({ search }: { search: string }) {
  const { project, initialThreadId, initialPrompt, initialAutorun } = parseQuery(search);

  // Core data
  const [ready, setReady] = useState(false);
  const [threads, setThreads] = useState<CodeThread[]>([]);
  const [workspaces, setWorkspaces] = useState<WorkspaceEntry[]>([]);
  const [models, setModels] = useState<LlmModelChoice[]>([]);
  const [harnesses, setHarnesses] = useState<HarnessProfile[]>([]);

  // Active thread vs Hero Draft state (`activeThreadId === null` => calm Hero Draft)
  const [activeThreadId, setActiveThreadId] = useState<string | null>(initialThreadId);
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [threadFilter, setThreadFilter] = useState("");
  const [settledExpanded, setSettledExpanded] = useState(false);

  // Undo toast for settle/archive actions (5s window + Mod+Z)
  const [undoToast, setUndoToast] = useState<{
    threadId: string;
    title: string;
    kind: "settled";
  } | null>(null);
  const undoTimerRef = useRef<number | null>(null);
  const attachRef = useRef<HTMLDivElement>(null);

  // Inline title rename
  const [editingTitle, setEditingTitle] = useState(false);
  const [titleDraft, setTitleDraft] = useState("");

  // Hero Draft configuration
  const [draftWorkspaceMode, setDraftWorkspaceMode] = useState<WorkspaceMode>("local");
  const [draftBranchName, setDraftBranchName] = useState("");
  const [permissionMode, setPermissionMode] = useState<PermissionMode>("ask");
  const [selectedModelKey, setSelectedModelKey] = useState<string>("");
  const [harnessOverride, setHarnessOverride] = useState<string>("auto");
  const [liveHarnessPreview, setLiveHarnessPreview] = useState<TaskSelectionResult | null>(null);

  // Multi-model parallel race
  const [parallelMode, setParallelMode] = useState(false);
  const [parallelKeys, setParallelKeys] = useState<string[]>([]);

  // Composer input, autonomous VM agent & context attachments
  const [prompt, setPrompt] = useState(initialPrompt);
  const [attachedFiles, setAttachedFiles] = useState<string[]>([]);
  const [includeDiff, setIncludeDiff] = useState(false);
  const [agentMode, setAgentMode] = useState(initialAutorun);
  const [agentApprovalMode, setAgentApprovalMode] = useState<"auto" | "ask">("auto");
  const [autoCodebase, setAutoCodebase] = useState(true);
  const [liveAgent, setLiveAgent] = useState<LiveAgentState | null>(null);
  const [liveReply, setLiveReply] = useState<{ text: string; hud: StreamHudData | null } | null>(null);
  const [lastHud, setLastHud] = useState<{ threadId: string; hud: StreamHudData } | null>(null);
  const agentAbortRef = useRef<AbortController | null>(null);
  const agentRunThreadRef = useRef<string | null>(null);
  const [attachMenuOpen, setAttachMenuOpen] = useState(false);
  const [attachSearch, setAttachSearch] = useState("");
  const [sending, setSending] = useState(false);
  const [sendError, setSendError] = useState<string | null>(null);
  const [appliedEditKeys, setAppliedEditKeys] = useState<Set<string>>(() => new Set());
  const [revertMenuTurnId, setRevertMenuTurnId] = useState<string | null>(null);
  const [reverting, setReverting] = useState(false);
  const [statusBanner, setStatusBanner] = useState<string | null>(null);

  // Per-Project Computer (VM) state
  const [vmModalOpen, setVmModalOpen] = useState(false);
  const [vmState, setVmState] = useState<ProjectVmResponse | null>(null);
  const [vmTerminalId, setVmTerminalId] = useState<string | null>(null);
  const [vmTerminalLabel, setVmTerminalLabel] = useState<string | null>(null);

  // Right Inspector (Diff | Files | Terminal | Preview)
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>("diff");
  const [terminalActivated, setTerminalActivated] = useState(false);
  const [diffScope, setDiffScope] = useState<DiffScope>("unstaged");
  const [selectedDiffTurnId, setSelectedDiffTurnId] = useState<string | null>(null);

  // Workspace tree + git summary + inline CodeMirror file tab for active thread root
  const [treeEntries, setTreeEntries] = useState<TreeEntry[]>([]);
  const [git, setGit] = useState<GitSummary | null>(null);
  const [filePickerFilter, setFilePickerFilter] = useState("");
  const [openTab, setOpenTab] = useState<OpenFileTab | null>(null);
  const [inlineOpen, setInlineOpen] = useState(false);
  const [inlineRange, setInlineRange] = useState({ start: 1, end: 1 });
  const [inlineInstruction, setInlineInstruction] = useState("");
  const [inlineBusy, setInlineBusy] = useState(false);
  const [inlineError, setInlineError] = useState<string | null>(null);
  const [inlineProposal, setInlineProposal] = useState<InlineEditProposal | null>(null);

  // 1-Click Git Ship actions
  const [commitMessage, setCommitMessage] = useState("");
  const [gitActionBusy, setGitActionBusy] = useState(false);
  const [gitActionFeedback, setGitActionFeedback] = useState<{
    tone: "ok" | "err";
    text: string;
    url?: string;
  } | null>(null);
  const [prFormOpen, setPrFormOpen] = useState(false);
  const [prTitle, setPrTitle] = useState("");
  const [prBase, setPrBase] = useState("main");

  // Preview iframe
  const [previewUrlInput, setPreviewUrlInput] = useState(() =>
    typeof window !== "undefined"
      ? `${window.location.origin}/board?project=${encodeURIComponent(project)}`
      : "http://127.0.0.1:4318/board",
  );
  const [previewSrc, setPreviewSrc] = useState(() =>
    typeof window !== "undefined"
      ? `${window.location.origin}/board?project=${encodeURIComponent(project)}`
      : "",
  );
  const [previewReloadKey, setPreviewReloadKey] = useState(0);

  const streamEndRef = useRef<HTMLDivElement>(null);

  const activeThread = useMemo(
    () => threads.find((t) => t.id === activeThreadId) ?? null,
    [threads, activeThreadId],
  );

  const activeRoot = useMemo(() => {
    if (activeThread?.workspace_root) return activeThread.workspace_root;
    return workspaces.find((w) => w.is_main)?.path ?? workspaces[0]?.path ?? "";
  }, [activeThread, workspaces]);

  const parsedModelChoice = useMemo(() => {
    if (!selectedModelKey) return null;
    const sep = selectedModelKey.indexOf("::");
    if (sep <= 0) return null;
    return {
      provider_id: selectedModelKey.slice(0, sep),
      model: selectedModelKey.slice(sep + 2),
    };
  }, [selectedModelKey]);

  // Initial load: threads, workspaces, connected LLMs, VM probe, harnesses
  const loadAll = useCallback(async () => {
    try {
      const [thrRes, wsRes, llmRes, vmRes, cat] = await Promise.all([
        fetch(`/v1/code/threads?project=${encodeURIComponent(project)}`, { cache: "no-store" }).catch(
          () => null,
        ),
        fetch(`/v1/code/workspaces?project=${encodeURIComponent(project)}`, { cache: "no-store" }).catch(
          () => null,
        ),
        fetch("/v1/llm/models", { cache: "no-store" }).catch(() => null),
        fetch(`/v1/projects/${encodeURIComponent(project)}/vm`, { cache: "no-store" }).catch(
          () => null,
        ),
        fetchHarnessCatalog(project),
      ]);
      if (vmRes && vmRes.ok) {
        setVmState((await vmRes.json()) as ProjectVmResponse);
      }
      if (wsRes && wsRes.ok) {
        const body = (await wsRes.json()) as { workspaces?: WorkspaceEntry[] };
        setWorkspaces(body.workspaces ?? []);
      }
      if (thrRes && thrRes.ok) {
        const body = (await thrRes.json()) as { threads?: CodeThread[] };
        const list = Array.isArray(body.threads) ? body.threads : [];
        setThreads(list);
        if (initialThreadId && list.some((t) => t.id === initialThreadId)) {
          setActiveThreadId(initialThreadId);
        }
      }
      if (llmRes && llmRes.ok) {
        const body = (await llmRes.json()) as { models?: LlmModelChoice[] };
        const list = Array.isArray(body.models) ? body.models : [];
        setModels(list);
        if (list.length > 0) {
          setSelectedModelKey((prev) => {
            if (prev) return prev;
            const def = list.find((m) => m.is_default) ?? list[0];
            return `${def.provider_id}::${def.model}`;
          });
          setParallelKeys((prev) =>
            prev.length > 0
              ? prev
              : list.slice(0, Math.min(2, list.length)).map((m) => `${m.provider_id}::${m.model}`),
          );
        }
      }
      if (cat) {
        setHarnesses(cat.profiles);
      }
    } finally {
      setReady(true);
    }
  }, [project, initialThreadId]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  // Sync permission mode when switching threads
  useEffect(() => {
    if (activeThread?.permission_mode) {
      const mode = activeThread.permission_mode as PermissionMode;
      if (["plan", "ask", "auto_edit", "full_auto"].includes(mode)) {
        setPermissionMode(mode);
      }
    }
    setEditingTitle(false);
    setRevertMenuTurnId(null);
    setSendError(null);
    setSelectedDiffTurnId(null);
  }, [activeThread?.id]);

  // Refresh workspace files & git summary whenever activeRoot changes
  const refreshWorkspace = useCallback(
    async (rootPath: string) => {
      if (!rootPath) return;
      const [treeRes, gitRes] = await Promise.all([
        fetch(
          `/v1/code/tree?project=${encodeURIComponent(project)}&root=${encodeURIComponent(rootPath)}`,
          { cache: "no-store" },
        ).catch(() => null),
        fetch(
          `/v1/code/git?project=${encodeURIComponent(project)}&root=${encodeURIComponent(rootPath)}`,
          { cache: "no-store" },
        ).catch(() => null),
      ]);
      if (treeRes && treeRes.ok) {
        const body = (await treeRes.json()) as { entries?: TreeEntry[] };
        setTreeEntries(body.entries ?? []);
      }
      if (gitRes && gitRes.ok) {
        setGit((await gitRes.json()) as GitSummary);
      }
    },
    [project],
  );

  useEffect(() => {
    if (!activeRoot) return;
    setOpenTab(null);
    void refreshWorkspace(activeRoot);
  }, [activeRoot, refreshWorkspace]);

  // Live auto-harness preview as user types prompt
  useEffect(() => {
    const trimmed = prompt.trim();
    if (!trimmed) {
      setLiveHarnessPreview(null);
      return;
    }
    const timer = window.setTimeout(() => {
      void selectHarnessForTask(project, {
        title: trimmed,
        touched_paths: attachedFiles,
        lane: "working",
        override_harness_id: harnessOverride === "auto" ? null : harnessOverride,
      }).then((res) => setLiveHarnessPreview(res));
    }, 180);
    return () => window.clearTimeout(timer);
  }, [project, prompt, attachedFiles, harnessOverride]);

  // Auto-scroll thread stream on new message
  useEffect(() => {
    streamEndRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
  }, [activeThread?.messages.length]);

  const showBanner = useCallback((msg: string) => {
    setStatusBanner(msg);
    window.setTimeout(() => {
      setStatusBanner((prev) => (prev === msg ? null : prev));
    }, 3200);
  }, []);

  // Update thread metadata (pin, settle, reopen, rename, permission mode)
  const updateThreadMeta = useCallback(
    async (
      threadId: string,
      patch: {
        title?: string;
        pinned?: boolean;
        status?: "active" | "settled";
        permission_mode?: PermissionMode;
      },
    ): Promise<CodeThread | null> => {
      const response = await fetch(`/v1/code/threads/${encodeURIComponent(threadId)}/meta`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ project, ...patch }),
      });
      if (!response.ok) return null;
      const updated = (await response.json()) as CodeThread;
      setThreads((prev) => {
        const next = [updated, ...prev.filter((t) => t.id !== updated.id)];
        next.sort((a, b) => {
          const ap = a.pinned ? 1 : 0;
          const bp = b.pinned ? 1 : 0;
          if (ap !== bp) return bp - ap;
          return b.updated_at_ms - a.updated_at_ms;
        });
        return next;
      });
      return updated;
    },
    [project],
  );

  // Settle thread with 5s Undo toast (Mod+Z)
  const handleSettleToggle = useCallback(
    async (thread: CodeThread) => {
      const nextStatus = thread.status === "settled" ? "active" : "settled";
      const updated = await updateThreadMeta(thread.id, { status: nextStatus });
      if (!updated) return;
      if (nextStatus === "settled") {
        if (undoTimerRef.current) window.clearTimeout(undoTimerRef.current);
        setUndoToast({ threadId: thread.id, title: thread.title, kind: "settled" });
        undoTimerRef.current = window.setTimeout(() => setUndoToast(null), 5500);
      } else {
        setUndoToast(null);
      }
    },
    [updateThreadMeta],
  );

  const handleUndoSettle = useCallback(async () => {
    if (!undoToast) return;
    const target = undoToast;
    setUndoToast(null);
    if (undoTimerRef.current) window.clearTimeout(undoTimerRef.current);
    await updateThreadMeta(target.threadId, { status: "active" });
    setActiveThreadId(target.threadId);
    showBanner(`Restored "${target.title}"`);
  }, [undoToast, updateThreadMeta, showBanner]);

  // Sync active thread to URL cleanly for reload/share continuity
  useEffect(() => {
    if (typeof window === "undefined" || window.location.hash.startsWith("#/")) return;
    const params = new URLSearchParams(window.location.search);
    params.set("project", project);
    params.delete("prompt");
    params.delete("autorun");
    if (activeThreadId) params.set("thread", activeThreadId);
    else params.delete("thread");
    const nextUrl = `/threads?${params.toString()}`;
    if (`${window.location.pathname}${window.location.search}` !== nextUrl) {
      window.history.replaceState(null, "", nextUrl);
    }
  }, [project, activeThreadId]);

  // Dismiss @file popover on outside click or Escape
  useEffect(() => {
    if (!attachMenuOpen) return;
    const onPointerDown = (event: MouseEvent) => {
      if (attachRef.current && !attachRef.current.contains(event.target as Node)) {
        setAttachMenuOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setAttachMenuOpen(false);
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [attachMenuOpen]);

  // Studio keyboard ergonomics: Mod+B (sidebar), Mod+J (inspector), Mod+Shift+E (flip to /code)
  const codeLensHref = useMemo(() => {
    const params = new URLSearchParams();
    params.set("project", project);
    if (activeThreadId) params.set("thread", activeThreadId);
    if (activeRoot) params.set("root", activeRoot);
    if (openTab?.path) params.set("file", openTab.path);
    return `/code?${params.toString()}`;
  }, [project, activeThreadId, activeRoot, openTab?.path]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (!mod || event.altKey) return;
      const lower = event.key.toLowerCase();
      if (lower === "b" && !event.shiftKey) {
        event.preventDefault();
        setSidebarOpen((v) => !v);
      } else if (lower === "j" && !event.shiftKey) {
        event.preventDefault();
        setInspectorOpen((v) => !v);
      } else if (lower === "e" && event.shiftKey) {
        event.preventDefault();
        navigateSpa(codeLensHref);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [codeLensHref]);

  // Global Mod+Z shortcut for Undo toast
  useEffect(() => {
    if (!undoToast) return;
    const onKey = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (mod && event.key.toLowerCase() === "z" && !event.shiftKey) {
        const tag = (event.target as HTMLElement | null)?.tagName;
        if (tag === "INPUT" || tag === "TEXTAREA") return;
        event.preventDefault();
        void handleUndoSettle();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [undoToast, handleUndoSettle]);

  const handleDeleteThread = async (threadId: string) => {
    const res = await fetch(
      `/v1/code/threads/${encodeURIComponent(threadId)}?project=${encodeURIComponent(project)}`,
      { method: "DELETE" },
    );
    if (!res.ok) return;
    setThreads((prev) => prev.filter((t) => t.id !== threadId));
    if (activeThreadId === threadId) {
      setActiveThreadId(null);
    }
  };

  // Start fresh Hero Draft (resetting permission mode so Plan doesn't trap next thread)
  const handleStartDraft = () => {
    setActiveThreadId(null);
    setPermissionMode("ask");
    setSendError(null);
    setRevertMenuTurnId(null);
    setSelectedDiffTurnId(null);
    setDraftBranchName("");
  };

  // Create thread (optionally isolated worktree)
  const createThreadRecord = async (opts: {
    title?: string;
    workspaceMode: WorkspaceMode;
    branchName?: string;
    permMode: PermissionMode;
  }): Promise<CodeThread> => {
    const res = await fetch("/v1/code/threads", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        project,
        title: opts.title || null,
        workspace_mode: opts.workspaceMode,
        branch_name: opts.branchName?.trim() || null,
        permission_mode: opts.permMode,
      }),
    });
    const body = await res.json();
    if (!res.ok) {
      throw new Error(body?.error || `Failed to create thread (${res.status})`);
    }
    return body as CodeThread;
  };

  const executeAutonomousRun = useCallback(
    async ({
      thread,
      promptText,
      retryFromTurnId,
      retryFromStep,
      modeOverride,
    }: {
      thread: CodeThread;
      promptText: string;
      retryFromTurnId?: string;
      retryFromStep?: number;
      modeOverride?: "auto" | "ask";
    }) => {
      const effectiveMode = modeOverride ?? agentApprovalMode;
      const controller = new AbortController();
      agentAbortRef.current = controller;
      agentRunThreadRef.current = thread.id;
      setLiveAgent(
        newLiveAgentState(
          vmState?.vm?.backend ?? vmState?.recommended_backend ?? null,
          effectiveMode,
        ),
      );

      let doneThread: CodeThread | null = null;
      const baseCallbacks = liveAgentCallbacks(setLiveAgent);
      await runAutonomousAgentStream(
        thread.id,
        {
          project,
          root: thread.workspace_root,
          prompt: promptText,
          attached_files: attachedFiles,
          include_diff: includeDiff,
          auto_codebase: autoCodebase,
          provider_id: parsedModelChoice?.provider_id ?? null,
          model: parsedModelChoice?.model ?? null,
          harness_id: harnessOverride === "auto" ? null : harnessOverride,
          permission_mode:
            permissionMode === "plan"
              ? "plan"
              : effectiveMode === "ask"
                ? "ask"
                : "auto_edit",
          mode: effectiveMode,
          ...(retryFromTurnId ? { retry_from_turn_id: retryFromTurnId } : {}),
          ...(typeof retryFromStep === "number" ? { retry_from_step: retryFromStep } : {}),
        },
        {
          ...baseCallbacks,
          onDone: (done) => {
            doneThread = done.thread;
            if (done.hud) setLastHud({ threadId: done.thread.id, hud: done.hud });
            setThreads((prev) => [done.thread, ...prev.filter((t) => t.id !== done.thread.id)]);
            setActiveThreadId(done.thread.id);
            setLiveAgent(null);
            setSending(false);
            if (done.stopped) {
              showBanner("Agent run stopped");
            }
            const lastTurn = [...done.thread.messages]
              .reverse()
              .find((m) => m.role === "assistant");
            if (lastTurn?.turn_diff) {
              setSelectedDiffTurnId(lastTurn.id);
              setDiffScope("turn");
            }
          },
          onError: (msg) => {
            setSendError(msg);
            setLiveAgent(null);
            setSending(false);
          },
        },
        controller.signal,
      );
      agentAbortRef.current = null;
      agentRunThreadRef.current = null;
      const rootToRefresh =
        (doneThread as CodeThread | null)?.workspace_root || thread.workspace_root || activeRoot;
      if (rootToRefresh) {
        await refreshWorkspace(rootToRefresh);
      }
    },
    [
      agentApprovalMode,
      vmState,
      project,
      attachedFiles,
      includeDiff,
      autoCodebase,
      parsedModelChoice,
      harnessOverride,
      permissionMode,
      activeRoot,
      refreshWorkspace,
      showBanner,
    ],
  );

  const handleRetryAgentTurn = useCallback(
    async (turnId: string, step?: number) => {
      if (!activeThread || sending) return;
      const msgs = activeThread.messages;
      const idx = msgs.findIndex((m) => m.id === turnId);
      let pairedPrompt = "";
      for (let i = idx >= 0 ? idx - 1 : msgs.length - 1; i >= 0; i -= 1) {
        if (msgs[i].role === "user") {
          pairedPrompt = msgs[i].content;
          break;
        }
      }
      setSending(true);
      setSendError(null);
      try {
        await executeAutonomousRun({
          thread: activeThread,
          promptText: pairedPrompt,
          retryFromTurnId: turnId,
          retryFromStep: step,
        });
      } catch (err) {
        if ((err as Error)?.name !== "AbortError") {
          setSendError(err instanceof Error ? err.message : "Failed to retry agent run");
        }
        setLiveAgent(null);
      } finally {
        setSending(false);
      }
    },
    [activeThread, sending, executeAutonomousRun],
  );

  const autorunFiredRef = useRef(false);
  useEffect(() => {
    if (!ready || !initialAutorun || autorunFiredRef.current) return;
    if (models.length === 0) {
      autorunFiredRef.current = true;
      showBanner("Connect an LLM in Models & LLMs to run this prompt");
      return;
    }
    const text = initialPrompt.trim();
    if (!text) {
      autorunFiredRef.current = true;
      return;
    }
    if (!selectedModelKey || sending) return;
    autorunFiredRef.current = true;
    void (async () => {
      setSending(true);
      setSendError(null);
      try {
        let targetThread = activeThread;
        if (!targetThread) {
          targetThread = await createThreadRecord({
            title: text.slice(0, 56),
            workspaceMode: draftWorkspaceMode,
            branchName: draftBranchName,
            permMode: permissionMode,
          });
          setThreads((prev) => [targetThread!, ...prev]);
          setActiveThreadId(targetThread.id);
        }
        setPrompt("");
        await executeAutonomousRun({ thread: targetThread, promptText: text });
      } catch (err) {
        if ((err as Error)?.name !== "AbortError") {
          setSendError(err instanceof Error ? err.message : "Failed to run starter prompt");
        }
        setLiveAgent(null);
      } finally {
        setSending(false);
      }
    })();
  }, [
    ready,
    initialAutorun,
    initialPrompt,
    models.length,
    selectedModelKey,
    sending,
    activeThread,
    draftWorkspaceMode,
    draftBranchName,
    permissionMode,
    executeAutonomousRun,
    showBanner,
  ]);

  // Send prompt (single thread OR multi-model parallel race!)
  const handleSend = async (event?: React.FormEvent) => {
    if (event) event.preventDefault();
    const text = prompt.trim();
    if (!text || sending) return;
    setSending(true);
    setSendError(null);

    try {
      const isDraft = !activeThread || activeThread.messages.length === 0;
      const runParallel = isDraft && parallelMode && parallelKeys.length >= 2;

      if (runParallel) {
        const createdThreads: CodeThread[] = [];
        const targets = parallelKeys.map((key) => {
          const sep = key.indexOf("::");
          return {
            provider_id: key.slice(0, sep),
            model: key.slice(sep + 2),
          };
        });

        // Create and run each model in its own thread concurrently
        const results = await Promise.all(
          targets.map(async (target) => {
            const shortTitle = `${text.slice(0, 36)} [${target.model}]`;
            const thr = await createThreadRecord({
              title: shortTitle,
              workspaceMode: draftWorkspaceMode,
              branchName: draftBranchName ? `${draftBranchName}-${target.model}` : undefined,
              permMode: permissionMode,
            });
            const sendRes = await fetch(`/v1/code/threads/${encodeURIComponent(thr.id)}/send`, {
              method: "POST",
              headers: { "content-type": "application/json" },
              body: JSON.stringify({
                project,
                root: thr.workspace_root,
                prompt: text,
                attached_files: attachedFiles,
                include_diff: includeDiff,
                provider_id: target.provider_id,
                model: target.model,
                harness_id: harnessOverride === "auto" ? null : harnessOverride,
                permission_mode: permissionMode,
                scrub_secrets: true,
              }),
            });
            const sendBody = await sendRes.json();
            if (!sendRes.ok) {
              throw new Error(sendBody?.error || `${target.model} failed (${sendRes.status})`);
            }
            return sendBody.thread as CodeThread;
          }),
        );

        createdThreads.push(...results);
        setThreads((prev) => {
          const ids = new Set(createdThreads.map((t) => t.id));
          return [...createdThreads, ...prev.filter((t) => !ids.has(t.id))];
        });
        setActiveThreadId(createdThreads[0]?.id ?? null);
        setParallelMode(false);
        setPrompt("");
        showBanner(`Completed parallel race across ${createdThreads.length} models`);
        const rootToRefresh = createdThreads[0]?.workspace_root || activeRoot;
        if (rootToRefresh) await refreshWorkspace(rootToRefresh);
        return;
      }

      // Single thread send (Autonomous VM Agent SSE loop OR classic single-shot /send)
      let targetThread = activeThread;
      if (!targetThread) {
        targetThread = await createThreadRecord({
          title: text.slice(0, 56),
          workspaceMode: draftWorkspaceMode,
          branchName: draftBranchName,
          permMode: permissionMode,
        });
        setThreads((prev) => [targetThread!, ...prev]);
        setActiveThreadId(targetThread.id);
      }

      if (agentMode) {
        setPrompt("");
        await executeAutonomousRun({ thread: targetThread, promptText: text });
        return;
      }

      // Real upstream token streaming: deltas render as the provider produces them.
      setLiveReply({ text: "", hud: null });
      let sendBody: ThreadSendResult;
      try {
        sendBody = await sendThreadMessageStream(
          targetThread.id,
          {
            project,
            root: targetThread.workspace_root,
            prompt: text,
            attached_files: attachedFiles,
            include_diff: includeDiff,
            provider_id: parsedModelChoice?.provider_id ?? null,
            model: parsedModelChoice?.model ?? null,
            harness_id: harnessOverride === "auto" ? null : harnessOverride,
            permission_mode: permissionMode,
            scrub_secrets: true,
          },
          {
            onDelta: (delta) =>
              setLiveReply((prev) => ({ text: (prev?.text ?? "") + delta, hud: prev?.hud ?? null })),
            onStatus: (s) =>
              setLiveReply((prev) =>
                prev ? { ...prev, hud: { ...(prev.hud ?? {}), ...(s.hud ?? {}), ttft_ms: s.ttft_ms ?? s.hud?.ttft_ms ?? prev.hud?.ttft_ms ?? null } } : prev,
              ),
          },
        );
      } finally {
        setLiveReply(null);
      }
      const updated = sendBody.thread;
      const reply = sendBody.reply;
      if (sendBody.hud) setLastHud({ threadId: updated.id, hud: sendBody.hud });
      setThreads((prev) => [updated, ...prev.filter((t) => t.id !== updated.id)]);
      setActiveThreadId(updated.id);
      setPrompt("");
      if (reply?.turn_diff) {
        setSelectedDiffTurnId(reply.id);
        setDiffScope("turn");
      }
      const rootToRefresh = updated.workspace_root || activeRoot;
      if (rootToRefresh) {
        await refreshWorkspace(rootToRefresh);
      }
      // Refresh workspaces list if a worktree was just created
      if (draftWorkspaceMode === "worktree") {
        void fetch(`/v1/code/workspaces?project=${encodeURIComponent(project)}`, {
          cache: "no-store",
        })
          .then((r) => (r.ok ? r.json() : null))
          .then((b: { workspaces?: WorkspaceEntry[] } | null) => {
            if (b?.workspaces) setWorkspaces(b.workspaces);
          })
          .catch(() => {});
      }
    } catch (err) {
      if ((err as Error)?.name !== "AbortError") {
        setSendError(err instanceof Error ? err.message : "Failed to send message");
      }
      setLiveAgent(null);
    } finally {
      setSending(false);
    }
  };

  // Apply proposed edit card in `ask` mode
  const handleApplyEdit = async (turnId: string, edit: ProposedEdit) => {
    if (!activeRoot) return;
    const res = await fetch("/v1/code/file", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        project,
        root: activeRoot,
        path: edit.path,
        content: edit.content,
      }),
    });
    if (!res.ok) return;
    setAppliedEditKeys((prev) => {
      const next = new Set(prev);
      next.add(`${turnId}:${edit.path}`);
      return next;
    });
    showBanner(`Applied ${edit.path}`);
    await refreshWorkspace(activeRoot);
  };

  // Time-travel revert to before `turnId` (conversation-only or conversation + restore files)
  const handleRevertTurn = async (turnId: string, restoreFiles: boolean) => {
    if (!activeThread || reverting) return;
    setReverting(true);
    try {
      const res = await fetch(`/v1/code/threads/${encodeURIComponent(activeThread.id)}/revert`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeThread.workspace_root,
          turn_id: turnId,
          restore_files: restoreFiles,
        }),
      });
      const body = await res.json();
      if (!res.ok) {
        setSendError(body?.error || `Revert failed (${res.status})`);
        return;
      }
      const updated = body.thread as CodeThread;
      const restored: string[] = Array.isArray(body.restored_files) ? body.restored_files : [];
      setThreads((prev) => [updated, ...prev.filter((t) => t.id !== updated.id)]);
      setRevertMenuTurnId(null);
      setSelectedDiffTurnId(null);
      showBanner(
        restoreFiles && restored.length > 0
          ? `Reverted ${body.removed_turns} turn(s) & restored ${restored.length} file(s)`
          : `Reverted ${body.removed_turns} turn(s)`,
      );
      if (activeRoot) {
        await refreshWorkspace(activeRoot);
        if (openTab && restored.includes(openTab.path)) {
          await openFileInInspector(openTab.path);
        }
      }
    } finally {
      setReverting(false);
    }
  };

  // Inline File Inspector (CodeMirror 6 + Alt+K inline edit)
  const openFileInInspector = useCallback(
    async (relPath: string) => {
      if (!activeRoot) return;
      const res = await fetch(
        `/v1/code/file?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}&path=${encodeURIComponent(relPath)}`,
        { cache: "no-store" },
      );
      if (!res.ok) return;
      const body = (await res.json()) as {
        path: string;
        language: string;
        content: string;
        line_count: number;
        git_status: string | null;
        git_diff: string;
      };
      setOpenTab({
        path: body.path,
        name: body.path.split("/").pop() || body.path,
        language: body.language,
        content: body.content,
        savedContent: body.content,
        lineCount: body.line_count,
        gitStatus: body.git_status,
        gitDiff: body.git_diff || "",
      });
      setInspectorOpen(true);
      setInspectorTab("files");
      setInlineOpen(false);
      setInlineProposal(null);
    },
    [project, activeRoot],
  );

  const saveOpenTab = useCallback(
    async (path: string, overrideContent?: string): Promise<boolean> => {
      if (!activeRoot) return false;
      const content = overrideContent ?? openTab?.content;
      if (content === undefined) return false;
      const res = await fetch("/v1/code/file", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ project, root: activeRoot, path, content }),
      });
      if (!res.ok) return false;
      const body = (await res.json()) as {
        line_count: number;
        git_status: string | null;
        git_diff: string;
      };
      setOpenTab((prev) =>
        prev && prev.path === path
          ? {
              ...prev,
              content,
              savedContent: content,
              lineCount: body.line_count,
              gitStatus: body.git_status,
              gitDiff: body.git_diff || "",
            }
          : prev,
      );
      showBanner(`Saved ${path}`);
      await refreshWorkspace(activeRoot);
      return true;
    },
    [project, activeRoot, openTab, refreshWorkspace, showBanner],
  );

  const handleSubmitInlineEdit = async () => {
    if (!openTab || !activeRoot || !inlineInstruction.trim() || inlineBusy) return;
    setInlineBusy(true);
    setInlineError(null);
    try {
      const res = await fetch("/v1/code/inline-edit", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          path: openTab.path,
          selection_start_line: inlineRange.start,
          selection_end_line: inlineRange.end,
          instruction: inlineInstruction.trim(),
          file_content: openTab.content,
          provider_id: parsedModelChoice?.provider_id ?? null,
          model: parsedModelChoice?.model ?? null,
          harness_id: harnessOverride === "auto" ? null : harnessOverride,
        }),
      });
      const body = await res.json();
      if (!res.ok) throw new Error(body?.error || `Inline edit failed (${res.status})`);
      setInlineProposal(body as InlineEditProposal);
    } catch (err) {
      setInlineError(err instanceof Error ? err.message : "Inline edit failed");
    } finally {
      setInlineBusy(false);
    }
  };

  const handleAcceptInlineEdit = async () => {
    if (!inlineProposal || !openTab || inlineBusy) return;
    setInlineBusy(true);
    try {
      const ok = await saveOpenTab(openTab.path, inlineProposal.full_proposed_content);
      if (ok) {
        setInlineOpen(false);
        setInlineProposal(null);
        setInlineInstruction("");
      }
    } finally {
      setInlineBusy(false);
    }
  };

  // 1-Click Git Ship: Commit / Push / PR
  const handleGitCommit = async () => {
    const msg = commitMessage.trim();
    if (!msg || !activeRoot || gitActionBusy) return;
    setGitActionBusy(true);
    setGitActionFeedback(null);
    try {
      const res = await fetch("/v1/code/git/commit", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          message: msg,
          stage_all: true,
        }),
      });
      const body = await res.json();
      if (!res.ok) {
        setGitActionFeedback({ tone: "err", text: body?.error || `Commit failed (${res.status})` });
        return;
      }
      setCommitMessage("");
      setGitActionFeedback({
        tone: "ok",
        text: `Committed ${body.sha} on ${body.branch}`,
      });
      await refreshWorkspace(activeRoot);
    } finally {
      setGitActionBusy(false);
    }
  };

  const handleRevertHunk = useCallback(
    async (relPath: string, hunkPatch: string) => {
      if (!activeRoot) return;
      const res = await fetch("/v1/code/git/revert-hunk", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          path: relPath,
          hunk_patch: hunkPatch,
        }),
      });
      if (!res.ok) {
        const text = await res.text().catch(() => "");
        showBanner(`Could not revert hunk in ${relPath}${text ? `: ${text}` : ""}`);
        return;
      }
      showBanner(`Reverted hunk in ${relPath}`);
      await refreshWorkspace(activeRoot);
    },
    [activeRoot, project, refreshWorkspace, showBanner],
  );

  const handleGitPush = async () => {
    if (!activeRoot || gitActionBusy) return;
    setGitActionBusy(true);
    setGitActionFeedback(null);
    try {
      const res = await fetch("/v1/code/git/push", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ project, root: activeRoot, set_upstream: true }),
      });
      const body = await res.json();
      if (!res.ok) {
        setGitActionFeedback({ tone: "err", text: body?.error || `Push failed (${res.status})` });
        return;
      }
      setGitActionFeedback({
        tone: "ok",
        text: `Pushed ${body.branch} → ${body.remote}`,
      });
      await refreshWorkspace(activeRoot);
    } finally {
      setGitActionBusy(false);
    }
  };

  const handleGitPr = async (event: React.FormEvent) => {
    event.preventDefault();
    const title = prTitle.trim();
    if (!title || !activeRoot || gitActionBusy) return;
    setGitActionBusy(true);
    setGitActionFeedback(null);
    try {
      const res = await fetch("/v1/code/git/pr", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          title,
          base: prBase.trim() || null,
        }),
      });
      const body = await res.json();
      if (!res.ok) {
        setGitActionFeedback({ tone: "err", text: body?.error || `PR creation failed (${res.status})` });
        return;
      }
      setPrFormOpen(false);
      setPrTitle("");
      setGitActionFeedback({
        tone: "ok",
        text: `Opened PR: ${body.url || "created"}`,
        url: typeof body.url === "string" && body.url.startsWith("http") ? body.url : undefined,
      });
    } finally {
      setGitActionBusy(false);
    }
  };

  // Filtered sidebar groups
  const filteredThreads = useMemo(() => {
    const q = threadFilter.trim().toLowerCase();
    if (!q) return threads;
    return threads.filter(
      (t) =>
        t.title.toLowerCase().includes(q) ||
        (t.branch ?? "").toLowerCase().includes(q) ||
        t.messages.some((m) => m.content.toLowerCase().includes(q)),
    );
  }, [threads, threadFilter]);

  const pinnedThreads = useMemo(
    () => filteredThreads.filter((t) => t.pinned && t.status !== "settled"),
    [filteredThreads],
  );
  const activeThreads = useMemo(
    () => filteredThreads.filter((t) => !t.pinned && t.status !== "settled"),
    [filteredThreads],
  );
  const settledThreads = useMemo(
    () => filteredThreads.filter((t) => t.status === "settled"),
    [filteredThreads],
  );

  // Selected turn diff for `This Turn` inspector tab
  const selectedTurn = useMemo(() => {
    if (!activeThread) return null;
    if (selectedDiffTurnId) {
      return activeThread.messages.find((m) => m.id === selectedDiffTurnId) ?? null;
    }
    return [...activeThread.messages].reverse().find((m) => m.role === "assistant" && m.turn_diff) ?? null;
  }, [activeThread, selectedDiffTurnId]);

  // Helper: does reverting at `turnIndex` restore any checkpoint files?
  const checkpointCountFrom = (turnIndex: number): number => {
    if (!activeThread) return 0;
    const paths = new Set<string>();
    for (let i = turnIndex; i < activeThread.messages.length; i += 1) {
      for (const cp of activeThread.messages[i].checkpoint_files ?? []) {
        paths.add(cp.path);
      }
    }
    return paths.size;
  };

  const fileList = useMemo(
    () => treeEntries.filter((e) => !e.is_dir),
    [treeEntries],
  );

  const filteredPickerFiles = useMemo(() => {
    const q = filePickerFilter.trim().toLowerCase();
    if (!q) return fileList.slice(0, 80);
    return fileList.filter((f) => f.path.toLowerCase().includes(q)).slice(0, 80);
  }, [fileList, filePickerFilter]);

  const filteredAttachFiles = useMemo(() => {
    const q = attachSearch.trim().toLowerCase();
    if (!q) return fileList.slice(0, 30);
    return fileList.filter((f) => f.path.toLowerCase().includes(q)).slice(0, 30);
  }, [fileList, attachSearch]);

  const totalUnstagedStats = useMemo(() => {
    if (!git) return { additions: 0, deletions: 0 };
    return git.changed_files.reduce(
      (acc, f) => ({
        additions: acc.additions + f.additions,
        deletions: acc.deletions + f.deletions,
      }),
      { additions: 0, deletions: 0 },
    );
  }, [git]);

  const isHeroDraft = !liveAgent && (!activeThread || activeThread.messages.length === 0);
  const activeBranchLabel = activeThread?.branch || git?.branch || "main";
  const activeIsoMode = activeThread?.workspace_mode === "worktree" ? "worktree" : "local";

  const renderSidebarItem = (t: CodeThread) => {
    const isSelected = t.id === activeThreadId;
    const isSettled = t.status === "settled";
    const tone = isSettled ? "pass" : t.messages.length > 0 ? "accent" : "muted";
    return (
      <div
        key={t.id}
        className={`thr-nav-item ${isSelected ? "is-selected" : ""} ${isSettled ? "is-settled" : ""}`}
        data-thread-item={t.id}
      >
        <button
          type="button"
          className="thr-nav-main"
          onClick={() => setActiveThreadId(t.id)}
        >
          <span className={`thread-dot thread-dot-${tone}`} aria-hidden="true" />
          <span className="thr-nav-copy">
            <span className="thr-nav-title">{t.title}</span>
            <span className="thr-nav-sub">
              <span className={`thr-iso-tag ${t.workspace_mode === "worktree" ? "is-wt" : ""}`}>
                {t.workspace_mode === "worktree" ? "worktree" : "local"}
              </span>
              {t.branch ? <span className="mono thr-nav-branch">{t.branch}</span> : null}
              <span className="thr-nav-time">{shortTime(t.updated_at_ms)}</span>
            </span>
          </span>
        </button>
        <div className="thr-nav-actions">
          <button
            type="button"
            className={`thr-icon-btn ${t.pinned ? "is-pinned" : ""}`}
            data-thread-pin={t.id}
            title={t.pinned ? "Unpin thread" : "Pin thread"}
            aria-label={t.pinned ? "Unpin thread" : "Pin thread"}
            onClick={(e) => {
              e.stopPropagation();
              void updateThreadMeta(t.id, { pinned: !t.pinned });
            }}
          >
            <StudioIcon name="star" size={12} />
          </button>
          <button
            type="button"
            className="thr-icon-btn"
            data-thread-settle={t.id}
            title={isSettled ? "Reopen thread" : "Settle thread"}
            aria-label={isSettled ? "Reopen thread" : "Settle thread"}
            onClick={(e) => {
              e.stopPropagation();
              void handleSettleToggle(t);
            }}
          >
            <StudioIcon name={isSettled ? "undo" : "check"} size={12} />
          </button>
          <button
            type="button"
            className="thr-icon-btn is-danger"
            data-thread-delete={t.id}
            title="Delete thread"
            aria-label="Delete thread"
            onClick={(e) => {
              e.stopPropagation();
              void handleDeleteThread(t.id);
            }}
          >
            <StudioIcon name="close" size={12} />
          </button>
        </div>
      </div>
    );
  };

  return (
    <main
      className="thr-shell"
      data-surface="threads-workspace"
      data-ready={ready ? "yes" : "no"}
      data-project={project}
    >
      {/* Left Calm Thread Sidebar */}
      {sidebarOpen ? (
        <aside className="thr-sidebar" data-threads-sidebar="" aria-label="Agent threads">
          <div className="thr-sidebar-head">
            <span className="thr-sidebar-heading">Threads</span>
            <button
              type="button"
              className="btn-accent thr-new-btn"
              data-new-thread=""
              onClick={handleStartDraft}
            >
              <StudioIcon name="plus" size={11} />
              <span>New</span>
            </button>
          </div>

          <div className="thr-sidebar-search">
            <input
              type="search"
              data-thread-filter=""
              placeholder="Filter threads or branches…"
              value={threadFilter}
              onChange={(e) => setThreadFilter(e.target.value)}
            />
          </div>

          <div className="thr-sidebar-list">
            {pinnedThreads.length > 0 ? (
              <section className="thr-group" data-thread-group="pinned">
                <p className="thr-group-label">Pinned · {pinnedThreads.length}</p>
                {pinnedThreads.map(renderSidebarItem)}
              </section>
            ) : null}

            {(activeThreads.length > 0 || pinnedThreads.length === 0) ? (
              <section className="thr-group" data-thread-group="active">
                <p className="thr-group-label">Active · {activeThreads.length}</p>
                {activeThreads.length === 0 ? (
                  <div className="thr-empty-hint" data-threads-empty="">
                    <p>No threads yet.</p>
                    <button
                      type="button"
                      className="btn-accent"
                      data-threads-empty-start=""
                      onClick={focusThreadPrompt}
                    >
                      Start your first thread
                    </button>
                  </div>
                ) : (
                  activeThreads.map(renderSidebarItem)
                )}
              </section>
            ) : null}

            {settledThreads.length > 0 ? (
              <section className="thr-group" data-thread-group="settled">
                <button
                  type="button"
                  className="thr-group-toggle"
                  data-toggle-settled=""
                  onClick={() => setSettledExpanded((v) => !v)}
                >
                  <span>{settledExpanded ? "▾" : "▸"} Settled</span>
                  <span className="thr-count-pill">{settledThreads.length}</span>
                </button>
                {settledExpanded ? settledThreads.map(renderSidebarItem) : null}
              </section>
            ) : null}
          </div>

          {undoToast ? (
            <div className="thr-undo-toast" data-undo-toast="" role="status">
              <span>Settled “{undoToast.title.slice(0, 24)}”</span>
              <button
                type="button"
                className="thr-undo-btn"
                data-undo-action=""
                onClick={() => void handleUndoSettle()}
              >
                Undo
              </button>
            </div>
          ) : null}
        </aside>
      ) : null}

      {/* Center Calm Thread Stream */}
      <section className="thr-center" aria-label="Active thread">
        <header className="thr-topbar">
          <div className="thr-topbar-left">
            <button
              type="button"
              className="thr-ghost-icon"
              onClick={() => setSidebarOpen((v) => !v)}
              title="Toggle threads sidebar (Ctrl+B)"
              aria-label="Toggle threads sidebar"
            >
              <StudioIcon name="sidebar" size={14} />
            </button>

            {activeThread ? (
              editingTitle ? (
                <form
                  className="thr-title-form"
                  onSubmit={(e) => {
                    e.preventDefault();
                    const clean = titleDraft.trim();
                    setEditingTitle(false);
                    if (clean && clean !== activeThread.title) {
                      void updateThreadMeta(activeThread.id, { title: clean });
                    }
                  }}
                >
                  <input
                    data-thread-title-input=""
                    value={titleDraft}
                    autoFocus
                    onChange={(e) => setTitleDraft(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") {
                        e.preventDefault();
                        setEditingTitle(false);
                      }
                    }}
                    onBlur={() => {
                      const clean = titleDraft.trim();
                      setEditingTitle(false);
                      if (clean && clean !== activeThread.title) {
                        void updateThreadMeta(activeThread.id, { title: clean });
                      }
                    }}
                  />
                </form>
              ) : (
                <button
                  type="button"
                  className="thr-title-btn"
                  data-thread-title=""
                  title="Click to rename thread"
                  onClick={() => {
                    setTitleDraft(activeThread.title);
                    setEditingTitle(true);
                  }}
                >
                  {activeThread.title}
                </button>
              )
            ) : (
              <span className="thr-title-draft">New Thread</span>
            )}

            <span
              className={`thr-branch-inline mono ${activeIsoMode === "worktree" ? "is-wt" : ""}`}
              data-active-branch={activeBranchLabel}
              title={`${activeBranchLabel} (${activeIsoMode}) — ${activeRoot || "Primary workspace"}`}
            >
              <StudioIcon name="branch" size={12} />
              <span className="thr-branch-text">{activeBranchLabel}</span>
            </span>
          </div>

          <div className="thr-topbar-right">
            {git && git.changed_files.length > 0 ? (
              <button
                type="button"
                className="thr-stat-pill mono"
                onClick={() => {
                  setInspectorOpen(true);
                  setInspectorTab("diff");
                  setDiffScope("unstaged");
                }}
              >
                <span className="is-add">+{totalUnstagedStats.additions}</span>
                <span className="is-del">-{totalUnstagedStats.deletions}</span>
                <span className="muted">{git.changed_files.length}f</span>
              </button>
            ) : null}

            <ProjectVmPill
              project={project}
              vmState={vmState}
              onClick={() => setVmModalOpen(true)}
            />

            <div className="studio-lens-switch" role="group" aria-label="Studio lens">
              <span className="studio-lens-btn is-active">Threads</span>
              <a
                className="studio-lens-btn"
                href={codeLensHref}
                title="Switch to Split Code IDE preserving active thread & worktree (Ctrl+Shift+E)"
                onClick={(e) => {
                  if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
                  e.preventDefault();
                  navigateSpa(codeLensHref);
                }}
              >
                Code
              </a>
            </div>

            <button
              type="button"
              className={`thr-ghost-icon ${inspectorOpen ? "is-on" : ""}`}
              data-toggle-inspector=""
              title="Toggle inspector (Ctrl+J)"
              aria-label="Toggle inspector"
              onClick={() => setInspectorOpen((v) => !v)}
            >
              <StudioIcon name="inspector" size={14} />
            </button>
          </div>
        </header>

        {statusBanner ? (
          <div className="thr-floating-toast" data-thr-banner="" role="status">
            {statusBanner}
          </div>
        ) : null}

        <div className="thr-stream-scroll">
          <div className="thr-stream-column">
            {isHeroDraft ? (
              <div className="thr-hero" data-threads-hero="">
                <div className="thr-hero-mark" aria-hidden="true">
                  <span className="mark" />
                </div>
                <h1>What are we building?</h1>
                <p className="thr-hero-sub">
                  Run coding agents calmly on your local checkout or spin up an isolated Git worktree
                  with per-turn checkpoints, mid-thread model handoffs, and 1-click ship controls.
                </p>

                {/* Workspace Isolation Picker */}
                <div className="thr-draft-controls">
                  <div className="thr-draft-row">
                    <span className="thr-draft-label">Workspace</span>
                    <div className="thr-segmented" role="group" aria-label="Workspace isolation mode">
                      <button
                        type="button"
                        className={draftWorkspaceMode === "local" ? "is-active" : ""}
                        data-mode-local=""
                        onClick={() => setDraftWorkspaceMode("local")}
                      >
                        Local checkout
                      </button>
                      <button
                        type="button"
                        className={draftWorkspaceMode === "worktree" ? "is-active" : ""}
                        data-mode-worktree=""
                        onClick={() => setDraftWorkspaceMode("worktree")}
                      >
                        New Git worktree
                      </button>
                    </div>
                  </div>

                  {draftWorkspaceMode === "worktree" ? (
                    <div className="thr-draft-row">
                      <span className="thr-draft-label">Branch slug</span>
                      <input
                        className="thr-branch-input mono"
                        data-worktree-branch=""
                        placeholder="auto from prompt (e.g. fix-math-overflow)"
                        value={draftBranchName}
                        onChange={(e) => setDraftBranchName(e.target.value)}
                      />
                    </div>
                  ) : null}

                  <div className="thr-draft-row">
                    <span className="thr-draft-label">Permission</span>
                    <div className="thr-segmented" role="group" aria-label="Permission mode">
                      {PERMISSION_MODES.map((m) => (
                        <button
                          key={m.id}
                          type="button"
                          className={permissionMode === m.id ? "is-active" : ""}
                          data-perm-btn={m.id}
                          title={m.hint}
                          onClick={() => setPermissionMode(m.id)}
                        >
                          {m.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  {models.length >= 2 ? (
                    <div className="thr-draft-row thr-parallel-row">
                      <span className="thr-draft-label">Parallel Race</span>
                      <div className="thr-parallel-controls">
                        <label className="thr-switch-label">
                          <input
                            type="checkbox"
                            data-parallel-toggle=""
                            checked={parallelMode}
                            onChange={(e) => setParallelMode(e.target.checked)}
                          />
                          <span>Run same prompt across multiple models in parallel</span>
                        </label>
                        {parallelMode ? (
                          <div className="thr-parallel-models" data-parallel-models="">
                            {models.map((m) => {
                              const key = `${m.provider_id}::${m.model}`;
                              const checked = parallelKeys.includes(key);
                              return (
                                <label
                                  key={key}
                                  className={`thr-model-chip ${checked ? "is-checked" : ""}`}
                                >
                                  <input
                                    type="checkbox"
                                    data-parallel-model={m.model}
                                    checked={checked}
                                    onChange={() =>
                                      setParallelKeys((prev) =>
                                        prev.includes(key)
                                          ? prev.filter((k) => k !== key)
                                          : [...prev, key],
                                      )
                                    }
                                  />
                                  <span className="mono">{m.model}</span>
                                </label>
                              );
                            })}
                          </div>
                        ) : null}
                      </div>
                    </div>
                  ) : null}
                </div>

                <div className="thr-starters">
                  {STARTER_PROMPTS.map((starter) => (
                    <button
                      key={starter.id}
                      type="button"
                      className="thr-starter-pill"
                      data-threads-starter={starter.id}
                      title={starter.prompt}
                      onClick={() => {
                        setPrompt(starter.prompt);
                        window.requestAnimationFrame(focusThreadPrompt);
                      }}
                    >
                      {starter.label}
                    </button>
                  ))}
                </div>
              </div>
            ) : (
              <div className="thr-messages" data-thread-messages="">
                {(activeThread?.messages ?? []).map((turn, idx) => {
                  const isUser = turn.role === "user";
                  const cleanBody = isUser ? turn.content : stripEditBlocks(turn.content);
                  const diffStats = countDiffStats(turn.turn_diff);
                  const cpCount = checkpointCountFrom(idx);
                  const revertOpen = revertMenuTurnId === turn.id;

                  return (
                    <article
                      key={turn.id}
                      className={`thr-turn ${isUser ? "is-user" : "is-assistant"}`}
                      data-thread-turn={turn.role}
                      data-turn-id={turn.id}
                    >
                      {isUser ? (
                        <div className="thr-user-card">
                          <div className="thr-user-meta">
                            <span className="thr-role-label">You</span>
                            <div className="thr-user-meta-right">
                              <span className="muted thr-turn-time">{shortTime(turn.ts_ms)}</span>
                              <button
                                type="button"
                                className="thr-revert-trigger"
                                data-turn-revert={turn.id}
                                onClick={() =>
                                  setRevertMenuTurnId((cur) => (cur === turn.id ? null : turn.id))
                                }
                              >
                                ↺ Revert
                              </button>
                            </div>
                          </div>

                          <p className="thr-turn-text">{cleanBody}</p>

                          {(turn.attached_files.length > 0 || turn.include_diff) ? (
                            <div className="thr-turn-chips">
                              {turn.attached_files.map((f) => (
                                <span key={f} className="thr-ctx-chip mono">
                                  @{f}
                                </span>
                              ))}
                              {turn.include_diff ? (
                                <span className="thr-ctx-chip mono">@git-diff</span>
                              ) : null}
                            </div>
                          ) : null}

                          {revertOpen ? (
                            <div className="thr-revert-popover" data-revert-popover={turn.id}>
                              <span className="muted">Time-travel back before this turn:</span>
                              <div className="thr-revert-actions">
                                <button
                                  type="button"
                                  className="thr-revert-choice"
                                  data-revert-convo={turn.id}
                                  disabled={reverting}
                                  onClick={() => void handleRevertTurn(turn.id, false)}
                                >
                                  Conversation only
                                </button>
                                <button
                                  type="button"
                                  className="thr-revert-choice is-primary"
                                  data-revert-files={turn.id}
                                  disabled={reverting}
                                  onClick={() => void handleRevertTurn(turn.id, true)}
                                >
                                  Revert + restore files{cpCount > 0 ? ` (${cpCount})` : ""}
                                </button>
                                <button
                                  type="button"
                                  className="thr-revert-cancel"
                                  onClick={() => setRevertMenuTurnId(null)}
                                >
                                  Cancel
                                </button>
                              </div>
                            </div>
                          ) : null}
                        </div>
                      ) : (
                        <div className="thr-assistant-card">
                          <div className="thr-assistant-meta">
                            <span className="thr-model-label mono">
                              {turn.model || "assistant"}
                            </span>

                            {turn.harness_name ? (
                              <span className="thr-meta-inline">
                                <span className="thr-meta-sep" aria-hidden="true">·</span>
                                <span
                                  className="thr-harness-dot"
                                  style={{ backgroundColor: harnessAccentColor(turn.harness_accent) }}
                                  aria-hidden="true"
                                />
                                <span>{turn.harness_name}</span>
                              </span>
                            ) : null}

                            {turn.handoff_from_model ? (
                              <span className="thr-handoff-badge mono" data-turn-handoff="">
                                <StudioIcon name="handoff" size={11} />
                                <span>Handed off from {turn.handoff_from_model}</span>
                              </span>
                            ) : null}

                            {turn.auto_applied ? (
                              <span className="thr-auto-badge" data-turn-auto-applied="">
                                Auto-applied
                              </span>
                            ) : turn.permission_mode === "plan" ? (
                              <span className="thr-plan-badge">Plan</span>
                            ) : null}

                            {turn.latency_ms !== null ? (
                              <span className="muted mono thr-latency">{turn.latency_ms}ms</span>
                            ) : null}

                            {!sending && (turn.tool_calls?.length || turn.edits.length) ? (
                              <button
                                type="button"
                                className="thr-mini-btn agent-retry-turn-btn"
                                data-agent-retry-turn={turn.id}
                                title="Restore pre-turn checkpoints and re-run"
                                onClick={() => void handleRetryAgentTurn(turn.id)}
                              >
                                ↺ Retry
                              </button>
                            ) : null}
                          </div>

                          {turn.tool_calls && turn.tool_calls.length > 0 ? (
                            <AgentToolTraceList
                              traces={turn.tool_calls}
                              totalDurationMs={turn.latency_ms}
                              onOpenFile={(p) => void openFileInInspector(p)}
                              onRetryStep={
                                sending ? undefined : (step) => void handleRetryAgentTurn(turn.id, step)
                              }
                            />
                          ) : null}

                          {cleanBody ? <RichMessage text={cleanBody} /> : null}

                          {turn.turn_diff ? (
                            <button
                              type="button"
                              className={`thr-turn-diff-btn mono ${
                                selectedDiffTurnId === turn.id && inspectorTab === "diff" && diffScope === "turn"
                                  ? "is-active"
                                  : ""
                              }`}
                              data-turn-diff-btn={turn.id}
                              onClick={() => {
                                setSelectedDiffTurnId(turn.id);
                                setDiffScope("turn");
                                setInspectorTab("diff");
                                setInspectorOpen(true);
                              }}
                            >
                              <span className="is-add">+{diffStats.additions}</span>
                              <span className="is-del">-{diffStats.deletions}</span>
                              <span>View turn diff</span>
                            </button>
                          ) : null}

                          {turn.edits.length > 0 ? (
                            <div className="thr-edit-list">
                              {turn.edits.map((edit) => {
                                const editKey = `${turn.id}:${edit.path}`;
                                const applied = Boolean(turn.auto_applied) || appliedEditKeys.has(editKey);
                                return (
                                  <div key={editKey} className="thr-edit-card" data-thr-edit-card={edit.path}>
                                    <div className="thr-edit-info">
                                      <span
                                        className="code-file-dot"
                                        style={{ backgroundColor: fileAccentColor(edit.path) }}
                                        aria-hidden="true"
                                      />
                                      <span className="mono">{edit.path}</span>
                                      <span className="muted">{edit.summary}</span>
                                    </div>
                                    <div className="thr-edit-actions">
                                      <button
                                        type="button"
                                        className="thr-mini-btn"
                                        onClick={() => void openFileInInspector(edit.path)}
                                      >
                                        Open
                                      </button>
                                      {applied ? (
                                        <span className="thr-applied-tag">Applied ✓</span>
                                      ) : (
                                        <button
                                          type="button"
                                          className="btn-accent thr-mini-btn"
                                          data-apply-edit={edit.path}
                                          onClick={() => void handleApplyEdit(turn.id, edit)}
                                        >
                                          Apply
                                        </button>
                                      )}
                                    </div>
                                  </div>
                                );
                              })}
                            </div>
                          ) : null}
                        </div>
                      )}
                    </article>
                  );
                })}
                {liveAgent ? (
                  <LiveAgentRunCard
                    state={liveAgent}
                    onCancel={() => {
                      const runThread = agentRunThreadRef.current ?? activeThreadId;
                      if (runThread && liveAgent.runId) {
                        void cancelAgentRun(runThread, liveAgent.runId).then((ok) => {
                          if (!ok) {
                            agentAbortRef.current?.abort();
                            setLiveAgent(null);
                            setSending(false);
                          }
                        });
                      } else {
                        agentAbortRef.current?.abort();
                        setLiveAgent(null);
                        setSending(false);
                      }
                    }}
                    onApprovalDecision={async (decisionBody) => {
                      const runThread = agentRunThreadRef.current ?? activeThreadId;
                      if (!runThread || !liveAgent.runId) {
                        throw new Error("No active agent run");
                      }
                      await sendAgentApprovalDecision(runThread, liveAgent.runId, decisionBody);
                    }}
                    onOpenFile={(p) => void openFileInInspector(p)}
                  />
                ) : null}
                {liveReply ? (
                  <article className="thr-live-reply" data-thread-live-reply="">
                    <div className="thr-assistant-meta">
                      <span className="vm-dot is-on" aria-hidden="true" />
                      <span className="mono muted">
                        {liveReply.text ? "streaming…" : "waiting for first token…"}
                      </span>
                      <StreamHud hud={liveReply.hud} live compact />
                    </div>
                    {liveReply.text ? <RichMessage text={liveReply.text} /> : null}
                  </article>
                ) : null}
                {!liveReply && !liveAgent && lastHud && lastHud.threadId === activeThread?.id ? (
                  <div className="thr-last-hud" data-thread-last-hud="">
                    <span className="muted">Last reply</span>
                    <StreamHud hud={lastHud.hud} compact />
                  </div>
                ) : null}
                <div ref={streamEndRef} />
              </div>
            )}
          </div>
        </div>

        {/* Floating Pill Composer Dock */}
        <div className="thr-composer-wrap">
          <form className="thr-composer-pill" onSubmit={(e) => void handleSend(e)}>
            {sendError ? (
              <div className="thr-composer-error" role="alert">
                {sendError}
              </div>
            ) : null}

            {/* Context Attachment & Autonomous Agent Bar */}
            <div className="thr-attach-bar">
              <button
                type="button"
                className={`thr-chip-btn ${agentMode ? "is-on" : ""}`}
                data-thr-agent-mode=""
                title="Autonomous multi-step agent loop with codebase search, file editing & isolated VM shell execution"
                onClick={() => setAgentMode((v) => !v)}
              >
                {agentMode ? "✓ Agent (VM)" : "Agent (VM)"}
              </button>

              {agentMode ? (
                <button
                  type="button"
                  className={`thr-chip-btn ${autoCodebase ? "is-on" : ""}`}
                  data-thr-codebase=""
                  title="Auto-retrieve relevant codebase files via symbol + ripgrep ranking"
                  onClick={() => setAutoCodebase((v) => !v)}
                >
                  {autoCodebase ? "✓ @codebase" : "@codebase"}
                </button>
              ) : null}

              {agentMode ? (
                <button
                  type="button"
                  className={`thr-chip-btn agent-approval-mode-btn ${agentApprovalMode === "ask" ? "is-on" : ""}`}
                  data-thr-agent-approval-mode={agentApprovalMode}
                  title="Ask before run_command/edit_file or run automatically"
                  onClick={() =>
                    setAgentApprovalMode((m) => (m === "auto" ? "ask" : "auto"))
                  }
                >
                  {agentApprovalMode === "ask" ? "Mode: Ask" : "Mode: Auto"}
                </button>
              ) : null}

              <div className="thr-attach-popover-wrap" ref={attachRef}>
                <button
                  type="button"
                  className="thr-chip-btn"
                  data-attach-file-btn=""
                  onClick={() => setAttachMenuOpen((v) => !v)}
                >
                  + @file
                </button>
                {attachMenuOpen ? (
                  <div className="thr-attach-menu" data-attach-menu="">
                    <input
                      type="search"
                      placeholder="Search workspace files…"
                      value={attachSearch}
                      autoFocus
                      onChange={(e) => setAttachSearch(e.target.value)}
                    />
                    <div className="thr-attach-list">
                      {filteredAttachFiles.map((entry) => {
                        const picked = attachedFiles.includes(entry.path);
                        return (
                          <button
                            key={entry.path}
                            type="button"
                            className={`thr-attach-option mono ${picked ? "is-picked" : ""}`}
                            onClick={() => {
                              setAttachedFiles((prev) =>
                                prev.includes(entry.path)
                                  ? prev.filter((p) => p !== entry.path)
                                  : [...prev, entry.path].slice(0, 6),
                              );
                              setAttachMenuOpen(false);
                            }}
                          >
                            <span>{entry.path}</span>
                            {picked ? <span>✓</span> : null}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                ) : null}
              </div>

              <button
                type="button"
                className={`thr-chip-btn ${includeDiff ? "is-on" : ""}`}
                data-toggle-diff-chip=""
                onClick={() => setIncludeDiff((v) => !v)}
              >
                @git-diff
              </button>

              {attachedFiles.map((f) => (
                <span key={f} className="thr-ctx-chip mono">
                  @{f}
                  <button
                    type="button"
                    aria-label={`Remove ${f}`}
                    onClick={() => setAttachedFiles((prev) => prev.filter((x) => x !== f))}
                  >
                    ×
                  </button>
                </span>
              ))}

              {liveHarnessPreview ? (
                <span className="thr-live-harness" data-thr-live-harness="">
                  <span
                    className="thr-harness-dot"
                    style={{ backgroundColor: harnessAccentColor(liveHarnessPreview.selected.accent) }}
                    aria-hidden="true"
                  />
                  {liveHarnessPreview.selected.name} ({liveHarnessPreview.selection_mode})
                </span>
              ) : null}
            </div>

            <textarea
              className="thr-textarea"
              data-threads-prompt=""
              rows={2}
              placeholder={
                agentMode
                  ? "Give the autonomous agent a goal to search, edit, and test inside the project VM…"
                  : isHeroDraft
                    ? "Describe what to build, debug, or refactor… (Enter to send, Shift+Enter for newline)"
                    : "Follow up, switch models mid-thread, or ask for targeted edits…"
              }
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void handleSend();
                }
              }}
            />

            <div className="thr-composer-footer">
              <div className="thr-composer-controls">
                <select
                  aria-label="Model"
                  className="thr-select thr-select-model mono"
                  data-threads-model-select=""
                  value={selectedModelKey}
                  onChange={(e) => setSelectedModelKey(e.target.value)}
                >
                  {models.length === 0 ? (
                    <option value="">No LLM connected</option>
                  ) : (
                    models.map((m) => {
                      const key = `${m.provider_id}::${m.model}`;
                      return (
                        <option key={key} value={key}>
                          {m.model}
                        </option>
                      );
                    })
                  )}
                </select>

                <select
                  aria-label="Permission mode"
                  className="thr-select"
                  data-threads-perm-select=""
                  value={permissionMode}
                  onChange={(e) => {
                    const next = e.target.value as PermissionMode;
                    setPermissionMode(next);
                    if (activeThread) {
                      void updateThreadMeta(activeThread.id, { permission_mode: next });
                    }
                  }}
                >
                  {PERMISSION_MODES.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label}
                    </option>
                  ))}
                </select>

                <select
                  aria-label="Harness routing"
                  className="thr-select"
                  data-threads-harness-select=""
                  value={harnessOverride}
                  onChange={(e) => setHarnessOverride(e.target.value)}
                >
                  <option value="auto">Auto harness</option>
                  {harnesses.map((h) => (
                    <option key={h.id} value={h.id}>
                      {h.name}
                    </option>
                  ))}
                </select>
              </div>

              <button
                type="submit"
                className="btn-accent thr-send-btn"
                data-threads-send=""
                disabled={sending || !prompt.trim()}
              >
                {sending
                  ? agentMode
                    ? "Running…"
                    : "Working…"
                  : isHeroDraft && parallelMode && parallelKeys.length >= 2
                    ? `Race ${parallelKeys.length} Models`
                    : agentMode
                      ? "Run Agent"
                      : "Send"}
              </button>
            </div>
          </form>
        </div>
      </section>

      {/* Right Sliding Inspector Drawer (Diff | Files | Terminal | Preview) */}
      {inspectorOpen ? (
        <aside className="thr-inspector" data-threads-inspector="" aria-label="Workspace inspector">
          <div className="thr-inspector-tabs" data-inspector-tabs="" role="tablist">
            {(
              [
                { id: "diff", label: "Diff", count: git?.changed_files.length ?? 0 },
                { id: "files", label: "Files", count: 0 },
                { id: "terminal", label: "Terminal", count: 0 },
                { id: "preview", label: "Preview", count: 0 },
              ] as const
            ).map((tab) => (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={inspectorTab === tab.id}
                className={`thr-insp-tab ${inspectorTab === tab.id ? "is-active" : ""}`}
                data-inspector-tab={tab.id}
                onClick={() => {
                  setInspectorTab(tab.id);
                  if (tab.id === "terminal") setTerminalActivated(true);
                }}
              >
                <span>{tab.label}</span>
                {tab.count > 0 ? <span className="thr-tab-badge">{tab.count}</span> : null}
              </button>
            ))}
          </div>

          {inspectorTab === "diff" ? (
            <div className="thr-insp-body thr-diff-panel" data-inspector-panel="diff">
              <div className="thr-diff-scope-bar">
                <div className="thr-segmented" role="group" aria-label="Diff scope">
                  <button
                    type="button"
                    className={diffScope === "turn" ? "is-active" : ""}
                    data-diff-scope="turn"
                    onClick={() => setDiffScope("turn")}
                  >
                    This Turn
                  </button>
                  <button
                    type="button"
                    className={diffScope === "unstaged" ? "is-active" : ""}
                    data-diff-scope="unstaged"
                    onClick={() => setDiffScope("unstaged")}
                  >
                    All Unstaged ({git?.changed_files.length ?? 0})
                  </button>
                </div>
                <button
                  type="button"
                  className="thr-mini-btn"
                  onClick={() => activeRoot && void refreshWorkspace(activeRoot)}
                >
                  Refresh
                </button>
              </div>

              {diffScope === "unstaged" && git && git.changed_files.length > 0 ? (
                <div className="thr-changed-strip">
                  {git.changed_files.map((file) => (
                    <div key={file.path} className="thr-changed-row">
                      <button
                        type="button"
                        className="thr-changed-file mono"
                        onClick={() => void openFileInInspector(file.path)}
                      >
                        <span className="thr-git-code">{file.status}</span>
                        <span>{file.path}</span>
                      </button>
                      <span className="mono thr-changed-nums">
                        <span className="is-add">+{file.additions}</span>{" "}
                        <span className="is-del">-{file.deletions}</span>
                      </span>
                    </div>
                  ))}
                </div>
              ) : null}

              <div className="thr-diff-scroll">
                {diffScope === "turn" ? (
                  <ParsedDiffView
                    diff={selectedTurn?.turn_diff || ""}
                    dataAttr="thr"
                    emptyMessage="No file diff recorded for this turn yet. Send an Auto-Edit or Ask turn to inspect its per-turn diff."
                  />
                ) : (
                  <ParsedDiffView
                    diff={git?.diff || ""}
                    dataAttr="thr"
                    defaultPath={git?.changed_files.length === 1 ? git.changed_files[0].path : undefined}
                    onRevertHunk={handleRevertHunk}
                    emptyMessage={`Working tree on ${activeBranchLabel} is clean.`}
                  />
                )}
              </div>

              {/* 1-Click Git Ship Bar */}
              <div className="thr-git-ship" data-git-ship-bar="">
                <div className="thr-git-ship-row">
                  <input
                    className="thr-commit-input"
                    data-git-commit-msg=""
                    placeholder="Commit message…"
                    value={commitMessage}
                    onChange={(e) => setCommitMessage(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void handleGitCommit();
                      }
                    }}
                  />
                  <button
                    type="button"
                    className="btn-accent thr-ship-btn"
                    data-git-commit-btn=""
                    disabled={gitActionBusy || !commitMessage.trim()}
                    onClick={() => void handleGitCommit()}
                  >
                    Commit
                  </button>
                </div>

                <div className="thr-git-ship-actions">
                  <button
                    type="button"
                    className="thr-mini-btn"
                    data-git-push-btn=""
                    disabled={gitActionBusy}
                    onClick={() => void handleGitPush()}
                  >
                    ↑ Push {activeBranchLabel}
                  </button>
                  <button
                    type="button"
                    className="thr-mini-btn"
                    data-git-pr-btn=""
                    disabled={gitActionBusy}
                    onClick={() => {
                      setPrFormOpen((v) => !v);
                      if (!prTitle && activeThread) setPrTitle(activeThread.title);
                    }}
                  >
                    Open PR
                  </button>
                </div>

                {prFormOpen ? (
                  <form className="thr-pr-form" onSubmit={(e) => void handleGitPr(e)}>
                    <input
                      data-git-pr-title=""
                      placeholder="Pull request title…"
                      value={prTitle}
                      onChange={(e) => setPrTitle(e.target.value)}
                    />
                    <div className="thr-pr-row">
                      <input
                        className="mono"
                        placeholder="base branch (main)"
                        value={prBase}
                        onChange={(e) => setPrBase(e.target.value)}
                      />
                      <button type="submit" className="btn-accent thr-mini-btn" disabled={gitActionBusy}>
                        Create PR
                      </button>
                    </div>
                  </form>
                ) : null}

                {gitActionFeedback ? (
                  <p
                    className={`thr-git-feedback ${gitActionFeedback.tone === "err" ? "is-err" : "is-ok"}`}
                    data-git-feedback={gitActionFeedback.tone}
                  >
                    {gitActionFeedback.url ? (
                      <a href={gitActionFeedback.url} target="_blank" rel="noreferrer">
                        {gitActionFeedback.text}
                      </a>
                    ) : (
                      gitActionFeedback.text
                    )}
                  </p>
                ) : null}
              </div>
            </div>
          ) : null}

          {inspectorTab === "files" ? (
            <div className="thr-insp-body thr-files-panel" data-inspector-panel="files">
              <div className="thr-files-toolbar">
                <input
                  type="search"
                  placeholder="Open file in thread workspace…"
                  value={filePickerFilter}
                  onChange={(e) => setFilePickerFilter(e.target.value)}
                />
                {openTab ? (
                  <button
                    type="button"
                    className="btn-accent thr-mini-btn"
                    disabled={openTab.content === openTab.savedContent}
                    onClick={() => void saveOpenTab(openTab.path)}
                  >
                    Save
                  </button>
                ) : null}
              </div>

              {!openTab ? (
                <div className="thr-file-list">
                  {filteredPickerFiles.map((f) => (
                    <button
                      key={f.path}
                      type="button"
                      className="thr-file-row mono"
                      data-insp-file={f.path}
                      onClick={() => void openFileInInspector(f.path)}
                    >
                      <span
                        className="code-file-dot"
                        style={{ backgroundColor: fileAccentColor(f.name) }}
                        aria-hidden="true"
                      />
                      <span className="thr-file-path">{f.path}</span>
                      {f.git_status ? <span className="thr-git-code">{f.git_status}</span> : null}
                    </button>
                  ))}
                </div>
              ) : (
                <div className="thr-editor-wrap">
                  <div className="thr-editor-bar">
                    <span className="mono">{openTab.path}</span>
                    <div className="thr-editor-bar-actions">
                      <button
                        type="button"
                        className="thr-mini-btn"
                        onClick={() => {
                          setInlineRange({ start: 1, end: Math.min(20, openTab.lineCount) });
                          setInlineOpen(true);
                        }}
                      >
                        Inline AI
                      </button>
                      <button
                        type="button"
                        className="thr-mini-btn"
                        onClick={() => setOpenTab(null)}
                      >
                        All Files
                      </button>
                    </div>
                  </div>
                  <div className="thr-editor-host">
                    <CodeEditorPane
                      tab={openTab}
                      viewMode="code"
                      onChangeContent={(path, nextContent) =>
                        setOpenTab((prev) => (prev && prev.path === path ? { ...prev, content: nextContent } : prev))
                      }
                      onSave={(path) => void saveOpenTab(path)}
                      onOpenInlineEdit={(start, end) => {
                        setInlineRange({ start, end });
                        setInlineOpen(true);
                      }}
                      inlineOpen={inlineOpen}
                      inlineRange={inlineRange}
                      inlineInstruction={inlineInstruction}
                      inlineBusy={inlineBusy}
                      inlineError={inlineError}
                      inlineProposal={inlineProposal}
                      onInlineInstructionChange={setInlineInstruction}
                      onInlineSubmit={() => void handleSubmitInlineEdit()}
                      onInlineAccept={() => void handleAcceptInlineEdit()}
                      onInlineClose={() => {
                        setInlineOpen(false);
                        setInlineProposal(null);
                      }}
                      onCursorChange={() => {}}
                    />
                  </div>
                </div>
              )}
            </div>
          ) : null}

          {terminalActivated ? (
            <div
              className="thr-insp-body thr-term-panel"
              data-inspector-panel="terminal"
              style={{ display: inspectorTab === "terminal" ? "flex" : "none" }}
            >
              <CodeTerminalDrawer
                project={project}
                workspaceRoot={activeRoot}
                open={inspectorOpen && terminalActivated}
                onClose={() => setInspectorTab("diff")}
                externalTerminalId={vmTerminalId}
                externalLabel={vmTerminalLabel}
              />
            </div>
          ) : null}

          {inspectorTab === "preview" ? (
            <div className="thr-insp-body thr-preview-panel" data-inspector-panel="preview">
              <form
                className="thr-preview-bar"
                onSubmit={(e) => {
                  e.preventDefault();
                  setPreviewSrc(previewUrlInput.trim());
                  setPreviewReloadKey((k) => k + 1);
                }}
              >
                <input
                  className="mono"
                  data-preview-url=""
                  value={previewUrlInput}
                  onChange={(e) => setPreviewUrlInput(e.target.value)}
                  placeholder="http://localhost:3000"
                />
                <button type="submit" className="thr-mini-btn">
                  Go
                </button>
                <button
                  type="button"
                  className="thr-mini-btn"
                  onClick={() => setPreviewReloadKey((k) => k + 1)}
                >
                  ↻
                </button>
              </form>
              <iframe
                key={previewReloadKey}
                className="thr-preview-iframe"
                data-preview-iframe=""
                title="Live workspace preview"
                src={previewSrc}
              />
            </div>
          ) : null}
        </aside>
      ) : null}

      {/* Per-Project Computer (VM) Modal */}
      <ProjectVmModal
        open={vmModalOpen}
        project={project}
        activeRoot={activeRoot}
        onClose={() => setVmModalOpen(false)}
        onVmUpdated={setVmState}
        onOpenVmTerminal={(tid, backend) => {
          setVmTerminalId(tid);
          setVmTerminalLabel(`VM · ${backend}`);
          setInspectorOpen(true);
          setInspectorTab("terminal");
          setTerminalActivated(true);
        }}
        onPreviewPort={(port) => {
          const url = `http://127.0.0.1:${port}`;
          setPreviewUrlInput(url);
          setPreviewSrc(url);
          setPreviewReloadKey((k) => k + 1);
          setInspectorOpen(true);
          setInspectorTab("preview");
        }}
      />
    </main>
  );
}
