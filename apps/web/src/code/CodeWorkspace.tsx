import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { navigateSpa } from "../chrome/Shell";
import { AgentToolTraceList, LiveAgentRunCard, type LiveAgentState } from "../threads/AgentToolList";
import { liveAgentCallbacks, newLiveAgentState } from "../threads/agentRunState";
import {
  cancelAgentRun,
  runAutonomousAgentStream,
  sendAgentApprovalDecision,
} from "../threads/agentStream";
import { RichMessage } from "../threads/ThreadFormatting";
import { ProjectVmModal, ProjectVmPill, type ProjectVmResponse } from "../vm/ProjectVmModal";
import { CodeEditorPane } from "./CodeEditorPane";
import type { EditorDiagnostic } from "./CodeSyntax";
import { CodeTerminalDrawer } from "./CodeTerminalDrawer";
import { GitRail } from "./GitRail";
import {
  fileAccentColor,
  type CodeThread,
  type GitSummary,
  type InlineEditProposal,
  type LlmModelChoice,
  type OpenFileTab,
  type ProposedEdit,
  type RenameResult,
  type SearchHit,
  type SymbolReference,
  type TreeEntry,
  type WorkspaceEntry,
  type WorkspaceSymbol,
} from "./types";
import {
  fetchHarnessCatalog,
  selectHarnessForTask,
  type HarnessProfile,
  type TaskSelectionResult,
} from "../studio/types";
import { showToast } from "../chrome/Toast";

function parseQuery(search: string): {
  project: string;
  cardId: string | null;
  initialFile: string | null;
  initialThreadId: string | null;
  initialRoot: string | null;
} {
  const params = new URLSearchParams(search);
  return {
    project: params.get("project") || "jarvis",
    cardId: params.get("card") || null,
    initialFile: params.get("file") || null,
    initialThreadId: params.get("thread") || null,
    initialRoot: params.get("root") || null,
  };
}

interface TreeNode {
  entry: TreeEntry;
  children: TreeNode[];
}

function buildHierarchy(entries: TreeEntry[]): TreeNode[] {
  const byPath = new Map<string, TreeNode>();
  const roots: TreeNode[] = [];
  for (const entry of entries) {
    byPath.set(entry.path, { entry, children: [] });
  }
  for (const entry of entries) {
    const node = byPath.get(entry.path)!;
    const slash = entry.path.lastIndexOf("/");
    if (slash > 0) {
      const parent = byPath.get(entry.path.slice(0, slash));
      if (parent) {
        parent.children.push(node);
        continue;
      }
    }
    roots.push(node);
  }
  const sortNodes = (list: TreeNode[]) => {
    list.sort((a, b) => {
      if (a.entry.is_dir !== b.entry.is_dir) return a.entry.is_dir ? -1 : 1;
      return a.entry.name.toLowerCase().localeCompare(b.entry.name.toLowerCase());
    });
    for (const item of list) {
      if (item.children.length > 0) sortNodes(item.children);
    }
  };
  sortNodes(roots);
  return roots;
}

