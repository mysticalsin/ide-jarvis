import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import type { StageNode } from "./types";
import {
  blankWorkflow,
  type Fault,
  type LibraryEntry,
  type OpResult,
  type PaletteAgent,
  type TemplateInfo,
  type Workflow,
  type WorkflowEdge,
  type WorkflowNode,
} from "./workflow";

interface WorkflowPanelProps {
  project: string;
  stages: StageNode[];
}

interface SavedWorkflowSummary {
  name: string;
  version: number;
  template: string;
  template_id: string;
}

interface WireDraft {
  fromId: string;
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

interface NodeDragState {
  id: string;
  startClientX: number;
  startClientY: number;
  originX: number;
  originY: number;
  x: number;
  y: number;
  moved: boolean;
}

const FLOW_KINDS = ["success", "failure", "wait", "loop"] as const;
const NODE_WIDTH = 166;
const NODE_HEIGHT = 82;
const STAGE_PAD_X = 20;

function liveFor(lane: string | null, stages: StageNode[]) {
  if (!lane) return { state: "idle", source: "unbound", elapsed: 0 };
  const stage = stages.find((item) => item.id === lane);
  if (!stage) return { state: "idle", source: "unbound", elapsed: 0 };
  return { state: stage.state, source: "event_log", elapsed: stage.elapsed_ms };
}

function splitList(value: string): string[] {
  return value
    .split(",")
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

function nextSlot(nodes: WorkflowNode[]): { x: number; y: number } {
  for (let row = 0; row < 12; row++) {
    for (let col = 0; col < 4; col++) {
      const x = col * 204;
      const y = 40 + row * 124;
      const collides = nodes.some(
        (node) =>
          Math.abs(node.x - x) < NODE_WIDTH + 14 && Math.abs(node.y - y) < NODE_HEIGHT + 16,
      );
      if (!collides) return { x, y };
    }
  }
  return { x: 24, y: 40 + nodes.length * 40 };
}

function kindBadge(kind: string): string {
  switch (kind) {
    case "human_approval":
      return "approval";
    case "memory_read":
      return "mem read";
    case "memory_write":
      return "mem write";
    case "lesson_capture":
      return "lesson";
    default:
      return kind;
  }
}

function edgeGeometry(from: WorkflowNode, to: WorkflowNode, kind: string) {
  const x1 = from.x + STAGE_PAD_X + NODE_WIDTH;
  const y1 = from.y + NODE_HEIGHT / 2;
  const x2 = to.x + STAGE_PAD_X;
  const y2 = to.y + NODE_HEIGHT / 2;
  const dx = x2 - x1;

  if (dx >= 8) {
    const bend = Math.max(18, Math.min(110, dx * 0.48));
    const path = `M ${x1} ${y1} C ${x1 + bend} ${y1}, ${x2 - bend} ${y2}, ${x2} ${y2}`;
    return {
      path,
      labelX: (x1 + x2) / 2,
      labelY: (y1 + y2) / 2 - 12,
      showLabel: kind !== "success" || dx >= 64,
    };
  }

  // Vertical/downward branch (e.g. Gate -> Loop below) gets a clean side-exit curve.
  if (to.y > from.y + 40 && Math.abs(to.x - from.x) < 120) {
    const path = `M ${x1} ${y1} C ${x1 + 44} ${y1}, ${x2 - 44} ${y2}, ${x2} ${y2}`;
    return {
      path,
      labelX: (x1 + x2) / 2,
      labelY: (y1 + y2) / 2,
      showLabel: true,
    };
  }

  // Back-edge loop: route cleanly underneath so return wires stay inside default canvas view.
  const drop = kind === "loop" ? 40 : 34;
  const midY = Math.max(from.y, to.y) + NODE_HEIGHT + drop;
  const c1x = x1 + 42;
  const c2x = x2 - 42;
  const path = `M ${x1} ${y1} C ${c1x} ${midY}, ${c2x} ${midY}, ${x2} ${y2}`;
  return {
    path,
    labelX: (x1 + x2) / 2,
    labelY: midY - 12,
    showLabel: true,
  };
}

function autoLayoutPositions(workflow: Workflow): Array<{ id: string; x: number; y: number }> {
  const inDegree = new Map<string, number>();
  const outgoing = new Map<string, string[]>();
  for (const node of workflow.nodes) {
    inDegree.set(node.id, 0);
    outgoing.set(node.id, []);
  }
  for (const edge of workflow.edges) {
    if (edge.kind === "loop" || edge.kind === "failure") continue;
    if (!inDegree.has(edge.from) || !inDegree.has(edge.to)) continue;
    outgoing.get(edge.from)?.push(edge.to);
    inDegree.set(edge.to, (inDegree.get(edge.to) ?? 0) + 1);
  }
  const layer = new Map<string, number>();
  const queue: string[] = [];
  for (const node of workflow.nodes) {
    if ((inDegree.get(node.id) ?? 0) === 0) {
      layer.set(node.id, 0);
      queue.push(node.id);
    }
  }
  while (queue.length > 0) {
    const id = queue.shift();
    if (!id) break;
    const base = layer.get(id) ?? 0;
    for (const target of outgoing.get(id) ?? []) {
      const nextLayer = base + 1;
      if ((layer.get(target) ?? -1) < nextLayer) {
        layer.set(target, nextLayer);
      }
      const remaining = (inDegree.get(target) ?? 1) - 1;
      inDegree.set(target, remaining);
      if (remaining === 0) queue.push(target);
    }
  }
  const buckets = new Map<number, WorkflowNode[]>();
  for (const node of workflow.nodes) {
    const col = node.kind === "loop" ? 2 : (layer.get(node.id) ?? 0);
    const list = buckets.get(col) ?? [];
    list.push(node);
    buckets.set(col, list);
  }
  const out: Array<{ id: string; x: number; y: number }> = [];
  for (const [col, list] of buckets.entries()) {
    list.forEach((node, row) => {
      out.push({
        id: node.id,
        x: 32 + col * 214,
        y: 36 + row * 124,
      });
    });
  }
  return out;
}

export function WorkflowPanel({ project, stages }: WorkflowPanelProps) {
  const [name, setName] = useState("factory-graph");
  const [workflow, setWorkflow] = useState<Workflow | null>(null);
  const [savedList, setSavedList] = useState<SavedWorkflowSummary[]>([]);
  const [templates, setTemplates] = useState<TemplateInfo[]>([]);
  const [agents, setAgents] = useState<PaletteAgent[]>([]);
  const [connectedModels, setConnectedModels] = useState<Array<{ model: string; provider_name: string }>>([]);
  const [query, setQuery] = useState("");
  const [entries, setEntries] = useState<LibraryEntry[]>([]);
  const [picked, setPicked] = useState<string[]>([]);
  const [editorId, setEditorId] = useState<string | null>(null);
  const [clipboard, setClipboard] = useState<OpResult["clipboard"]>(null);
  const [draftName, setDraftName] = useState("");
  const [draftPrompt, setDraftPrompt] = useState("");
  const [draftModel, setDraftModel] = useState("");
  const [draftSkills, setDraftSkills] = useState("");
  const [draftTools, setDraftTools] = useState("");
  const [fromId, setFromId] = useState("");
  const [toId, setToId] = useState("");
  const [edgeKind, setEdgeKind] = useState<string>("success");
  const [groupName, setGroupName] = useState("Group");
  const [sendTo, setSendTo] = useState("");
  const [earlier, setEarlier] = useState<string[]>([]);
  const [faults, setFaults] = useState<Fault[]>([]);
  const [validated, setValidated] = useState(false);
  const [validateOk, setValidateOk] = useState(false);
  const [savedVersion, setSavedVersion] = useState<number | null>(null);
  const [savedPath, setSavedPath] = useState("");
  const [runLabel, setRunLabel] = useState("");
  const [runExecuted, setRunExecuted] = useState<boolean | null>(null);
  const [runReason, setRunReason] = useState("");
  const [planAction, setPlanAction] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const [draggingNode, setDraggingNode] = useState<NodeDragState | null>(null);
  const [wireDraft, setWireDraft] = useState<WireDraft | null>(null);
  const [hoverPortIn, setHoverPortIn] = useState<string | null>(null);
  const [canvasDropOver, setCanvasDropOver] = useState(false);

  const stageRef = useRef<HTMLDivElement>(null);
  const viewportRef = useRef<HTMLDivElement>(null);

  const loadWorkflowByName = useCallback(
    async (workflowName: string) => {
      try {
        const loaded = await fetch(
          `/v1/projects/${encodeURIComponent(project)}/workflows/${encodeURIComponent(workflowName)}`,
        );
        if (!loaded.ok) return;
        const stored = (await loaded.json()) as { workflow: Workflow; version: number; path: string };
        setWorkflow(stored.workflow);
        setName(stored.workflow.name);
        setSavedVersion(stored.version);
        setSavedPath(stored.path);
        setPicked([]);
        setFaults([]);
        setValidated(false);
        setError(null);
      } catch (err) {
        setError(err instanceof Error ? err.message : "workflow load failed");
      }
    },
    [project],
  );

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [templateRes, agentRes, listRes, modelsRes] = await Promise.all([
          fetch("/v1/workflow-templates"),
          fetch(`/v1/canvas-agents?org_id=amaris&project_id=${encodeURIComponent(project)}`),
          fetch(`/v1/projects/${encodeURIComponent(project)}/workflows`),
          fetch("/v1/llm/models"),
        ]);
        if (cancelled) return;
        if (templateRes.ok) {
          const body = (await templateRes.json()) as { templates: TemplateInfo[] };
          setTemplates(body.templates);
        }
        if (agentRes.ok) {
          const body = (await agentRes.json()) as { agents: PaletteAgent[] };
          setAgents(body.agents);
        }
        if (modelsRes.ok) {
          const body = (await modelsRes.json()) as {
            models?: Array<{ model: string; provider_name: string }>;
          };
          setConnectedModels(body.models ?? []);
        }
        if (listRes.ok) {
          const body = (await listRes.json()) as { workflows: SavedWorkflowSummary[] };
          setSavedList(body.workflows ?? []);
          if (body.workflows.some((item) => item.name === "factory-graph")) {
            const loaded = await fetch(
              `/v1/projects/${encodeURIComponent(project)}/workflows/factory-graph`,
            );
            if (loaded.ok && !cancelled) {
              const stored = (await loaded.json()) as { workflow: Workflow; version: number; path: string };
              setWorkflow(stored.workflow);
              setName(stored.workflow.name);
              setSavedVersion(stored.version);
              setSavedPath(stored.path);
            }
          }
        }
      } catch (err) {
        if (!cancelled) setError(err instanceof Error ? err.message : "workflow catalog failed");
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [project]);

  useEffect(() => {
    let cancelled = false;
    void fetch(`/v1/node-library?q=${encodeURIComponent(query)}`)
      .then(async (response) => {
        if (!response.ok || cancelled) return;
        const body = (await response.json()) as { entries: LibraryEntry[] };
        if (!cancelled) setEntries(body.entries);
      })
      .catch(() => {
        if (!cancelled) setEntries([]);
      });
    return () => {
      cancelled = true;
    };
  }, [query]);

  const editor = workflow?.nodes.find((node) => node.id === editorId) ?? null;

  useEffect(() => {
    if (!editor) return;
    setDraftName(editor.name);
    setDraftPrompt(editor.role_prompt);
    setDraftModel(editor.model);
    setDraftSkills(editor.skills.join(", "));
    setDraftTools(editor.tools.join(", "));
  }, [editor]);

  const operate = useCallback(
    async (action: Record<string, unknown>, baseOverride?: Workflow): Promise<OpResult | null> => {
      const response = await fetch("/v1/workflow-ops", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ workflow: baseOverride ?? workflow ?? blankWorkflow(name), action }),
      });
      const body = (await response.json()) as OpResult;
      if (!response.ok) {
        setError(body.error ?? "workflow edit failed");
        if (body.fault) setFaults([body.fault]);
        return null;
      }
      setWorkflow(body.workflow);
      setError(null);
      if (action.op === "from_template") {
        setPicked([]);
        setClipboard(null);
        setFaults([]);
        setValidated(false);
        setValidateOk(false);
      }
      if (action.op === "remove_node" && action.id === editorId) {
        setEditorId(null);
      }
      if (body.added_id && action.op !== "connect") setEditorId(body.added_id);
      if (body.clipboard) setClipboard(body.clipboard);
      if (action.op === "earlier") setEarlier(body.earlier);
      return body;
    },
    [editorId, name, workflow],
  );

  // Convert client viewport pointer coordinates into 2D stage space.
  const clientToStage = useCallback(
    (clientX: number, clientY: number) => {
      const stage = stageRef.current;
      if (!stage) return { x: 64, y: 64 };
      const rect = stage.getBoundingClientRect();
      return {
        x: Math.max(16, Math.round((clientX - rect.left) / zoom)),
        y: Math.max(16, Math.round((clientY - rect.top) / zoom)),
      };
    },
    [zoom],
  );

  // Live node dragging on the 2D canvas.
  useEffect(() => {
    if (!draggingNode) return;
    const onMove = (event: PointerEvent) => {
      const dx = (event.clientX - draggingNode.startClientX) / zoom;
      const dy = (event.clientY - draggingNode.startClientY) / zoom;
      const moved = draggingNode.moved || Math.abs(dx) > 3 || Math.abs(dy) > 3;
      setDraggingNode((current) =>
        current
          ? {
              ...current,
              x: Math.max(12, Math.round(current.originX + dx)),
              y: Math.max(12, Math.round(current.originY + dy)),
              moved,
            }
          : null,
      );
    };
    const onUp = () => {
      const finished = draggingNode;
      setDraggingNode(null);
      if (finished.moved) {
        void operate({ op: "move_node", id: finished.id, x: finished.x, y: finished.y });
      }
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  }, [draggingNode, operate, zoom]);

  // Live rubber-band wire dragging between output port -> input port.
  useEffect(() => {
    if (!wireDraft) return;
    const onMove = (event: PointerEvent) => {
      const pt = clientToStage(event.clientX, event.clientY);
      setWireDraft((current) => (current ? { ...current, x2: pt.x, y2: pt.y } : null));
      const under = document.elementFromPoint(event.clientX, event.clientY);
      const port = under?.closest<HTMLElement>("[data-port-in]");
      const targetId = port?.dataset.portIn ?? null;
      setHoverPortIn(targetId && targetId !== wireDraft.fromId ? targetId : null);
    };
    const onUp = (event: PointerEvent) => {
      const under = document.elementFromPoint(event.clientX, event.clientY);
      const port = under?.closest<HTMLElement>("[data-port-in]");
      const nodeEl = under?.closest<HTMLElement>("[data-workflow-node]");
      const targetId = port?.dataset.portIn ?? nodeEl?.dataset.workflowNode ?? null;
      const sourceId = wireDraft.fromId;
      setWireDraft(null);
      setHoverPortIn(null);
      if (targetId && targetId !== sourceId) {
        void operate({ op: "connect", from: sourceId, to: targetId, kind: edgeKind });
      }
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  }, [clientToStage, edgeKind, operate, wireDraft]);

  function startNodeDrag(node: WorkflowNode, event: ReactPointerEvent<HTMLElement>) {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    setDraggingNode({
      id: node.id,
      startClientX: event.clientX,
      startClientY: event.clientY,
      originX: node.x,
      originY: node.y,
      x: node.x,
      y: node.y,
      moved: false,
    });
  }

  function startWireDrag(node: WorkflowNode, event: ReactPointerEvent<HTMLElement>) {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    const x1 = node.x + STAGE_PAD_X + NODE_WIDTH;
    const y1 = node.y + NODE_HEIGHT / 2;
    setWireDraft({ fromId: node.id, x1, y1, x2: x1 + 24, y2: y1 });
  }

  function togglePick(id: string) {
    setPicked((current) => (current.includes(id) ? current.filter((item) => item !== id) : [...current, id]));
  }

  async function selectNode(id: string) {
    setEditorId(id);
    const node = workflow?.nodes.find((item) => item.id === id);
    const live = liveFor(node?.lane ?? null, stages);
    if (live.state === "failed") {
      await operate({ op: "earlier", node_id: id });
    }
  }

  async function applyDraft() {
    if (!editor) return;
    await operate({
      op: "set_node",
      id: editor.id,
      name: draftName,
      role_prompt: draftPrompt,
      model: draftModel,
      skills: splitList(draftSkills),
      tools: splitList(draftTools),
    });
  }

  async function applyAutoLayout() {
    if (!workflow || workflow.nodes.length === 0) return;
    const targets = autoLayoutPositions(workflow);
    const nextNodes = workflow.nodes.map((node) => {
      const target = targets.find((item) => item.id === node.id);
      return target ? { ...node, x: target.x, y: target.y } : node;
    });
    const updated = { ...workflow, nodes: nextNodes };
    setWorkflow(updated);
    // Persist the first node via workflow-ops so daemon validation stays consistent on save.
    const first = targets[0];
    if (first) {
      await operate({ op: "move_node", id: first.id, x: first.x, y: first.y }, updated);
    }
  }

  function fitCanvas() {
    const viewport = viewportRef.current;
    if (!viewport || !workflow || workflow.nodes.length === 0) {
      setZoom(1);
      return;
    }
    const maxX = Math.max(...workflow.nodes.map((node) => node.x + NODE_WIDTH)) + 48;
    const scale = Math.min(1, Math.max(0.55, viewport.clientWidth / Math.max(maxX, 1)));
    setZoom(Number(scale.toFixed(2)));
    viewport.scrollTo({ left: 0, top: 0, behavior: "smooth" });
  }

  async function validateGraph() {
    if (!workflow) return;
    const response = await fetch("/v1/workflow-validate", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ workflow }),
    });
    const body = (await response.json()) as { ok: boolean; faults: Fault[] };
    setValidated(true);
    setValidateOk(body.ok);
    setFaults(body.faults);
  }

  async function saveGraph() {
    if (!workflow) return;
    const response = await fetch(
      `/v1/projects/${encodeURIComponent(project)}/workflows/${encodeURIComponent(name)}`,
      {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ workflow: { ...workflow, name } }),
      },
    );
    const body = (await response.json()) as {
      workflow?: Workflow;
      version?: number;
      path?: string;
      error?: string;
    };
    if (!response.ok || !body.workflow) {
      setError(body.error ?? "save failed");
      return;
    }
    setWorkflow(body.workflow);
    setSavedVersion(body.version ?? body.workflow.version);
    setSavedPath(body.path ?? "");
    setError(null);
    const listRes = await fetch(`/v1/projects/${encodeURIComponent(project)}/workflows`);
    if (listRes.ok) {
      const listBody = (await listRes.json()) as { workflows: SavedWorkflowSummary[] };
      setSavedList(listBody.workflows ?? []);
    }
  }

  async function runGraph() {
    if (!workflow) return;
    const response = await fetch("/v1/workflow-run", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ workflow }),
    });
    const body = (await response.json()) as {
      executed: boolean;
      label: string;
      reason: string;
      faults: Fault[];
    };
    setRunLabel(body.label);
    setRunExecuted(body.executed);
    setRunReason(body.reason);
    setFaults(body.faults ?? []);
    setValidated(true);
    setValidateOk((body.faults ?? []).length === 0);
  }

  async function recover(action: string) {
    if (!editor) return;
    const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/workflow-recover`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        workflow: workflow ?? blankWorkflow(name),
        action,
        node_id: editor.id,
        to: action === "send_back" ? sendTo : null,
      }),
    });
    const body = (await response.json()) as OpResult;
    if (!response.ok || !body.plan) {
      setError(body.error ?? "recovery was not recorded");
      if (body.fault) setFaults([body.fault]);
      return;
    }
    setWorkflow(body.workflow);
    setRunLabel(body.plan.label);
    setRunExecuted(body.plan.executed);
    setRunReason(body.plan.reason);
    setPlanAction(body.plan.action);
    setError(null);
  }

  const displayedNodes = useMemo(() => {
    const raw = workflow?.nodes ?? [];
    if (!draggingNode) return raw;
    return raw.map((node) =>
      node.id === draggingNode.id ? { ...node, x: draggingNode.x, y: draggingNode.y } : node,
    );
  }, [draggingNode, workflow?.nodes]);

  const nodeMap = useMemo(
    () => new Map(displayedNodes.map((node) => [node.id, node])),
    [displayedNodes],
  );

  const stageBounds = useMemo(() => {
    if (displayedNodes.length === 0) return { width: 820, height: 340 };
    const maxX = Math.max(...displayedNodes.map((node) => node.x + NODE_WIDTH));
    const maxY = Math.max(...displayedNodes.map((node) => node.y + NODE_HEIGHT));
    return {
      width: Math.max(820, maxX + 120),
      height: Math.max(360, maxY + 140),
    };
  }, [displayedNodes]);

  const faultNodeIds = useMemo(() => new Set(faults.map((fault) => fault.node_id)), [faults]);
  const editorLive = liveFor(editor?.lane ?? null, stages);
  const edges: WorkflowEdge[] = workflow?.edges ?? [];

  return (
    <section className="workflow-panel" data-workflow-panel="" data-execution="not-run">
      <header className="workflow-head">
        <div className="workflow-head-row">
          <div>
            <h2>Workflow studio</h2>
            <p className="muted">
              Drag nodes to arrange, drag wires from output ports to connect, or drop agents onto the canvas. Run stays MOCK until a runner exists.
            </p>
          </div>
          <div className="workflow-head-meta">
            <p className="status-pill" data-workflow-template={workflow?.template_id ?? ""}>
              {workflow?.template || "Custom graph"}
            </p>
            {savedList.length > 0 ? (
              <select
                className="wf-saved-select"
                aria-label="Load saved workflow"
                data-saved-workflows=""
                value={savedList.some((item) => item.name === name) ? name : ""}
                onChange={(event) => {
                  if (event.target.value) void loadWorkflowByName(event.target.value);
                }}
              >
                <option value="">Saved workflows ({savedList.length})</option>
                {savedList.map((item) => (
                  <option key={item.name} value={item.name}>
                    {item.name} (v{item.version})
                  </option>
                ))}
              </select>
            ) : null}
          </div>
        </div>
      </header>

      <div className="workflow-templates" role="list">
        {templates.map((info) => (
          <button
            key={info.id}
            type="button"
            className={workflow?.template_id === info.id ? "wf-template-btn wf-template-active" : "wf-template-btn"}
            data-template-id={info.id}
            onClick={() => void operate({ op: "from_template", template_id: info.id })}
          >
            {info.name}
          </button>
        ))}
      </div>

      <div className="workflow-studio-grid">
        <div className="workflow-catalog">
          <div className="workflow-catalog-head">
            <label className="workflow-search">
              Node library
              <input
                data-node-search=""
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder="Search node types (agent, gate, loop, lesson)…"
              />
            </label>
          </div>
          <ul className="library-hits">
            {entries.map((entry) => (
              <li
                key={entry.kind}
                className="library-card"
                draggable
                onDragStart={(event) => {
                  event.dataTransfer.setData("application/x-jarvis-kind", entry.kind);
                  event.dataTransfer.effectAllowed = "copy";
                }}
              >
                <button
                  type="button"
                  data-library-hit={entry.kind}
                  onClick={() => {
                    const pos = nextSlot(displayedNodes);
                    void operate({ op: "add_node", kind: entry.kind, x: pos.x, y: pos.y });
                  }}
                >
                  {entry.title}
                </button>
                <span className="muted">{entry.summary}</span>
              </li>
            ))}
          </ul>
        </div>

        <div className="workflow-workspace">
          <div className="agent-dock-bar">
            <div className="agent-dock-head">
              <span className="agent-dock-title">Agents dock — drag onto canvas</span>
              <a
                className="agent-dock-hire-link"
                href={`/roster?project=${encodeURIComponent(project)}#builder`}
                data-build-agent-link=""
              >
                + Build agent
              </a>
            </div>
            <ul className="agent-palette" aria-label="Draggable agents">
              {agents.map((agent) => (
                <li
                  key={agent.id}
                  className={
                    agent.source === "hired"
                      ? "agent-palette-item agent-palette-hired"
                      : "agent-palette-item"
                  }
                >
                  <span
                    draggable
                    data-agent-id={agent.id}
                    data-agent-source={agent.source ?? "builtin"}
                    onDragStart={(event) => {
                      event.dataTransfer.setData("application/x-jarvis-agent", agent.id);
                      event.dataTransfer.effectAllowed = "copy";
                    }}
                  >
                    {agent.avatar ? `${agent.avatar} ` : ""}
                    {agent.label}
                  </span>
                  {agent.source === "hired" ? <em className="agent-hired-tag">custom</em> : null}
                  <button
                    type="button"
                    data-place-agent={agent.id}
                    onClick={() => {
                      const pos = nextSlot(displayedNodes);
                      void operate({ op: "place_agent", agent_id: agent.id, x: pos.x, y: pos.y });
                    }}
                  >
                    Place
                  </button>
                </li>
              ))}
            </ul>
          </div>

          <div className="wf-canvas-toolbar" data-canvas-toolbar="">
            <div className="wf-canvas-stats">
              <span className="wf-stat-chip" data-canvas-node-count={displayedNodes.length}>
                {displayedNodes.length} nodes
              </span>
              <span className="wf-stat-chip" data-canvas-edge-count={edges.length}>
                {edges.length} wires
              </span>
              <span className="wf-stat-hint">Drag node bar to move · drag right port to wire</span>
            </div>
            <div className="wf-canvas-controls">
              <button type="button" data-auto-layout="" onClick={() => void applyAutoLayout()}>
                Auto-layout
              </button>
              <button
                type="button"
                data-zoom-out=""
                aria-label="Zoom out"
                onClick={() => setZoom((z) => Math.max(0.55, Number((z - 0.15).toFixed(2))))}
              >
                −
              </button>
              <span className="wf-zoom-readout mono" data-zoom-level={Math.round(zoom * 100)}>
                {Math.round(zoom * 100)}%
              </span>
              <button
                type="button"
                data-zoom-in=""
                aria-label="Zoom in"
                onClick={() => setZoom((z) => Math.min(1.45, Number((z + 0.15).toFixed(2))))}
              >
                +
              </button>
              <button type="button" data-zoom-fit="" onClick={fitCanvas}>
                Fit
              </button>
            </div>
          </div>

          <div
            ref={viewportRef}
            className={canvasDropOver ? "workflow-drop workflow-drop-over" : "workflow-drop"}
            data-drop-canvas=""
            onDragOver={(event) => {
              event.preventDefault();
              if (!canvasDropOver) setCanvasDropOver(true);
            }}
            onDragLeave={(event) => {
              if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
                setCanvasDropOver(false);
              }
            }}
            onDrop={(event) => {
              event.preventDefault();
              setCanvasDropOver(false);
              const pt = clientToStage(event.clientX, event.clientY);
              const agentId = event.dataTransfer.getData("application/x-jarvis-agent");
              if (agentId) {
                void operate({ op: "place_agent", agent_id: agentId, x: pt.x, y: pt.y });
                return;
              }
              const kind = event.dataTransfer.getData("application/x-jarvis-kind");
              if (kind) {
                void operate({ op: "add_node", kind, x: pt.x, y: pt.y });
              }
            }}
          >
            {displayedNodes.length === 0 ? (
              <p className="wf-empty-prompt muted">
                Load a template above, or drag any node type or agent directly onto this canvas. Placement does not start it.
              </p>
            ) : null}

            <div
              ref={stageRef}
              className="wf-stage"
              data-workflow-count={displayedNodes.length}
              style={{
                width: `${stageBounds.width}px`,
                height: `${stageBounds.height}px`,
                transform: `scale(${zoom})`,
                transformOrigin: "0 0",
              }}
            >
              <svg
                className="wf-svg-edges"
                width={stageBounds.width}
                height={stageBounds.height}
                viewBox={`0 0 ${stageBounds.width} ${stageBounds.height}`}
                aria-label="Workflow connections"
              >
                <defs>
                  {(["success", "failure", "wait", "loop", "draft"] as const).map((kind) => (
                    <marker
                      key={kind}
                      id={`wf-arrow-${kind}`}
                      viewBox="0 0 10 10"
                      refX="8.5"
                      refY="5"
                      markerWidth="6.5"
                      markerHeight="6.5"
                      orient="auto-start-reverse"
                    >
                      <path d="M 0 1.5 L 8.5 5 L 0 8.5 z" className={`wf-arrow-fill wf-arrow-${kind}`} />
                    </marker>
                  ))}
                </defs>
                {edges.map((edge) => {
                  const fromNode = nodeMap.get(edge.from);
                  const toNode = nodeMap.get(edge.to);
                  if (!fromNode || !toNode) return null;
                  const geom = edgeGeometry(fromNode, toNode, edge.kind);
                  return (
                    <g
                      key={edge.id}
                      className={`wf-edge-group wf-edge-${edge.kind}`}
                      data-workflow-edge={edge.id}
                      data-edge-from={edge.from}
                      data-edge-to={edge.to}
                      data-edge-kind={edge.kind}
                      onClick={() => void operate({ op: "disconnect", edge_id: edge.id })}
                    >
                      <title>{`${edge.from} → ${edge.to} (${edge.kind}) — click to remove wire`}</title>
                      <path className="wf-edge-hit" d={geom.path} />
                      <circle cx={geom.labelX} cy={geom.labelY} r="6" fill="transparent" />
                      <path
                        className={`wf-edge-path wf-edge-path-${edge.kind}`}
                        d={geom.path}
                        markerEnd={`url(#wf-arrow-${edge.kind})`}
                      />
                      {geom.showLabel ? (
                        <g transform={`translate(${geom.labelX}, ${geom.labelY})`}>
                          <rect x="-26" y="-9" width="52" height="17" rx="4" className="wf-edge-pill-bg" />
                          <text textAnchor="middle" dy="3" className="wf-edge-pill-text">
                            {edge.kind}
                          </text>
                        </g>
                      ) : null}
                    </g>
                  );
                })}
                {wireDraft ? (
                  <path
                    className="wf-edge-path wf-edge-path-draft"
                    d={`M ${wireDraft.x1} ${wireDraft.y1} C ${wireDraft.x1 + 60} ${wireDraft.y1}, ${wireDraft.x2 - 60} ${wireDraft.y2}, ${wireDraft.x2} ${wireDraft.y2}`}
                    markerEnd="url(#wf-arrow-draft)"
                  />
                ) : null}
              </svg>

              {displayedNodes.map((node) => {
                const live = liveFor(node.lane, stages);
                const isDragging = draggingNode?.id === node.id;
                const hasFault = faultNodeIds.has(node.id);
                const isTarget = hoverPortIn === node.id;
                return (
                  <div
                    className={[
                      "wf-node",
                      `wf-kind-${node.kind}`,
                      editorId === node.id ? "wf-node-selected" : "",
                      isDragging ? "wf-node-dragging" : "",
                      hasFault ? "wf-node-fault" : "",
                      isTarget ? "wf-node-wire-target" : "",
                    ]
                      .filter(Boolean)
                      .join(" ")}
                    key={node.id}
                    style={{ left: `${node.x + STAGE_PAD_X}px`, top: `${node.y}px`, width: `${NODE_WIDTH}px` }}
                    data-workflow-node={node.id}
                    data-node-kind={node.kind}
                    data-node-lane={node.lane ?? ""}
                    data-node-x={node.x}
                    data-node-y={node.y}
                    data-live-state={live.state}
                    data-live-source={live.source}
                    data-agent-id={node.agent_id ?? ""}
                  >
                    <span
                      className={isTarget ? "wf-port wf-port-in wf-port-hot" : "wf-port wf-port-in"}
                      data-port-in={node.id}
                      title="Input port — drop wire here"
                    />
                    <div
                      className="wf-node-bar"
                      data-node-drag={node.id}
                      title="Drag to move node"
                      onPointerDown={(event) => startNodeDrag(node, event)}
                    >
                      <span className="wf-drag-grip" aria-hidden="true">
                        ⋮⋮
                      </span>
                      <span className="wf-kind-chip">{kindBadge(node.kind)}</span>
                      <label className="wf-node-pick" onPointerDown={(event) => event.stopPropagation()}>
                        <input
                          type="checkbox"
                          data-pick={node.id}
                          checked={picked.includes(node.id)}
                          onChange={() => togglePick(node.id)}
                        />
                        pick
                      </label>
                    </div>
                    <button type="button" className="wf-node-body" onClick={() => void selectNode(node.id)}>
                      <span className="wf-node-title">{node.name}</span>
                      <span className="wf-node-meta">
                        <span className="muted wf-node-kind">
                          {node.model || node.agent_id || node.kind}
                        </span>
                        <span className="state-pill" data-state={live.state}>
                          {live.source === "event_log" ? live.state : "unbound"}
                        </span>
                      </span>
                    </button>
                    <span
                      className="wf-port wf-port-out"
                      data-port-out={node.id}
                      title={`Drag to connect (${edgeKind} wire)`}
                      onPointerDown={(event) => startWireDrag(node, event)}
                    />
                  </div>
                );
              })}
            </div>
          </div>

          <div className="workflow-edit">
            <div className="workflow-edit-group">
              <label>
                Name
                <input data-workflow-name="" value={name} onChange={(event) => setName(event.target.value)} />
              </label>
              <label>
                From
                <select data-connect-from="" value={fromId} onChange={(event) => setFromId(event.target.value)}>
                  <option value="">Select</option>
                  {(workflow?.nodes ?? []).map((node) => (
                    <option key={node.id} value={node.id}>
                      {node.name}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                To
                <select data-connect-to="" value={toId} onChange={(event) => setToId(event.target.value)}>
                  <option value="">Select</option>
                  {(workflow?.nodes ?? []).map((node) => (
                    <option key={node.id} value={node.id}>
                      {node.name}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Edge
                <select data-connect-kind="" value={edgeKind} onChange={(event) => setEdgeKind(event.target.value)}>
                  {FLOW_KINDS.map((kind) => (
                    <option key={kind} value={kind}>
                      {kind}
                    </option>
                  ))}
                </select>
              </label>
              <button
                type="button"
                data-connect=""
                onClick={() => void operate({ op: "connect", from: fromId, to: toId, kind: edgeKind })}
              >
                Connect
              </button>
            </div>
            <div className="workflow-edit-group">
              <label>
                Group name
                <input data-group-name="" value={groupName} onChange={(event) => setGroupName(event.target.value)} />
              </label>
              <button type="button" data-group="" onClick={() => void operate({ op: "group", node_ids: picked, name: groupName })}>
                Group
              </button>
              <button type="button" data-copy="" onClick={() => void operate({ op: "copy", node_ids: picked })}>
                Copy
              </button>
              <button
                type="button"
                data-paste=""
                disabled={!clipboard}
                onClick={() => {
                  if (clipboard) void operate({ op: "paste", clipboard, x: 48, y: 120 });
                }}
              >
                Paste
              </button>
            </div>
            {editor ? (
              <div className="workflow-node-editor" data-editor={editor.id}>
                <div className="wf-editor-head">
                  <strong>
                    Editing <span className="mono">{editor.id}</span> ({editor.kind})
                  </strong>
                  <button
                    type="button"
                    className="btn-ghost-danger"
                    data-remove-node={editor.id}
                    onClick={() => void operate({ op: "remove_node", id: editor.id })}
                  >
                    Remove node
                  </button>
                </div>
                <label>
                  Node name
                  <input data-node-name="" value={draftName} onChange={(event) => setDraftName(event.target.value)} />
                </label>
                <label>
                  Role prompt
                  <textarea data-role-prompt="" value={draftPrompt} onChange={(event) => setDraftPrompt(event.target.value)} />
                </label>
                <label>
                  Model
                  <input
                    list="jarvis-workflow-models"
                    data-model=""
                    value={draftModel}
                    onChange={(event) => setDraftModel(event.target.value)}
                  />
                  <datalist id="jarvis-workflow-models" data-workflow-models-list="">
                    {connectedModels.map((entry, idx) => (
                      <option key={`${entry.provider_name}:${entry.model}:${idx}`} value={entry.model}>
                        {entry.provider_name}
                      </option>
                    ))}
                  </datalist>
                </label>
                <label>
                  Skills
                  <input data-skills="" value={draftSkills} onChange={(event) => setDraftSkills(event.target.value)} />
                </label>
                <label>
                  Tools
                  <input data-tools="" value={draftTools} onChange={(event) => setDraftTools(event.target.value)} />
                </label>
                <button type="button" className="btn-accent" data-apply-node="" onClick={() => void applyDraft()}>
                  Apply node
                </button>
                {editorLive.state === "failed" ? (
                  <div className="workflow-recovery" data-recovery="">
                    <button type="button" data-recover="retry" onClick={() => void recover("retry")}>
                      Retry
                    </button>
                    <button type="button" data-recover="rerun_from" onClick={() => void recover("rerun_from")}>
                      Rerun from here
                    </button>
                    <label>
                      Send back
                      <select data-send-target="" value={sendTo} onChange={(event) => setSendTo(event.target.value)}>
                        <option value="">Earlier node</option>
                        {earlier.map((id) => (
                          <option key={id} value={id}>
                            {id}
                          </option>
                        ))}
                      </select>
                    </label>
                    <button type="button" data-recover="send_back" onClick={() => void recover("send_back")}>
                      Send back
                    </button>
                  </div>
                ) : null}
              </div>
            ) : (
              <p className="muted">Click any node on the canvas to configure its role prompt, model, skills, and tools.</p>
            )}
            <div className="workflow-edit-actions">
              <button type="button" data-validate="" onClick={() => void validateGraph()}>
                Validate
              </button>
              <button type="button" className="btn-accent" data-save="" onClick={() => void saveGraph()}>
                Save
              </button>
              <button type="button" data-run="" onClick={() => void runGraph()}>
                Run
              </button>
            </div>
            <div className="workflow-status-lines">
              <p data-validate-ok={validated ? String(validateOk) : ""}>
                {validated ? (validateOk ? "Graph accepted" : "Graph refused") : ""}
              </p>
              <p data-saved-version={savedVersion ?? ""} data-saved-path={savedPath}>
                {savedVersion ? `Saved version ${savedVersion}` : ""}
              </p>
              <p
                data-run-label={runLabel}
                data-run-executed={runExecuted === null ? "" : String(runExecuted)}
                data-run-reason={runReason}
                data-plan-action={planAction}
              >
                {runLabel ? `${runLabel} — ${runReason}` : ""}
              </p>
            </div>
            {faults.length > 0 ? (
              <ul className="workflow-faults">
                {faults.map((fault) => (
                  <li key={`${fault.code}:${fault.node_id}`} data-fault={fault.node_id} data-fault-code={fault.code}>
                    {fault.message}
                  </li>
                ))}
              </ul>
            ) : null}
            {error ? <p className="banner-fail" data-workflow-error="">{error}</p> : null}
          </div>
        </div>
      </div>
    </section>
  );
}
