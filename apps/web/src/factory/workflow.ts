export interface WorkflowNode {
  id: string;
  kind: string;
  name: string;
  lane: string | null;
  role_prompt: string;
  model: string;
  skills: string[];
  tools: string[];
  agent_id: string | null;
  group: string | null;
  x: number;
  y: number;
}

export interface WorkflowEdge {
  id: string;
  from: string;
  to: string;
  kind: string;
}

export interface PendingCommand {
  action: string;
  node_id: string;
  to: string | null;
  executed: boolean;
  label: string;
}

export interface Workflow {
  name: string;
  template: string;
  template_id: string;
  version: number;
  next_id: number;
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
  pending_commands: PendingCommand[];
}

export interface Clipboard {
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
}

export interface Fault {
  code: string;
  node_id: string;
  message: string;
}

export interface LibraryEntry {
  kind: string;
  title: string;
  summary: string;
}

export interface PaletteAgent {
  id: string;
  label: string;
  role_prompt: string;
  model: string;
  skills: string[];
  tools: string[];
  source?: "builtin" | "hired";
  runtime?: string;
  avatar?: string;
}

export interface TemplateInfo {
  id: string;
  name: string;
}

export interface OpResult {
  workflow: Workflow;
  clipboard: Clipboard | null;
  earlier: string[];
  added_id: string | null;
  plan: {
    action: string;
    node_id: string;
    to: string | null;
    executed: boolean;
    label: string;
    reason: string;
  } | null;
  error?: string;
  fault?: Fault;
}

export function blankWorkflow(name: string): Workflow {
  return {
    name,
    template: "",
    template_id: "",
    version: 0,
    next_id: 1,
    nodes: [],
    edges: [],
    pending_commands: [],
  };
}
