import { useEffect, useState } from "react";
import type { StageNode } from "./types";
import {
  blankWorkflow,
  type Fault,
  type LibraryEntry,
  type OpResult,
  type PaletteAgent,
  type TemplateInfo,
  type Workflow,
} from "./workflow";

interface WorkflowPanelProps {
  project: string;
  stages: StageNode[];
}

const FLOW_KINDS = ["success", "failure", "wait", "loop"];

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

export function WorkflowPanel({ project, stages }: WorkflowPanelProps) {
  const [name, setName] = useState("factory-graph");
  const [workflow, setWorkflow] = useState<Workflow | null>(null);
  const [templates, setTemplates] = useState<TemplateInfo[]>([]);
  const [agents, setAgents] = useState<PaletteAgent[]>([]);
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
  const [edgeKind, setEdgeKind] = useState("success");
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

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [templateRes, agentRes, listRes] = await Promise.all([
          fetch("/v1/workflow-templates"),
          fetch("/v1/canvas-agents"),
          fetch(`/v1/projects/${encodeURIComponent(project)}/workflows`),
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
        if (listRes.ok) {
          const body = (await listRes.json()) as { workflows: { name: string }[] };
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

  async function operate(action: Record<string, unknown>): Promise<OpResult | null> {
    const response = await fetch("/v1/workflow-ops", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ workflow: workflow ?? blankWorkflow(name), action }),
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
    if (body.added_id) setEditorId(body.added_id);
    if (body.clipboard) setClipboard(body.clipboard);
    if (action.op === "earlier") setEarlier(body.earlier);
    return body;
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

  const editorLive = liveFor(editor?.lane ?? null, stages);

  return (
    <section className="workflow-panel" data-workflow-panel="" data-execution="not-run">
      <header className="workflow-head">
        <div className="workflow-head-row">
          <h2>Workflow studio</h2>
          <p className="status-pill" data-workflow-template={workflow?.template_id ?? ""}>
            {workflow?.template || "No template loaded"}
          </p>
        </div>
        <p className="muted">
          Edits sit beside the stage projection. Running a graph is MOCK until a workflow runner exists.
        </p>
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
          <label className="workflow-search">
            Node library
            <input
              data-node-search=""
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Search node types…"
            />
          </label>
          <ul className="library-hits">
            {entries.map((entry) => (
              <li key={entry.kind} className="library-card">
                <button type="button" data-library-hit={entry.kind} onClick={() => void operate({ op: "add_node", kind: entry.kind, x: 48, y: 48 })}>
                  {entry.title}
                </button>
                <span className="muted">{entry.summary}</span>
              </li>
            ))}
          </ul>
        </div>
        <div className="workflow-workspace">
          <ul className="agent-palette" aria-label="Draggable agents">
            {agents.map((agent) => (
              <li key={agent.id} className="agent-palette-item">
                <span
                  draggable
                  data-agent-id={agent.id}
                  onDragStart={(event) => {
                    event.dataTransfer.setData("application/x-jarvis-agent", agent.id);
                    event.dataTransfer.effectAllowed = "copy";
                  }}
                >
                  {agent.label}
                </span>
                <button type="button" data-place-agent={agent.id} onClick={() => void operate({ op: "place_agent", agent_id: agent.id, x: 72, y: 72 })}>
                  Place
                </button>
              </li>
            ))}
          </ul>
          <div
            className="workflow-drop"
            data-drop-canvas=""
            onDragOver={(event) => event.preventDefault()}
            onDrop={(event) => {
              event.preventDefault();
              const agentId = event.dataTransfer.getData("application/x-jarvis-agent");
              if (agentId) void operate({ op: "place_agent", agent_id: agentId, x: 96, y: 96 });
            }}
          >
            <p className="muted">Drop an agent here. Placement does not start it.</p>
            <div className="workflow-nodes" data-workflow-count={workflow?.nodes.length ?? 0}>
              {(workflow?.nodes ?? []).map((node) => {
                const live = liveFor(node.lane, stages);
                return (
                  <div
                    className={editorId === node.id ? "wf-node wf-node-selected" : "wf-node"}
                    key={node.id}
                    data-workflow-node={node.id}
                    data-node-kind={node.kind}
                    data-node-lane={node.lane ?? ""}
                    data-live-state={live.state}
                    data-live-source={live.source}
                    data-agent-id={node.agent_id ?? ""}
                  >
                    <label className="wf-node-pick">
                      <input
                        type="checkbox"
                        data-pick={node.id}
                        checked={picked.includes(node.id)}
                        onChange={() => togglePick(node.id)}
                      />
                      pick
                    </label>
                    <button type="button" onClick={() => void selectNode(node.id)}>
                      <span className="wf-node-title">{node.name}</span>
                      <span className="muted wf-node-kind">{node.kind}</span>
                      <span className="state-pill" data-state={live.state}>
                        {live.source === "event_log" ? live.state : "unbound"}
                      </span>
                    </button>
                  </div>
                );
              })}
            </div>
            <ul className="workflow-edges">
              {(workflow?.edges ?? []).map((edge) => (
                <li key={edge.id} data-workflow-edge={edge.id} data-edge-from={edge.from} data-edge-to={edge.to} data-edge-kind={edge.kind}>
                  {edge.from} → {edge.to} {edge.kind}
                </li>
              ))}
            </ul>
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
                  if (clipboard) void operate({ op: "paste", clipboard, x: 32, y: 32 });
                }}
              >
                Paste
              </button>
            </div>
            {editor ? (
              <div className="workflow-node-editor" data-editor={editor.id}>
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
                  <input data-model="" value={draftModel} onChange={(event) => setDraftModel(event.target.value)} />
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
              <p className="muted">Select a workflow node to edit it.</p>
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