export function CodeWorkspace({ search }: { search: string }) {
  const {
    project,
    cardId: queryCardId,
    initialFile,
    initialThreadId,
    initialRoot,
  } = parseQuery(search);

  // Workspaces (worktree switching)
  const [workspaces, setWorkspaces] = useState<WorkspaceEntry[]>([]);
  const [activeRoot, setActiveRoot] = useState<string>(initialRoot || "");
  const [ready, setReady] = useState(false);

  // Left Explorer state
  const [explorerOpen, setExplorerOpen] = useState(true);
  const [explorerTab, setExplorerTab] = useState<"files" | "search" | "git" | "symbols">("files");
  const [treeEntries, setTreeEntries] = useState<TreeEntry[]>([]);
  const [expandedDirs, setExpandedDirs] = useState<Record<string, boolean>>({});
  const [explorerFilter, setExplorerFilter] = useState("");
  const [git, setGit] = useState<GitSummary | null>(null);

  // Ripgrep Search & Replace state (Ctrl+Shift+F)
  const [searchQuery, setSearchQuery] = useState("");
  const [searchCase, setSearchCase] = useState(false);
  const [searchHits, setSearchHits] = useState<SearchHit[]>([]);
  const [searchEngine, setSearchEngine] = useState("");
  const [searchBusy, setSearchBusy] = useState(false);
  const [replaceValue, setReplaceValue] = useState("");
  const [replaceNotice, setReplaceNotice] = useState<string | null>(null);

  // Workspace Symbol Index state (Ctrl+Shift+O)
  const [symbolQuery, setSymbolQuery] = useState("");
  const [symbols, setSymbols] = useState<WorkspaceSymbol[]>([]);
  const [symbolsBusy, setSymbolsBusy] = useState(false);

  // Center Editor Tabs, Diagnostics & Jump-to-Line
  const [tabs, setTabs] = useState<OpenFileTab[]>([]);
  const [activePath, setActivePath] = useState<string | null>(null);
  const [viewMode, setViewMode] = useState<"code" | "diff">("code");
  const [cursor, setCursor] = useState({ line: 1, col: 1, selStart: 1, selEnd: 1 });
  const [saveBanner, setSaveBanner] = useState<string | null>(null);
  const [activeDiagnostics, setActiveDiagnostics] = useState<EditorDiagnostic[]>([]);
  const [targetLine, setTargetLine] = useState<{ path: string; line: number; token: number } | null>(null);

  // Project Computer (VM) state
  const [vmModalOpen, setVmModalOpen] = useState(false);
  const [vmState, setVmState] = useState<ProjectVmResponse | null>(null);
  const [vmTerminalId, setVmTerminalId] = useState<string | null>(null);
  const [vmTerminalLabel, setVmTerminalLabel] = useState<string | null>(null);

  // Quick Open (Ctrl+P)
  const [quickOpen, setQuickOpen] = useState(false);
  const [quickQuery, setQuickQuery] = useState("");
  const [quickResults, setQuickResults] = useState<TreeEntry[]>([]);
  const [quickIdx, setQuickIdx] = useState(0);

  // Inline Edit (Alt+K / button)
  const [inlineOpen, setInlineOpen] = useState(false);
  const [inlineRange, setInlineRange] = useState({ start: 1, end: 1 });
  const [inlineInstruction, setInlineInstruction] = useState("");
  const [inlineBusy, setInlineBusy] = useState(false);
  const [inlineError, setInlineError] = useState<string | null>(null);
  const [inlineProposal, setInlineProposal] = useState<InlineEditProposal | null>(null);
  const [inlineStreamText, setInlineStreamText] = useState("");

  // Integrated Bottom PTY Terminal (Ctrl+`)
  const [terminalOpen, setTerminalOpen] = useState(false);

  // Right Thread-First AI Composer & Autonomous VM Agent Loop (Ctrl+I)
  const [composerOpen, setComposerOpen] = useState(true);
  const [threads, setThreads] = useState<CodeThread[]>([]);
  const [activeThreadId, setActiveThreadId] = useState<string | null>(initialThreadId);
  const [composerPrompt, setComposerPrompt] = useState("");
  const [attachedFiles, setAttachedFiles] = useState<string[]>([]);
  const [includeDiff, setIncludeDiff] = useState(false);
  const [agentMode, setAgentMode] = useState(false);
  const [agentApprovalMode, setAgentApprovalMode] = useState<"auto" | "ask">("auto");
  const [autoCodebase, setAutoCodebase] = useState(true);
  const [liveAgent, setLiveAgent] = useState<LiveAgentState | null>(null);
  const agentAbortRef = useRef<AbortController | null>(null);
  const agentRunThreadRef = useRef<string | null>(null);
  const [composerBusy, setComposerBusy] = useState(false);
  const [composerError, setComposerError] = useState<string | null>(null);
  const [appliedEditKeys, setAppliedEditKeys] = useState<Set<string>>(() => new Set());
  const [boardPromoted, setBoardPromoted] = useState<string | null>(null);

  // Connected LLMs & Harnesses
  const [models, setModels] = useState<LlmModelChoice[]>([]);
  const [selectedModelKey, setSelectedModelKey] = useState<string>("");
  const [harnesses, setHarnesses] = useState<HarnessProfile[]>([]);
  const [harnessOverride, setHarnessOverride] = useState<string>("auto");
  const [liveHarnessPreview, setLiveHarnessPreview] = useState<TaskSelectionResult | null>(null);

  const activeWorkspace = useMemo(
    () => workspaces.find((w) => w.path === activeRoot) ?? workspaces[0] ?? null,
    [workspaces, activeRoot],
  );
  const activeTab = useMemo(
    () => tabs.find((t) => t.path === activePath) ?? null,
    [tabs, activePath],
  );
  const activeThread = useMemo(
    () => threads.find((t) => t.id === activeThreadId) ?? null,
    [threads, activeThreadId],
  );

  // Load workspaces, LLMs, harnesses, VM probe, and composer threads on mount
  const loadMeta = useCallback(async () => {
    try {
      const [wsRes, llmRes, threadRes, vmRes, cat] = await Promise.all([
        fetch(`/v1/code/workspaces?project=${encodeURIComponent(project)}`, { cache: "no-store" }),
        fetch("/v1/llm/models", { cache: "no-store" }).catch(() => null),
        fetch(`/v1/code/threads?project=${encodeURIComponent(project)}`, { cache: "no-store" }).catch(
          () => null,
        ),
        fetch(`/v1/projects/${encodeURIComponent(project)}/vm`, { cache: "no-store" }).catch(
          () => null,
        ),
        fetchHarnessCatalog(project),
      ]);
      if (vmRes && vmRes.ok) {
        setVmState((await vmRes.json()) as ProjectVmResponse);
      }
      let wsList: WorkspaceEntry[] = [];
      if (wsRes.ok) {
        const wsBody = (await wsRes.json()) as { workspaces: WorkspaceEntry[] };
        wsList = wsBody.workspaces || [];
        setWorkspaces(wsList);
      }
      let pickedThread: CodeThread | null = null;
      if (threadRes && threadRes.ok) {
        const tBody = (await threadRes.json()) as { threads?: CodeThread[] };
        const list = Array.isArray(tBody.threads) ? tBody.threads : [];
        setThreads(list);
        pickedThread =
          (initialThreadId ? list.find((t) => t.id === initialThreadId) : null) ??
          list[0] ??
          null;
        setActiveThreadId((prev) => {
          if (prev && list.some((t) => t.id === prev)) return prev;
          return pickedThread?.id ?? null;
        });
      }
      if (wsList.length > 0) {
        setActiveRoot((prev) => {
          if (initialRoot && wsList.some((w) => w.path === initialRoot)) return initialRoot;
          if (prev && wsList.some((w) => w.path === prev)) return prev;
          if (queryCardId) {
            const matched = wsList.find((w) => w.card_id === queryCardId);
            if (matched) return matched.path;
          }
          if (initialThreadId && pickedThread?.workspace_root && wsList.some((w) => w.path === pickedThread!.workspace_root)) {
            return pickedThread.workspace_root;
          }
          return wsList[0]?.path || "";
        });
      }
      if (llmRes && llmRes.ok) {
        const llmBody = (await llmRes.json()) as { models?: LlmModelChoice[] };
        const list = Array.isArray(llmBody.models) ? llmBody.models : [];
        setModels(list);
        if (list.length > 0) {
          setSelectedModelKey((prev) => {
            if (prev) return prev;
            const def = list.find((m) => m.is_default) ?? list[0];
            return `${def.provider_id}::${def.model}`;
          });
        }
      }
      if (cat) {
        setHarnesses(cat.profiles);
      }
    } finally {
      setReady(true);
    }
  }, [project, queryCardId, initialThreadId, initialRoot]);

  useEffect(() => {
    void loadMeta();
  }, [loadMeta]);

  // Load file tree & git summary whenever active workspace root changes
  const refreshWorkspaceFiles = useCallback(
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
        const body = (await treeRes.json()) as { entries: TreeEntry[] };
        const entries = body.entries || [];
        setTreeEntries(entries);
        // Auto-expand top-level folders so the explorer immediately feels alive
        setExpandedDirs((prev) => {
          if (Object.keys(prev).length > 0) return prev;
          const next: Record<string, boolean> = {};
          for (const e of entries) {
            if (e.is_dir && !e.path.includes("/")) {
              if (e.name === "src" || e.name === "crates" || e.name === "apps") {
                next[e.path] = true;
              }
            }
          }
          return next;
        });
      }
      if (gitRes && gitRes.ok) {
        setGit((await gitRes.json()) as GitSummary);
      }
    },
    [project],
  );

  useEffect(() => {
    if (!activeRoot) return;
    void refreshWorkspaceFiles(activeRoot);
  }, [activeRoot, refreshWorkspaceFiles]);

  // Open a file tab
  const openFile = useCallback(
    async (relPath: string, desiredMode?: "code" | "diff") => {
      if (!activeRoot) return;
      const existing = tabs.find((t) => t.path === relPath);
      if (existing) {
        setActivePath(relPath);
        if (desiredMode) setViewMode(desiredMode);
        return;
      }
      const response = await fetch(
        `/v1/code/file?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}&path=${encodeURIComponent(relPath)}`,
        { cache: "no-store" },
      );
      if (!response.ok) return;
      const body = (await response.json()) as {
        path: string;
        language: string;
        content: string;
        line_count: number;
        git_status: string | null;
        git_diff: string;
      };
      const name = body.path.split("/").pop() || body.path;
      const nextTab: OpenFileTab = {
        path: body.path,
        name,
        language: body.language,
        content: body.content,
        savedContent: body.content,
        lineCount: body.line_count,
        gitStatus: body.git_status,
        gitDiff: body.git_diff || "",
      };
      setTabs((prev) => [...prev.filter((t) => t.path !== body.path), nextTab]);
      setActivePath(body.path);
      setViewMode(desiredMode ?? "code");
      setInlineOpen(false);
      setInlineProposal(null);
    },
    [activeRoot, project, tabs],
  );

  // Auto-open initial file (from ?file=... or README.md / first source file)
  useEffect(() => {
    if (!activeRoot || tabs.length > 0 || treeEntries.length === 0) return;
    if (initialFile) {
      void openFile(initialFile);
      return;
    }
    const preferred =
      treeEntries.find((e) => !e.is_dir && e.active_agents.length > 0) ??
      treeEntries.find((e) => !e.is_dir && e.git_status) ??
      treeEntries.find((e) => !e.is_dir && (e.path === "README.md" || e.path.endsWith(".rs") || e.path.endsWith(".tsx")));
    if (preferred) {
      void openFile(preferred.path);
    }
  }, [activeRoot, initialFile, openFile, tabs.length, treeEntries]);

  // Listen for Left Rail thread selection while on /code -> Orca worktree switch!
  useEffect(() => {
    const onSelectCard = (event: Event) => {
      const detail = (event as CustomEvent<{ cardId?: string }>).detail;
      if (!detail?.cardId) return;
      const matchedWs = workspaces.find((w) => w.card_id === detail.cardId);
      if (matchedWs && matchedWs.path !== activeRoot) {
        setActiveRoot(matchedWs.path);
        setTabs([]);
        setActivePath(null);
      }
      const touched = treeEntries.find(
        (e) => !e.is_dir && e.active_agents.some((a) => a.card_id === detail.cardId),
      );
      if (touched) {
        void openFile(touched.path);
      }
    };
    window.addEventListener("jarvis-code-select-card", onSelectCard);
    return () => window.removeEventListener("jarvis-code-select-card", onSelectCard);
  }, [activeRoot, openFile, treeEntries, workspaces]);

  // Save file to disk atomically
  const saveFile = useCallback(
    async (relPath: string, overrideContent?: string): Promise<boolean> => {
      if (!activeRoot) return false;
      const tab = tabs.find((t) => t.path === relPath);
      const contentToWrite = overrideContent ?? tab?.content;
      if (contentToWrite === undefined) return false;
      const response = await fetch("/v1/code/file", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          path: relPath,
          content: contentToWrite,
        }),
      });
      if (!response.ok) return false;
      const body = (await response.json()) as {
        line_count: number;
        git_status: string | null;
        git_diff: string;
      };
      setTabs((prev) =>
        prev.map((t) =>
          t.path === relPath
            ? {
                ...t,
                content: contentToWrite,
                savedContent: contentToWrite,
                lineCount: body.line_count,
                gitStatus: body.git_status,
                gitDiff: body.git_diff || "",
              }
            : t,
        ),
      );
      setSaveBanner(`Saved ${relPath}`);
      window.setTimeout(() => setSaveBanner(null), 2000);
      void refreshWorkspaceFiles(activeRoot);
      return true;
    },
    [activeRoot, project, refreshWorkspaceFiles, tabs],
  );

  // Revert file via git checkout
  const handleRevertFile = async (relPath: string) => {
    if (!activeRoot) return;
    const response = await fetch("/v1/code/git/revert", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ project, root: activeRoot, path: relPath }),
    });
    if (!response.ok) return;
    // Reload tab content if open
    const reread = await fetch(
      `/v1/code/file?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}&path=${encodeURIComponent(relPath)}`,
      { cache: "no-store" },
    );
    if (reread.ok) {
      const body = (await reread.json()) as {
        content: string;
        line_count: number;
        git_status: string | null;
        git_diff: string;
      };
      setTabs((prev) =>
        prev.map((t) =>
          t.path === relPath
            ? {
                ...t,
                content: body.content,
                savedContent: body.content,
                lineCount: body.line_count,
                gitStatus: body.git_status,
                gitDiff: body.git_diff || "",
              }
            : t,
        ),
      );
    }
    void refreshWorkspaceFiles(activeRoot);
  };

  // Global keyboard shortcuts inside /code: Ctrl+P (Quick Open), Ctrl+Shift+F (Search), Ctrl+Shift+O (Symbols), Ctrl+` (Terminal), Ctrl+I (Composer)
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const mod = event.metaKey || event.ctrlKey;
      const lower = event.key.toLowerCase();
      if (mod && !event.shiftKey && lower === "p") {
        event.preventDefault();
        setQuickOpen(true);
        setQuickQuery("");
        setQuickIdx(0);
      } else if (mod && event.shiftKey && lower === "f") {
        event.preventDefault();
        setExplorerOpen(true);
        setExplorerTab("search");
      } else if (mod && event.shiftKey && lower === "o") {
        event.preventDefault();
        setExplorerOpen(true);
        setExplorerTab("symbols");
      } else if (mod && event.key === "`") {
        event.preventDefault();
        setTerminalOpen((open) => !open);
      } else if (mod && !event.shiftKey && lower === "i") {
        event.preventDefault();
        setComposerOpen((open) => !open);
      } else if (event.key === "Escape" && quickOpen) {
        event.preventDefault();
        setQuickOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [quickOpen]);

  // Sub-20ms ripgrep repo search
  const runWorkspaceSearch = useCallback(
    async (query: string, caseSensitive: boolean, signal?: AbortSignal) => {
      const trimmed = query.trim();
      if (!activeRoot || !trimmed) {
        setSearchHits([]);
        setSearchEngine("");
        return;
      }
      setSearchBusy(true);
      try {
        const res = await fetch(
          `/v1/code/search?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}&q=${encodeURIComponent(trimmed)}&case_sensitive=${caseSensitive ? "true" : "false"}`,
          { cache: "no-store", signal },
        );
        if (!res.ok) return;
        const body = (await res.json()) as { hits?: SearchHit[]; engine?: string };
        setSearchHits(Array.isArray(body.hits) ? body.hits : []);
        setSearchEngine(body.engine || "ripgrep");
      } catch {
        // aborted or transient
      } finally {
        setSearchBusy(false);
      }
    },
    [activeRoot, project],
  );

  useEffect(() => {
    if (explorerTab !== "search") return;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      void runWorkspaceSearch(searchQuery, searchCase, controller.signal);
    }, 110);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [explorerTab, searchQuery, searchCase, runWorkspaceSearch]);

  const reloadOpenTabFromDisk = useCallback(
    async (relPath: string) => {
      if (!activeRoot) return;
      const reread = await fetch(
        `/v1/code/file?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}&path=${encodeURIComponent(relPath)}`,
        { cache: "no-store" },
      );
      if (!reread.ok) return;
      const body = (await reread.json()) as {
        content: string;
        line_count: number;
        git_status: string | null;
        git_diff: string;
      };
      setTabs((prev) =>
        prev.map((t) =>
          t.path === relPath
            ? {
                ...t,
                content: body.content,
                savedContent: body.content,
                lineCount: body.line_count,
                gitStatus: body.git_status,
                gitDiff: body.git_diff || "",
              }
            : t,
        ),
      );
    },
    [activeRoot, project],
  );

  const handleReplaceAll = async () => {
    const q = searchQuery.trim();
    if (!q || !activeRoot) return;
    setSearchBusy(true);
    setReplaceNotice(null);
    try {
      const res = await fetch("/v1/code/replace", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          query: q,
          replacement: replaceValue,
          case_sensitive: searchCase,
        }),
      });
      const body = (await res.json()) as {
        modified_files?: string[];
        total_replacements?: number;
        error?: string;
      };
      if (!res.ok) {
        setReplaceNotice(body.error || "Replace failed");
        return;
      }
      const modFiles = body.modified_files ?? [];
      setReplaceNotice(
        `Replaced ${body.total_replacements ?? 0} match(es) across ${modFiles.length} file(s)`,
      );
      for (const p of modFiles) {
        if (tabs.some((t) => t.path === p)) {
          await reloadOpenTabFromDisk(p);
        }
      }
      void refreshWorkspaceFiles(activeRoot);
      void runWorkspaceSearch(searchQuery, searchCase);
    } finally {
      setSearchBusy(false);
    }
  };

  // Multi-language Workspace Symbol Index
  useEffect(() => {
    if (explorerTab !== "symbols" || !activeRoot) return;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      setSymbolsBusy(true);
      void fetch(
        `/v1/code/symbols?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}&q=${encodeURIComponent(symbolQuery)}&limit=120`,
        { cache: "no-store", signal: controller.signal },
      )
        .then((res) => (res.ok ? res.json() : null))
        .then((body: { symbols?: WorkspaceSymbol[] } | null) => {
          if (body?.symbols) setSymbols(body.symbols);
        })
        .catch(() => {})
        .finally(() => setSymbolsBusy(false));
    }, 90);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [explorerTab, symbolQuery, activeRoot, project]);

  // Live file diagnostics (JSON / Python / balanced-syntax) for active buffer
  useEffect(() => {
    if (!activeTab || !activeRoot || viewMode !== "code") {
      setActiveDiagnostics([]);
      return;
    }
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      void fetch("/v1/code/lsp/diagnostics", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          path: activeTab.path,
          content: activeTab.content,
        }),
        signal: controller.signal,
      })
        .then((res) => (res.ok ? res.json() : null))
        .then((body: { diagnostics?: EditorDiagnostic[] } | null) => {
          if (body && Array.isArray(body.diagnostics)) {
            setActiveDiagnostics(body.diagnostics);
          }
        })
        .catch(() => {});
    }, 240);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [activeTab?.path, activeTab?.content, activeRoot, project, viewMode]);

  const handleJumpToLocation = useCallback(
    async (relPath: string, line: number) => {
      await openFile(relPath, "code");
      setTargetLine({ path: relPath, line, token: Date.now() });
    },
    [openFile],
  );

  const handleRevertHunk = useCallback(
    async (relPath: string, hunkPatch: string) => {
      if (!activeRoot) return;
      // P0-5: no checkpoint API covers a single hunk, so snapshot the file's on-disk
      // text before and after; Undo writes the "before" text back only if the file is
      // still exactly as the revert left it.
      const root = activeRoot;
      const readDisk = async (): Promise<string | null> => {
        try {
          const params = new URLSearchParams({ project, root, path: relPath });
          const response = await fetch(`/v1/code/file?${params.toString()}`, { cache: "no-store" });
          if (!response.ok) return null;
          const body = (await response.json()) as { content?: unknown };
          return typeof body.content === "string" ? body.content : null;
        } catch {
          return null;
        }
      };
      const before = await readDisk();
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
        showToast({ message: `Could not revert hunk in ${relPath}`, detail: text || undefined, tone: "error", kind: "hunk-revert" });
        return;
      }
      await reloadOpenTabFromDisk(relPath);
      void refreshWorkspaceFiles(root);
      setSaveBanner(`Reverted hunk in ${relPath}`);
      window.setTimeout(() => setSaveBanner(null), 2200);
      const after = await readDisk();
      const canUndo = before !== null && after !== null && before !== after;
      showToast({
        message: `Reverted hunk in ${relPath}`,
        kind: "hunk-revert",
        detail: canUndo ? undefined : "Undo unavailable: the file could not be snapshotted.",
        undo: canUndo
          ? {
              run: async () => {
                const now = await readDisk();
                if (now !== after) throw new Error("File changed since the revert; not overwriting newer edits.");
                const write = await fetch("/v1/code/file", {
                  method: "POST",
                  headers: { "content-type": "application/json" },
                  body: JSON.stringify({ project, root, path: relPath, content: before }),
                });
                if (!write.ok) throw new Error(`Restore failed (${write.status})`);
                await reloadOpenTabFromDisk(relPath);
                void refreshWorkspaceFiles(root);
                return "Hunk restored";
              },
            }
          : undefined,
      });
    },
    [activeRoot, project, reloadOpenTabFromDisk, refreshWorkspaceFiles],
  );

  // Fuzzy Quick Open fetch
  useEffect(() => {
    if (!quickOpen || !activeRoot) return;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      void fetch(
        `/v1/code/tree?project=${encodeURIComponent(project)}&root=${encodeURIComponent(activeRoot)}&q=${encodeURIComponent(quickQuery)}`,
        { signal: controller.signal },
      )
        .then((res) => (res.ok ? res.json() : null))
        .then((body: { entries?: TreeEntry[] } | null) => {
          if (body?.entries) {
            setQuickResults(body.entries.filter((e) => !e.is_dir));
            setQuickIdx(0);
          }
        })
        .catch(() => {});
    }, 60);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [quickOpen, quickQuery, activeRoot, project]);

  // Live Auto-Harness preview as user types in Composer
  useEffect(() => {
    const text = composerPrompt.trim();
    if (!composerOpen || (text.length < 3 && attachedFiles.length === 0)) {
      setLiveHarnessPreview(null);
      return;
    }
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      const paths = attachedFiles.length > 0 ? attachedFiles : activePath ? [activePath] : [];
      void selectHarnessForTask(
        project,
        {
          title: text || `Edit ${paths.join(", ")}`,
          touched_paths: paths,
          lane: "working",
          override_harness_id: harnessOverride === "auto" ? null : harnessOverride,
        },
        controller.signal,
      ).then((res) => {
        if (res) setLiveHarnessPreview(res);
      });
    }, 150);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [composerOpen, composerPrompt, attachedFiles, activePath, harnessOverride, project]);

  const parsedModelChoice = useMemo(() => {
    const [provider_id, model] = selectedModelKey.split("::");
    return provider_id && model ? { provider_id, model } : null;
  }, [selectedModelKey]);

  const handleRequestComplete = useCallback(
    async (prefix: string, suffix: string, signal?: AbortSignal): Promise<string | null> => {
      if (!activeTab) return null;
      try {
        const res = await fetch("/v1/code/complete", {
          method: "POST",
          headers: { "content-type": "application/json" },
          signal,
          body: JSON.stringify({
            project,
            path: activeTab.path,
            language: activeTab.language,
            prefix,
            suffix,
            provider_id: parsedModelChoice?.provider_id ?? null,
            model: parsedModelChoice?.model ?? null,
          }),
        });
        if (!res.ok) return null;
        const body = (await res.json()) as { completion?: string };
        return body.completion?.trim() ? body.completion : null;
      } catch {
        return null;
      }
    },
    [activeTab, project, parsedModelChoice],
  );

  const handleLookupDefinition = useCallback(
    async (
      symbol: string,
      path?: string,
      line?: number,
      column?: number,
      content?: string,
    ): Promise<WorkspaceSymbol[]> => {
      if (!activeRoot) return [];
      const res = await fetch("/v1/code/lsp/definition", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          symbol,
          current_path: path ?? activeTab?.path ?? null,
          path: path ?? activeTab?.path ?? null,
          line: line ?? null,
          column: column ?? null,
          content: content ?? null,
        }),
      });
      if (!res.ok) return [];
      const body = (await res.json()) as { definitions?: WorkspaceSymbol[] };
      return Array.isArray(body.definitions) ? body.definitions : [];
    },
    [activeRoot, activeTab?.path, project],
  );

  const handleLookupHover = useCallback(
    async (
      symbol: string,
      path?: string,
      line?: number,
      column?: number,
      content?: string,
    ): Promise<WorkspaceSymbol | null> => {
      if (!activeRoot) return null;
      const res = await fetch("/v1/code/lsp/hover", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          symbol,
          current_path: path ?? activeTab?.path ?? null,
          path: path ?? activeTab?.path ?? null,
          line: line ?? null,
          column: column ?? null,
          content: content ?? null,
        }),
      });
      if (!res.ok) return null;
      const body = (await res.json()) as { hover?: WorkspaceSymbol | null };
      return body.hover ?? null;
    },
    [activeRoot, activeTab?.path, project],
  );

  const handleLookupReferences = useCallback(
    async (
      symbol: string,
      path?: string,
      line?: number,
      column?: number,
      content?: string,
    ): Promise<{ symbol: string; references: SymbolReference[]; engine?: string }> => {
      if (!activeRoot) return { symbol, references: [] };
      const res = await fetch("/v1/code/lsp/references", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          symbol,
          current_path: path ?? activeTab?.path ?? null,
          path: path ?? activeTab?.path ?? null,
          line: line ?? null,
          column: column ?? null,
          content: content ?? null,
        }),
      });
      if (!res.ok) return { symbol, references: [] };
      const body = (await res.json()) as {
        symbol?: string;
        references?: SymbolReference[];
        engine?: string;
      };
      return {
        symbol: body.symbol || symbol,
        references: Array.isArray(body.references) ? body.references : [],
        engine: body.engine,
      };
    },
    [activeRoot, activeTab?.path, project],
  );

  const handleRenameSymbol = useCallback(
    async (
      symbol: string,
      newName: string,
      path?: string,
      line?: number,
      column?: number,
      content?: string,
    ): Promise<RenameResult | { error: string }> => {
      if (!activeRoot) return { error: "No active workspace" };
      const res = await fetch("/v1/code/lsp/rename", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot,
          symbol,
          new_name: newName,
          path: path ?? activeTab?.path ?? null,
          line: line ?? null,
          column: column ?? null,
          content: content ?? null,
          apply: true,
        }),
      });
      const body = (await res.json().catch(() => ({}))) as RenameResult & { error?: string };
      if (!res.ok) {
        return { error: body.error || `Rename failed (${res.status})` };
      }
      const touchedPaths = new Set((body.edits ?? []).map((e) => e.path));
      for (const tab of tabs) {
        if (touchedPaths.has(tab.path) || touchedPaths.size === 0) {
          await reloadOpenTabFromDisk(tab.path).catch(() => {});
        }
      }
      await refreshWorkspaceFiles(activeRoot);
      setSaveBanner(`Renamed ${body.symbol || symbol} → ${newName} (${body.total_edits} edits)`);
      window.setTimeout(() => setSaveBanner(null), 2600);
      return body;
    },
    [activeRoot, activeTab?.path, project, refreshWorkspaceFiles, reloadOpenTabFromDisk, tabs],
  );

  // Run Cmd+K / Cmd+I / Alt+K Inline AI Edit with live SSE token streaming
  const handleRunInlineEdit = async () => {
    if (!activeTab || !activeRoot || !inlineInstruction.trim()) return;
    setInlineBusy(true);
    setInlineError(null);
    setInlineProposal(null);
    setInlineStreamText("");
    try {
      const response = await fetch("/v1/code/inline-edit", {
        method: "POST",
        headers: {
          "content-type": "application/json",
          accept: "text/event-stream",
        },
        body: JSON.stringify({
          project,
          root: activeRoot,
          path: activeTab.path,
          selection_start_line: inlineRange.start,
          selection_end_line: inlineRange.end,
          instruction: inlineInstruction.trim(),
          file_content: activeTab.content,
          provider_id: parsedModelChoice?.provider_id ?? null,
          model: parsedModelChoice?.model ?? null,
          harness_id: harnessOverride === "auto" ? null : harnessOverride,
        }),
      });
      const contentType = response.headers.get("content-type") ?? "";
      if (response.ok && contentType.includes("text/event-stream") && response.body) {
        const reader = response.body.getReader();
        const decoder = new TextDecoder();
        let buffer = "";
        let acc = "";
        let doneProposal: InlineEditProposal | null = null;
        const processFrame = (frame: string) => {
          const lines = frame.split("\n");
          let evName = "message";
          const dataLines: string[] = [];
          for (const rawLine of lines) {
            const line = rawLine.trimEnd();
            if (line.startsWith("event:")) {
              evName = line.slice(6).trim();
            } else if (line.startsWith("data:")) {
              dataLines.push(line.slice(5).trimStart());
            }
          }
          if (dataLines.length === 0) return;
          const payloadStr = dataLines.join("\n");
          try {
            const parsed = JSON.parse(payloadStr) as Record<string, unknown>;
            if (evName === "delta" && typeof parsed.text === "string") {
              acc += parsed.text;
              setInlineStreamText(acc);
            } else if (evName === "done") {
              doneProposal = parsed as unknown as InlineEditProposal;
              setInlineProposal(doneProposal);
            } else if (evName === "error") {
              const msg =
                typeof parsed.error === "string" && parsed.error
                  ? parsed.error
                  : "Inline edit failed";
              throw new Error(msg);
            }
          } catch (err) {
            if (err instanceof Error && evName === "error") throw err;
          }
        };
        while (true) {
          const { value, done } = await reader.read();
          if (done) break;
          buffer += decoder.decode(value, { stream: true }).replace(/\r\n/g, "\n");
          let sepIdx = buffer.indexOf("\n\n");
          while (sepIdx >= 0) {
            const frame = buffer.slice(0, sepIdx);
            buffer = buffer.slice(sepIdx + 2);
            if (frame.trim()) processFrame(frame);
            sepIdx = buffer.indexOf("\n\n");
          }
        }
        buffer += decoder.decode().replace(/\r\n/g, "\n");
        if (buffer.trim()) processFrame(buffer);
        if (!doneProposal) {
          throw new Error("Inline edit stream ended before completion");
        }
      } else {
        const body = await response.json().catch(() => ({}));
        if (!response.ok) {
          throw new Error(body?.error || `Inline edit failed (${response.status})`);
        }
        setInlineProposal(body as InlineEditProposal);
      }
    } catch (err) {
      setInlineError(err instanceof Error ? err.message : "Inline edit failed");
    } finally {
      setInlineBusy(false);
    }
  };

  const handleAcceptInlineEdit = async () => {
    if (!inlineProposal || !activeTab || inlineBusy) return;
    const nextContent = inlineProposal.full_proposed_content;
    setInlineBusy(true);
    setInlineError(null);
    try {
      const ok = await saveFile(activeTab.path, nextContent);
      if (!ok) {
        setInlineError("Failed to save inline edit to disk");
        return;
      }
      setInlineOpen(false);
      setInlineProposal(null);
      setInlineStreamText("");
      setInlineInstruction("");
    } finally {
      setInlineBusy(false);
    }
  };

  // Create new composer thread
  const handleCreateThread = async () => {
    const response = await fetch("/v1/code/threads", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        project,
        card_id: activeWorkspace?.card_id ?? null,
        workspace_root: activeRoot || null,
      }),
    });
    if (!response.ok) return;
    const created = (await response.json()) as CodeThread;
    setThreads((prev) => [created, ...prev]);
    setActiveThreadId(created.id);
    setComposerError(null);
  };

  const runCodeAgent = useCallback(
    async ({
      tid,
      promptText,
      retryFromTurnId,
      retryFromStep,
    }: {
      tid: string;
      promptText: string;
      retryFromTurnId?: string;
      retryFromStep?: number;
    }) => {
      const controller = new AbortController();
      agentAbortRef.current = controller;
      agentRunThreadRef.current = tid;
      const editedPaths = new Set<string>();
      setLiveAgent(
        newLiveAgentState(
          vmState?.vm?.backend ?? vmState?.recommended_backend ?? null,
          agentApprovalMode,
        ),
      );
      const baseCallbacks = liveAgentCallbacks(setLiveAgent);

      await runAutonomousAgentStream(
        tid,
        {
          project,
          root: activeRoot || null,
          prompt: promptText,
          attached_files: attachedFiles,
          include_diff: includeDiff,
          auto_codebase: autoCodebase,
          provider_id: parsedModelChoice?.provider_id ?? null,
          model: parsedModelChoice?.model ?? null,
          harness_id: harnessOverride === "auto" ? null : harnessOverride,
          permission_mode: agentApprovalMode === "ask" ? "ask" : "auto_edit",
          mode: agentApprovalMode,
          ...(retryFromTurnId ? { retry_from_turn_id: retryFromTurnId } : {}),
          ...(typeof retryFromStep === "number" ? { retry_from_step: retryFromStep } : {}),
        },
        {
          ...baseCallbacks,
          onStatus: (s) => {
            if (Array.isArray(s.restored_files)) {
              for (const rf of s.restored_files) editedPaths.add(rf);
            }
            baseCallbacks.onStatus(s);
          },
          onEdit: (ed) => {
            if (ed.applied && ed.path) editedPaths.add(ed.path);
            baseCallbacks.onEdit(ed);
          },
          onDone: (done) => {
            setThreads((prev) => [done.thread, ...prev.filter((t) => t.id !== done.thread.id)]);
            setActiveThreadId(done.thread.id);
            setLiveAgent(null);
          },
          onError: (msg) => {
            setComposerError(msg);
            setLiveAgent(null);
          },
        },
        controller.signal,
      );
      agentAbortRef.current = null;
      agentRunThreadRef.current = null;
      if (activeRoot) {
        void refreshWorkspaceFiles(activeRoot);
        for (const ep of editedPaths) {
          if (tabs.some((t) => t.path === ep)) {
            await reloadOpenTabFromDisk(ep);
          }
        }
      }
    },
    [
      vmState,
      agentApprovalMode,
      project,
      activeRoot,
      attachedFiles,
      includeDiff,
      autoCodebase,
      parsedModelChoice,
      harnessOverride,
      refreshWorkspaceFiles,
      tabs,
      reloadOpenTabFromDisk,
    ],
  );

  const handleRetryComposerTurn = useCallback(
    async (turnId: string, step?: number) => {
      if (!activeThread || composerBusy) return;
      const msgs = activeThread.messages;
      const idx = msgs.findIndex((m) => m.id === turnId);
      let pairedPrompt = "";
      for (let i = idx >= 0 ? idx - 1 : msgs.length - 1; i >= 0; i -= 1) {
        if (msgs[i].role === "user") {
          pairedPrompt = msgs[i].content;
          break;
        }
      }
      setComposerBusy(true);
      setComposerError(null);
      try {
        await runCodeAgent({
          tid: activeThread.id,
          promptText: pairedPrompt,
          retryFromTurnId: turnId,
          retryFromStep: step,
        });
      } catch (err) {
        if ((err as Error)?.name !== "AbortError") {
          setComposerError(err instanceof Error ? err.message : "Retry failed");
        }
        setLiveAgent(null);
      } finally {
        setComposerBusy(false);
      }
    },
    [activeThread, composerBusy, runCodeAgent],
  );

  // Send message to composer thread (Single-shot /send OR Autonomous VM Tool Loop /agent-run SSE)
  const handleSendComposer = async (event: React.FormEvent) => {
    event.preventDefault();
    const prompt = composerPrompt.trim();
    if (!prompt || composerBusy) return;
    setComposerBusy(true);
    setComposerError(null);
    try {
      let tid = activeThreadId;
      if (!tid) {
        const res = await fetch("/v1/code/threads", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            project,
            card_id: activeWorkspace?.card_id ?? null,
            workspace_root: activeRoot || null,
          }),
        });
        if (!res.ok) throw new Error("Failed to create thread");
        const created = (await res.json()) as CodeThread;
        tid = created.id;
        setThreads((prev) => [created, ...prev]);
        setActiveThreadId(created.id);
      }

      if (agentMode) {
        setComposerPrompt("");
        await runCodeAgent({ tid, promptText: prompt });
        return;
      }

      const response = await fetch(`/v1/code/threads/${encodeURIComponent(tid)}/send`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          project,
          root: activeRoot || null,
          prompt,
          attached_files: attachedFiles,
          include_diff: includeDiff,
          provider_id: parsedModelChoice?.provider_id ?? null,
          model: parsedModelChoice?.model ?? null,
          harness_id: harnessOverride === "auto" ? null : harnessOverride,
          scrub_secrets: true,
        }),
      });
      const body = await response.json();
      if (!response.ok) {
        throw new Error(body?.error || `Composer request failed (${response.status})`);
      }
      const updated = body.thread as CodeThread;
      setThreads((prev) => [updated, ...prev.filter((t) => t.id !== updated.id)]);
      setActiveThreadId(updated.id);
      setComposerPrompt("");
    } catch (err) {
      if ((err as Error)?.name !== "AbortError") {
        setComposerError(err instanceof Error ? err.message : "Failed to send message");
      }
      setLiveAgent(null);
    } finally {
      setComposerBusy(false);
    }
  };

  // Apply a proposed edit from a Composer assistant turn directly onto disk + open tab!
  const handleApplyProposedEdit = async (turnId: string, edit: ProposedEdit) => {
    if (!activeRoot) return;
    const response = await fetch("/v1/code/file", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        project,
        root: activeRoot,
        path: edit.path,
        content: edit.content,
      }),
    });
    if (!response.ok) return;
    const body = (await response.json()) as {
      line_count: number;
      git_status: string | null;
      git_diff: string;
    };
    const key = `${turnId}:${edit.path}`;
    setAppliedEditKeys((prev) => {
      const next = new Set(prev);
      next.add(key);
      return next;
    });
    const name = edit.path.split("/").pop() || edit.path;
    setTabs((prev) => {
      const exists = prev.some((t) => t.path === edit.path);
      if (exists) {
        return prev.map((t) =>
          t.path === edit.path
            ? {
                ...t,
                content: edit.content,
                savedContent: edit.content,
                lineCount: body.line_count,
                gitStatus: body.git_status,
                gitDiff: body.git_diff || "",
              }
            : t,
        );
      }
      return [
        ...prev,
        {
          path: edit.path,
          name,
          language: "text",
          content: edit.content,
          savedContent: edit.content,
          lineCount: body.line_count,
          gitStatus: body.git_status,
          gitDiff: body.git_diff || "",
        },
      ];
    });
    setActivePath(edit.path);
    setViewMode("code");
    void refreshWorkspaceFiles(activeRoot);
  };

  // Promote active composer thread directly into a Board Idea Card
  const handlePromoteToCard = async () => {
    const title = activeThread?.title || composerPrompt.trim();
    if (!title) return;
    const cardId =
      title
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-|-$/g, "")
        .slice(0, 48) || `code-task-${Date.now()}`;
    const res = await fetch(`/v1/projects/${encodeURIComponent(project)}/commands`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ action: "idea", org_id: "local", title, card_id: cardId }),
    });
    if (res.ok) {
      setBoardPromoted(cardId);
      window.setTimeout(() => setBoardPromoted(null), 4000);
    }
  };

  const hierarchy = useMemo(() => {
    const filter = explorerFilter.trim().toLowerCase();
    if (!filter) return buildHierarchy(treeEntries);
    return treeEntries
      .filter((e) => !e.is_dir && e.path.toLowerCase().includes(filter))
      .slice(0, 120)
      .map((entry) => ({ entry, children: [] }));
  }, [treeEntries, explorerFilter]);

  const renderTree = (nodes: TreeNode[], depth = 0) =>
    nodes.map((node) => {
      const { entry } = node;
      const isExpanded = Boolean(expandedDirs[entry.path]);
      const isActive = activePath === entry.path;
      const hasAgents = entry.active_agents.length > 0;
      if (entry.is_dir) {
        return (
          <div key={entry.path}>
            <button
              type="button"
              className="code-tree-row code-tree-dir"
              style={{ paddingLeft: `${10 + depth * 12}px` }}
              onClick={() =>
                setExpandedDirs((prev) => ({ ...prev, [entry.path]: !prev[entry.path] }))
              }
            >
              <span className="code-tree-caret">{isExpanded ? "▾" : "▸"}</span>
              <span className="code-tree-name">{entry.name}</span>
            </button>
            {isExpanded ? renderTree(node.children, depth + 1) : null}
          </div>
        );
      }
      return (
        <button
          key={entry.path}
          type="button"
          className={`code-tree-row code-tree-file ${isActive ? "is-active" : ""} ${hasAgents ? "is-shimmer" : ""}`}
          data-code-file={entry.path}
          style={{ paddingLeft: `${10 + depth * 12}px` }}
          title={
            hasAgents
              ? `${entry.path} — touched by ${entry.active_agents.map((a) => a.agent_id || a.card_id).join(", ")}`
              : entry.path
          }
          onClick={() => void openFile(entry.path)}
        >
          <span
            className="code-file-dot"
            style={{ backgroundColor: fileAccentColor(entry.name) }}
            aria-hidden="true"
          />
          <span className="code-tree-name">{entry.name}</span>
          {hasAgents ? (
            <span className="code-agent-shimmer" data-agent-shimmer={entry.path}>
              {entry.active_agents[0]?.agent_id || "agent"}
            </span>
          ) : null}
          {entry.git_status ? (
            <span className={`code-git-badge git-${entry.git_status === "?" ? "u" : entry.git_status.toLowerCase()}`}>
              {entry.git_status}
            </span>
          ) : null}
        </button>
      );
    });

  const changedCount = git?.changed_files.length ?? 0;

  return (
    <main
      className="code-ide"
      data-surface="code-workspace"
      data-ready={ready ? "yes" : "no"}
      data-project={project}
    >
      {/* Top Cursor + Orca Command Bar */}
      <header className="code-topbar">
        <div className="code-topbar-left">
          <div className="code-worktree-picker">
            <span className="code-branch-icon mono" aria-hidden="true">
              ⎇
            </span>
            <select
              aria-label="Active workspace or worktree"
              data-code-workspace-select=""
              value={activeRoot}
              onChange={(event) => {
                setActiveRoot(event.target.value);
                setTabs([]);
                setActivePath(null);
              }}
            >
              {workspaces.map((ws) => (
                <option key={ws.path} value={ws.path}>
                  {ws.branch} {ws.is_main ? "· main" : ws.card_title ? `· ${ws.card_title}` : "· worktree"}
                  {ws.dirty_count > 0 ? ` (${ws.dirty_count} modified)` : ""}
                </option>
              ))}
            </select>
          </div>
          <button
            type="button"
            className="code-quick-open-trigger"
            data-open-quick-open=""
            onClick={() => {
              setQuickOpen(true);
              setQuickQuery("");
            }}
          >
            <span>Quick open file…</span>
            <kbd>Ctrl+P</kbd>
          </button>
        </div>

        <div className="code-topbar-right">
          {saveBanner ? (
            <span className="code-save-toast" data-code-saved="">
              {saveBanner}
            </span>
          ) : null}
          <ProjectVmPill
            project={project}
            vmState={vmState}
            onClick={() => setVmModalOpen(true)}
          />
          <div className="studio-lens-switch" role="group" aria-label="Studio lens">
            <a
              className="studio-lens-btn"
              href={`/threads?project=${encodeURIComponent(project)}${activeThreadId ? `&thread=${encodeURIComponent(activeThreadId)}` : ""}`}
              title="Switch to calm thread-first view preserving active thread"
              onClick={(e) => {
                if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
                e.preventDefault();
                navigateSpa(
                  `/threads?project=${encodeURIComponent(project)}${activeThreadId ? `&thread=${encodeURIComponent(activeThreadId)}` : ""}`,
                );
              }}
            >
              Threads
            </a>
            <span className="studio-lens-btn is-active">Code</span>
          </div>
          <button
            type="button"
            className={`code-toggle-pill ${explorerOpen ? "is-on" : ""}`}
            onClick={() => setExplorerOpen((o) => !o)}
          >
            Files
          </button>
          <button
            type="button"
            className={`code-toggle-pill ${inlineOpen ? "is-on" : ""}`}
            data-trigger-inline-edit=""
            disabled={!activeTab}
            onClick={() => {
              setViewMode("code");
              setInlineRange({ start: cursor.selStart, end: cursor.selEnd });
              setInlineOpen((o) => !o);
              setInlineProposal(null);
              setInlineStreamText("");
              setInlineError(null);
            }}
            title="Inline AI Edit (Alt+K)"
          >
            Inline Edit <kbd>Alt+K</kbd>
          </button>
          <button
            type="button"
            className={`code-toggle-pill ${terminalOpen ? "is-on" : ""}`}
            data-toggle-code-terminal=""
            onClick={() => setTerminalOpen((o) => !o)}
          >
            Terminal <kbd>Ctrl+`</kbd>
          </button>
          <button
            type="button"
            className={`code-toggle-pill ${composerOpen ? "is-on" : ""}`}
            data-toggle-composer=""
            onClick={() => setComposerOpen((o) => !o)}
          >
            Composer <kbd>Ctrl+I</kbd>
          </button>
        </div>
      </header>

      {/* Main 3-Pane Split */}
      <div
        className={`code-body ${explorerOpen ? "" : "no-explorer"} ${composerOpen ? "" : "no-composer"}`}
      >
        {/* Left Explorer Pane */}
        {explorerOpen ? (
          <aside className="code-explorer" data-code-explorer="">
            <div className="code-explorer-tabs">
              <button
                type="button"
                className={explorerTab === "files" ? "is-active" : ""}
                data-explorer-tab="files"
                onClick={() => setExplorerTab("files")}
              >
                Files
              </button>
              <button
                type="button"
                className={explorerTab === "search" ? "is-active" : ""}
                data-explorer-tab="search"
                title="Ripgrep Search & Replace (Ctrl+Shift+F)"
                onClick={() => setExplorerTab("search")}
              >
                Search
              </button>
              <button
                type="button"
                className={explorerTab === "git" ? "is-active" : ""}
                data-explorer-tab="git"
                onClick={() => setExplorerTab("git")}
              >
                Changes{" "}
                {changedCount > 0 ? <span className="code-count-pill">{changedCount}</span> : null}
              </button>
              <button
                type="button"
                className={explorerTab === "symbols" ? "is-active" : ""}
                data-explorer-tab="symbols"
                title="Workspace Symbols (Ctrl+Shift+O)"
                onClick={() => setExplorerTab("symbols")}
              >
                Symbols
              </button>
            </div>

            {explorerTab === "files" ? (
              <>
                <div className="code-explorer-search">
                  <input
                    type="text"
                    placeholder="Filter files…"
                    data-explorer-filter=""
                    value={explorerFilter}
                    onChange={(event) => setExplorerFilter(event.target.value)}
                  />
                </div>
                <div className="code-tree-scroll">{renderTree(hierarchy)}</div>
              </>
            ) : explorerTab === "search" ? (
              <div className="code-search-pane" data-code-search-panel="">
                <div className="code-search-inputs">
                  <div className="code-search-row">
                    <input
                      type="search"
                      placeholder="Search codebase (ripgrep)…"
                      data-code-search-input=""
                      value={searchQuery}
                      onChange={(e) => {
                        setSearchQuery(e.target.value);
                        setReplaceNotice(null);
                      }}
                    />
                    <button
                      type="button"
                      className={`code-mini-btn ${searchCase ? "is-on" : ""}`}
                      title="Match case"
                      onClick={() => setSearchCase((v) => !v)}
                    >
                      Aa
                    </button>
                  </div>
                  <div className="code-search-row">
                    <input
                      type="text"
                      placeholder="Replace with…"
                      data-code-replace-input=""
                      value={replaceValue}
                      onChange={(e) => setReplaceValue(e.target.value)}
                    />
                    <button
                      type="button"
                      className="code-mini-btn"
                      data-code-replace-run=""
                      disabled={searchBusy || !searchQuery.trim()}
                      onClick={() => void handleReplaceAll()}
                    >
                      Replace all
                    </button>
                  </div>
                  <div className="code-search-meta mono muted">
                    {searchBusy
                      ? "Searching…"
                      : searchQuery.trim()
                        ? `${searchHits.length} hit(s) · ${searchEngine || "rg"}`
                        : "Instant sub-20ms repo search"}
                  </div>
                  {replaceNotice ? (
                    <p className="code-search-notice" data-code-replace-notice="">
                      {replaceNotice}
                    </p>
                  ) : null}
                </div>
                <div className="code-search-results">
                  {searchHits.map((hit, idx) => (
                    <button
                      key={`${hit.path}:${hit.line}:${hit.column}:${idx}`}
                      type="button"
                      className="code-search-hit"
                      data-search-hit={hit.path}
                      onClick={() => void handleJumpToLocation(hit.path, hit.line)}
                    >
                      <span className="code-search-loc mono">
                        {hit.path}:{hit.line}
                      </span>
                      <span className="code-search-line mono muted">{hit.text.trim()}</span>
                    </button>
                  ))}
                </div>
              </div>
            ) : explorerTab === "symbols" ? (
              <div className="code-symbols-pane" data-code-symbols-panel="">
                <div className="code-explorer-search">
                  <input
                    type="search"
                    placeholder="Filter functions, structs, types…"
                    data-code-symbols-input=""
                    value={symbolQuery}
                    onChange={(e) => setSymbolQuery(e.target.value)}
                  />
                </div>
                <div className="code-search-meta mono muted">
                  {symbolsBusy ? "Indexing symbols…" : `${symbols.length} symbol(s)`}
                </div>
                <div className="code-search-results">
                  {symbols.map((sym, idx) => (
                    <button
                      key={`${sym.path}:${sym.line}:${sym.name}:${idx}`}
                      type="button"
                      className="code-symbol-row"
                      data-symbol-row={sym.name}
                      onClick={() => void handleJumpToLocation(sym.path, sym.line)}
                    >
                      <span className="code-symbol-kind mono">{sym.kind}</span>
                      <span className="code-symbol-name mono">{sym.name}</span>
                      <span className="code-symbol-loc mono muted">
                        {sym.path}:{sym.line}
                      </span>
                    </button>
                  ))}
                </div>
              </div>
            ) : (
              <div className="code-git-panel" data-code-git-panel="">
                <div className="code-git-head">
                  <span className="mono">{git?.branch || "—"}</span>
                  <button
                    type="button"
                    className="code-mini-btn"
                    onClick={() => void refreshWorkspaceFiles(activeRoot)}
                  >
                    Refresh
                  </button>
                </div>
                {changedCount === 0 ? (
                  <p className="muted code-git-clean">Working tree clean.</p>
                ) : (
                  <ul className="code-git-list">
                    {git?.changed_files.map((item) => (
                      <li key={item.path} data-git-changed={item.path}>
                        <button
                          type="button"
                          className="code-git-file-btn"
                          onClick={() => void openFile(item.path, "diff")}
                        >
                          <span
                            className={`code-git-badge git-${item.status === "?" ? "u" : item.status.toLowerCase()}`}
                          >
                            {item.status}
                          </span>
                          <span className="code-git-path mono" title={item.path}>
                            {item.path}
                          </span>
                          <span className="code-git-stats mono">
                            {item.additions > 0 ? <em className="add">+{item.additions}</em> : null}
                            {item.deletions > 0 ? <em className="del">-{item.deletions}</em> : null}
                          </span>
                        </button>
                        {item.status !== "?" ? (
                          <button
                            type="button"
                            className="code-mini-btn"
                            title="Revert file to HEAD"
                            data-git-revert={item.path}
                            onClick={() => void handleRevertFile(item.path)}
                          >
                            ↺
                          </button>
                        ) : null}
                      </li>
                    ))}
                  </ul>
                )}
                <GitRail
                  project={project}
                  root={activeRoot}
                  refreshSignal={git}
                  onSelectRoot={(nextRoot) => {
                    setActiveRoot(nextRoot);
                    setTabs([]);
                    setActivePath(null);
                  }}
                  onRepoChanged={async () => {
                    await loadMeta();
                    if (activeRoot) {
                      await refreshWorkspaceFiles(activeRoot);
                      for (const t of tabs) {
                        await reloadOpenTabFromDisk(t.path).catch(() => {});
                      }
                    }
                  }}
                />
              </div>
            )}
          </aside>
        ) : null}

        {/* Center Editor + Bottom PTY Stack */}
        <section className="code-center">
          {/* Open File Tabs */}
          <div className="code-tabs-bar" role="tablist">
            <div className="code-tabs-list">
              {tabs.map((tab) => {
                const dirty = tab.content !== tab.savedContent;
                const active = tab.path === activePath;
                return (
                  <div
                    key={tab.path}
                    className={`code-tab ${active ? "is-active" : ""}`}
                    data-code-tab={tab.path}
                  >
                    <button
                      type="button"
                      className="code-tab-btn"
                      onClick={() => setActivePath(tab.path)}
                    >
                      <span
                        className="code-file-dot"
                        style={{ backgroundColor: fileAccentColor(tab.name) }}
                        aria-hidden="true"
                      />
                      <span>{tab.name}</span>
                      {dirty ? (
                        <span className="code-dirty-dot" title="Unsaved changes">
                          ●
                        </span>
                      ) : null}
                    </button>
                    <button
                      type="button"
                      className="code-tab-close"
                      aria-label={`Close ${tab.name}`}
                      onClick={() => {
                        setTabs((prev) => {
                          const next = prev.filter((t) => t.path !== tab.path);
                          if (activePath === tab.path) {
                            setActivePath(next.at(-1)?.path ?? null);
                          }
                          return next;
                        });
                      }}
                    >
                      ×
                    </button>
                  </div>
                );
              })}
            </div>
            {activeTab ? (
              <div className="code-tab-controls">
                <div className="code-mode-seg">
                  <button
                    type="button"
                    className={viewMode === "code" ? "is-active" : ""}
                    data-code-view-mode="code"
                    onClick={() => setViewMode("code")}
                  >
                    Code
                  </button>
                  <button
                    type="button"
                    className={viewMode === "diff" ? "is-active" : ""}
                    data-code-view-mode="diff"
                    onClick={() => setViewMode("diff")}
                  >
                    Diff
                  </button>
                </div>
                <button
                  type="button"
                  className="code-mini-btn"
                  data-code-save=""
                  disabled={activeTab.content === activeTab.savedContent}
                  onClick={() => void saveFile(activeTab.path)}
                >
                  Save
                </button>
              </div>
            ) : null}
          </div>

          <CodeEditorPane
            tab={activeTab}
            viewMode={viewMode}
            onChangeContent={(path, nextContent) => {
              setTabs((prev) =>
                prev.map((t) => (t.path === path ? { ...t, content: nextContent } : t)),
              );
            }}
            onSave={(path) => void saveFile(path)}
            onOpenInlineEdit={(start, end) => {
              setViewMode("code");
              setInlineRange({ start, end });
              setInlineOpen(true);
              setInlineProposal(null);
              setInlineStreamText("");
              setInlineError(null);
            }}
            inlineOpen={inlineOpen}
            inlineRange={inlineRange}
            inlineInstruction={inlineInstruction}
            inlineBusy={inlineBusy}
            inlineError={inlineError}
            inlineProposal={inlineProposal}
            inlineStreamText={inlineStreamText}
            onInlineInstructionChange={setInlineInstruction}
            onInlineSubmit={() => void handleRunInlineEdit()}
            onInlineAccept={() => void handleAcceptInlineEdit()}
            onInlineClose={() => {
              setInlineOpen(false);
              setInlineProposal(null);
              setInlineStreamText("");
              setInlineError(null);
            }}
            cursor={{ line: cursor.line, col: cursor.col }}
            onCursorChange={(line, col, selStart, selEnd) =>
              setCursor({ line, col, selStart, selEnd })
            }
            diagnostics={activeDiagnostics}
            targetLine={targetLine}
            onRequestComplete={handleRequestComplete}
            onLookupDefinition={handleLookupDefinition}
            onLookupHover={handleLookupHover}
            onLookupReferences={handleLookupReferences}
            onRenameSymbol={handleRenameSymbol}
            onJumpToLocation={(p, l) => void handleJumpToLocation(p, l)}
            onRevertHunk={handleRevertHunk}
            emptyActions={{
              onQuickOpen: (query) => {
                setQuickOpen(true);
                setQuickQuery(query ?? "");
                setQuickIdx(0);
              },
              onSearch: (query) => {
                setExplorerOpen(true);
                setExplorerTab("search");
                setSearchQuery(query);
              },
            }}
          />

          <CodeTerminalDrawer
            project={project}
            workspaceRoot={activeRoot}
            open={terminalOpen}
            onClose={() => setTerminalOpen(false)}
            externalTerminalId={vmTerminalId}
            externalLabel={vmTerminalLabel}
          />
        </section>

        {/* Right Calm Thread-First AI Composer Split */}
        {composerOpen ? (
          <aside className="code-composer" data-code-composer="">
            <header className="code-composer-head">
              <div className="code-composer-thread-bar">
                <select
                  aria-label="Active composer thread"
                  data-composer-thread-select=""
                  value={activeThreadId ?? ""}
                  onChange={(event) => {
                    const nextId = event.target.value || null;
                    setActiveThreadId(nextId);
                    const picked = threads.find((t) => t.id === nextId);
                    if (
                      picked?.workspace_root &&
                      workspaces.some((w) => w.path === picked.workspace_root) &&
                      picked.workspace_root !== activeRoot
                    ) {
                      setActiveRoot(picked.workspace_root);
                      setTabs([]);
                      setActivePath(null);
                    }
                  }}
                >
                  {threads.length === 0 ? (
                    <option value="">New composer thread</option>
                  ) : null}
                  {threads.map((t) => (
                    <option key={t.id} value={t.id}>
                      {t.title} ({t.messages.length})
                    </option>
                  ))}
                </select>
                <button
                  type="button"
                  className="code-mini-btn"
                  data-composer-new-thread=""
                  onClick={() => void handleCreateThread()}
                >
                  + New
                </button>
              </div>

              {/* Live Auto-Harness Strip */}
              <div className="code-composer-harness-bar">
                <span className="code-composer-harness-label">
                  {liveHarnessPreview ? (
                    <>
                      <span
                        className={`hb-dot hb-dot-${liveHarnessPreview.selected.accent || "blue"}`}
                        aria-hidden="true"
                      />
                      <span data-composer-auto-harness={liveHarnessPreview.selected.id}>
                        {liveHarnessPreview.selection_mode === "auto" ? "Auto" : "Harness"}:{" "}
                        <strong>{liveHarnessPreview.selected.name}</strong>
                      </span>
                    </>
                  ) : (
                    <span className="muted">Auto harness</span>
                  )}
                </span>
                <select
                  aria-label="Composer harness override"
                  data-composer-harness-select=""
                  value={harnessOverride}
                  onChange={(event) => setHarnessOverride(event.target.value)}
                >
                  <option value="auto">Auto-select</option>
                  {harnesses.map((h) => (
                    <option key={h.id} value={h.id}>
                      {h.name}
                    </option>
                  ))}
                </select>
              </div>
            </header>

            <div className="code-composer-messages" data-composer-messages="">
              {!liveAgent && (!activeThread || activeThread.messages.length === 0) ? (
                <div className="code-composer-empty">
                  <p className="code-composer-empty-title">Thread-first AI Composer</p>
                  <p className="muted">
                    Ask anything across your codebase, toggle <strong>Agent (VM)</strong> for
                    autonomous multi-step tools + isolated test runs, or apply edits in one click.
                  </p>
                  {models.length === 0 ? (
                    <a
                      className="btn-accent code-connect-llm-cta"
                      href={`/models?project=${encodeURIComponent(project)}`}
                    >
                      Connect any LLM in Models &amp; LLMs →
                    </a>
                  ) : null}
                </div>
              ) : (
                <>
                  {(activeThread?.messages ?? []).map((turn) => (
                    <article
                      key={turn.id}
                      className={`code-turn code-turn-${turn.role}`}
                      data-composer-turn={turn.role}
                    >
                      <div className="code-turn-head">
                        <strong>{turn.role === "user" ? "You" : turn.model || turn.provider_name || "Jarvis"}</strong>
                        {turn.role === "assistant" && turn.harness_name ? (
                          <span className="code-turn-harness">
                            <span
                              className={`hb-dot hb-dot-${turn.harness_accent || "blue"}`}
                              aria-hidden="true"
                            />
                            {turn.harness_name}
                          </span>
                        ) : null}
                        {turn.handoff_from_model ? (
                          <span className="thr-handoff-badge mono">
                            Handed off from {turn.handoff_from_model}
                          </span>
                        ) : null}
                        {turn.latency_ms !== null ? (
                          <span className="mono muted code-turn-meta">{turn.latency_ms}ms</span>
                        ) : null}
                        {turn.role === "assistant" &&
                        !composerBusy &&
                        (turn.tool_calls?.length || turn.edits.length) ? (
                          <button
                            type="button"
                            className="code-mini-btn agent-retry-turn-btn"
                            data-agent-retry-turn={turn.id}
                            title="Restore pre-turn checkpoints and re-run"
                            onClick={() => void handleRetryComposerTurn(turn.id)}
                          >
                            ↺ Retry
                          </button>
                        ) : null}
                      </div>
                      {turn.attached_files.length > 0 || turn.include_diff ? (
                        <div className="code-turn-ctx">
                          {turn.attached_files.map((f) => (
                            <span key={f} className="code-ctx-chip mono">
                              @{f}
                            </span>
                          ))}
                          {turn.include_diff ? (
                            <span className="code-ctx-chip mono">@git-diff</span>
                          ) : null}
                        </div>
                      ) : null}
                      {turn.tool_calls && turn.tool_calls.length > 0 ? (
                        <AgentToolTraceList
                          traces={turn.tool_calls}
                          totalDurationMs={turn.latency_ms}
                          onOpenFile={(p) => void openFile(p)}
                          onRetryStep={
                            composerBusy
                              ? undefined
                              : (step) => void handleRetryComposerTurn(turn.id, step)
                          }
                        />
                      ) : null}
                      <div className="code-turn-body">
                        <RichMessage
                          text={
                            turn.edits.length > 0
                              ? turn.content.replace(/```edit:[^\n]*\n[\s\S]*?```/g, "").trim()
                              : turn.content
                          }
                        />
                      </div>
                      {turn.edits.length > 0 ? (
                        <div className="code-turn-edits">
                          {turn.edits.map((edit) => {
                            const key = `${turn.id}:${edit.path}`;
                            const applied = Boolean(turn.auto_applied) || appliedEditKeys.has(key);
                            return (
                              <div
                                key={key}
                                className="code-edit-card"
                                data-proposed-edit={edit.path}
                              >
                                <div className="code-edit-card-head">
                                  <span className="mono">{edit.path}</span>
                                  <span className="muted">{edit.summary}</span>
                                </div>
                                <div className="code-edit-card-actions">
                                  <button
                                    type="button"
                                    className="btn-pass"
                                    data-apply-edit={edit.path}
                                    onClick={() => void handleApplyProposedEdit(turn.id, edit)}
                                  >
                                    {applied ? "Applied ✓" : "Apply to File"}
                                  </button>
                                  <button
                                    type="button"
                                    className="code-mini-btn"
                                    onClick={() => void openFile(edit.path)}
                                  >
                                    Open
                                  </button>
                                </div>
                              </div>
                            );
                          })}
                        </div>
                      ) : null}
                    </article>
                  ))}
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
                              setComposerBusy(false);
                            }
                          });
                        } else {
                          agentAbortRef.current?.abort();
                          setLiveAgent(null);
                          setComposerBusy(false);
                        }
                      }}
                      onApprovalDecision={async (decisionBody) => {
                        const runThread = agentRunThreadRef.current ?? activeThreadId;
                        if (!runThread || !liveAgent.runId) {
                          throw new Error("No active agent run");
                        }
                        await sendAgentApprovalDecision(runThread, liveAgent.runId, decisionBody);
                      }}
                      onOpenFile={(p) => void openFile(p)}
                    />
                  ) : null}
                </>
              )}
            </div>

            <form
              className="code-composer-dock"
              onSubmit={(event) => void handleSendComposer(event)}
            >
              {/* Context Attachment & Autonomous Agent Mode Pills */}
              <div className="code-composer-ctx-row">
                <button
                  type="button"
                  className={`code-ctx-add ${agentMode ? "is-on" : ""}`}
                  data-composer-agent-mode=""
                  title="Autonomous multi-step agent loop with codebase tools & isolated VM command execution"
                  onClick={() => setAgentMode((v) => !v)}
                >
                  {agentMode ? "✓ Agent (VM)" : "Agent (VM)"}
                </button>
                {agentMode ? (
                  <button
                    type="button"
                    className={`code-ctx-add ${autoCodebase ? "is-on" : ""}`}
                    data-composer-codebase=""
                    title="Auto-retrieve relevant codebase files via symbol + ripgrep ranking"
                    onClick={() => setAutoCodebase((v) => !v)}
                  >
                    {autoCodebase ? "✓ @codebase" : "+ @codebase"}
                  </button>
                ) : null}
                {agentMode ? (
                  <button
                    type="button"
                    className={`code-ctx-add agent-approval-mode-btn ${agentApprovalMode === "ask" ? "is-on" : ""}`}
                    data-code-agent-approval-mode={agentApprovalMode}
                    title="Ask before run_command/edit_file or run automatically"
                    onClick={() =>
                      setAgentApprovalMode((m) => (m === "auto" ? "ask" : "auto"))
                    }
                  >
                    {agentApprovalMode === "ask" ? "Mode: Ask" : "Mode: Auto"}
                  </button>
                ) : null}
                {activeTab && !attachedFiles.includes(activeTab.path) ? (
                  <button
                    type="button"
                    className="code-ctx-add"
                    data-attach-active-file=""
                    onClick={() => setAttachedFiles((prev) => [...prev, activeTab.path])}
                  >
                    + @{activeTab.name}
                  </button>
                ) : null}
                <button
                  type="button"
                  className={`code-ctx-add ${includeDiff ? "is-on" : ""}`}
                  data-attach-git-diff=""
                  onClick={() => setIncludeDiff((v) => !v)}
                >
                  {includeDiff ? "✓ @git-diff" : "+ @git-diff"}
                </button>
                {attachedFiles.map((file) => (
                  <span key={file} className="code-ctx-chip mono">
                    @{file.split("/").pop()}
                    <button
                      type="button"
                      aria-label={`Detach ${file}`}
                      onClick={() =>
                        setAttachedFiles((prev) => prev.filter((item) => item !== file))
                      }
                    >
                      ×
                    </button>
                  </span>
                ))}
              </div>

              {composerError ? (
                <p className="code-inline-err" data-composer-error="">
                  {composerError}
                </p>
              ) : null}

              <textarea
                rows={3}
                data-composer-input=""
                placeholder={
                  agentMode
                    ? "Give the autonomous agent a task to search, edit, and verify in the project VM…"
                    : "Ask Jarvis to explain, fix, or edit files… (Enter to send, Shift+Enter for newline)"
                }
                value={composerPrompt}
                onChange={(event) => setComposerPrompt(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !event.shiftKey) {
                    event.preventDefault();
                    void handleSendComposer(event);
                  }
                }}
              />

              <div className="code-composer-foot">
                <select
                  aria-label="Connected LLM model"
                  data-composer-model-select=""
                  value={selectedModelKey}
                  onChange={(event) => setSelectedModelKey(event.target.value)}
                >
                  {models.length === 0 ? (
                    <option value="">No LLM connected</option>
                  ) : null}
                  {models.map((m) => (
                    <option key={`${m.provider_id}::${m.model}`} value={`${m.provider_id}::${m.model}`}>
                      {m.model}
                    </option>
                  ))}
                </select>
                <div className="code-composer-foot-actions">
                  <button
                    type="button"
                    className="code-mini-btn"
                    title="Promote this thread into a Board card"
                    data-promote-to-card=""
                    onClick={() => void handlePromoteToCard()}
                  >
                    {boardPromoted ? "On Board ✓" : "+ Card"}
                  </button>
                  <button
                    type="submit"
                    className="btn-accent"
                    data-composer-send=""
                    disabled={composerBusy || !composerPrompt.trim()}
                  >
                    {composerBusy ? (agentMode ? "Running…" : "Thinking…") : agentMode ? "Run Agent" : "Send"}
                  </button>
                </div>
              </div>
            </form>
          </aside>
        ) : null}
      </div>

      {/* Fuzzy Quick Open Modal (Ctrl+P) */}
      {quickOpen ? (
        <div
          className="code-quick-backdrop"
          data-quick-open=""
          onClick={() => setQuickOpen(false)}
        >
          <div className="code-quick-modal" onClick={(event) => event.stopPropagation()}>
            <input
              autoFocus
              type="text"
              data-quick-open-input=""
              placeholder="Jump to file by fuzzy name (e.g. llm.rs, BoardPage, styles)…"
              value={quickQuery}
              onChange={(event) => setQuickQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "ArrowDown") {
                  event.preventDefault();
                  setQuickIdx((i) => Math.min(quickResults.length - 1, i + 1));
                } else if (event.key === "ArrowUp") {
                  event.preventDefault();
                  setQuickIdx((i) => Math.max(0, i - 1));
                } else if (event.key === "Enter" && quickResults[quickIdx]) {
                  event.preventDefault();
                  void openFile(quickResults[quickIdx].path);
                  setQuickOpen(false);
                } else if (event.key === "Escape") {
                  event.preventDefault();
                  setQuickOpen(false);
                }
              }}
            />
            <ul className="code-quick-list">
              {quickResults.slice(0, 14).map((entry, idx) => (
                <li key={entry.path}>
                  <button
                    type="button"
                    className={idx === quickIdx ? "is-active" : ""}
                    data-quick-result={entry.path}
                    onClick={() => {
                      void openFile(entry.path);
                      setQuickOpen(false);
                    }}
                  >
                    <span
                      className="code-file-dot"
                      style={{ backgroundColor: fileAccentColor(entry.name) }}
                      aria-hidden="true"
                    />
                    <span className="code-quick-name">{entry.name}</span>
                    <span className="code-quick-path mono muted">{entry.path}</span>
                  </button>
                </li>
              ))}
              {quickResults.length === 0 ? (
                <li className="muted code-quick-empty">No matching files</li>
              ) : null}
            </ul>
          </div>
        </div>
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
          setTerminalOpen(true);
        }}
      />
    </main>
  );
}
