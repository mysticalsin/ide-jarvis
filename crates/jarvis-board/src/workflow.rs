//! Editable factory workflow.
//!
//! The 12-stage board canvas stays a projection of the event log. This module
//! is the graph a person can change: node types, templates, library search,
//! agent placement, edges, subflows, and copy/paste. It does not append events
//! and it does not invent token or cost figures.
//!
//! A cycle is refused unless a Loop node sits on that cycle. Wait edges are
//! human pauses, so they are not cycles. A Gate with no failure edge is
//! refused. `run_report` and `plan_recovery` record that refusal or that
//! command; they do not execute it. There is no workflow runner.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::canvas::{self, FactoryCanvas, StageState};
use crate::Lane;

/// Node kinds required on the factory canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Agent,
    Script,
    Gate,
    HumanApproval,
    Review,
    Qa,
    Merge,
    Condition,
    Loop,
    Parallel,
    Join,
    Subflow,
    MemoryRead,
    MemoryWrite,
    LessonCapture,
}

/// How two workflow nodes are joined.
///
/// `Wait` leaves the pipeline for a person. It is not a cycle.
/// `Loop` is the back edge drawn out of a Loop node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowKind {
    Success,
    Failure,
    Wait,
    Loop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowNode {
    pub id: String,
    pub kind: NodeKind,
    pub name: String,
    pub lane: Option<Lane>,
    pub role_prompt: String,
    pub model: String,
    pub skills: Vec<String>,
    pub tools: Vec<String>,
    pub agent_id: Option<String>,
    pub group: Option<String>,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowEdge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub kind: FlowKind,
}

/// A command the user asked for. `executed` is stored false: nothing ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCommand {
    pub action: String,
    pub node_id: String,
    pub to: Option<String>,
    pub executed: bool,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub name: String,
    pub template: String,
    pub template_id: String,
    pub version: u64,
    pub next_id: u64,
    pub nodes: Vec<WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
    pub pending_commands: Vec<PendingCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clipboard {
    pub nodes: Vec<WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fault {
    pub code: String,
    pub node_id: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LibraryEntry {
    pub kind: NodeKind,
    pub title: &'static str,
    pub summary: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PaletteAgent {
    pub id: &'static str,
    pub label: &'static str,
    pub role_prompt: &'static str,
    pub model: &'static str,
    pub skills: &'static [&'static str],
    pub tools: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TemplateInfo {
    pub id: &'static str,
    pub name: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    FromTemplate {
        template_id: String,
    },
    AddNode {
        kind: NodeKind,
        x: i32,
        y: i32,
    },
    PlaceAgent {
        agent_id: String,
        x: i32,
        y: i32,
    },
    PlaceCustomAgent {
        agent_id: String,
        name: String,
        role_prompt: String,
        model: String,
        skills: Vec<String>,
        tools: Vec<String>,
        x: i32,
        y: i32,
    },
    MoveNode {
        id: String,
        x: i32,
        y: i32,
    },
    RemoveNode {
        id: String,
    },
    SetNode {
        id: String,
        name: String,
        role_prompt: String,
        model: String,
        skills: Vec<String>,
        tools: Vec<String>,
    },
    Connect {
        from: String,
        to: String,
        kind: FlowKind,
    },
    Disconnect {
        edge_id: String,
    },
    Group {
        node_ids: Vec<String>,
        name: String,
    },
    Copy {
        node_ids: Vec<String>,
    },
    Paste {
        clipboard: Clipboard,
        x: i32,
        y: i32,
    },
    Earlier {
        node_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryPlan {
    pub action: String,
    pub node_id: String,
    pub to: Option<String>,
    pub executed: bool,
    pub label: &'static str,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpOutput {
    pub workflow: Workflow,
    pub clipboard: Option<Clipboard>,
    pub earlier: Vec<String>,
    pub added_id: Option<String>,
    pub plan: Option<RecoveryPlan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunReport {
    pub executed: bool,
    pub label: &'static str,
    pub reason: String,
    pub faults: Vec<Fault>,
}

/// Live state for nodes that name a board lane. Unbound nodes stay idle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NodeLive {
    pub id: String,
    pub state: StageState,
    pub elapsed_ms: i64,
    /// `event_log` when `lane` is set, otherwise `unbound`.
    pub source: &'static str,
}

const MOCK: &str = "MOCK";
const NOT_RUN: &str = "recorded only; no workflow runner";

fn fault(code: &str, node_id: &str, message: impl Into<String>) -> Fault {
    Fault {
        code: code.to_owned(),
        node_id: node_id.to_owned(),
        message: message.into(),
    }
}

fn output(workflow: Workflow) -> OpOutput {
    OpOutput {
        workflow,
        clipboard: None,
        earlier: Vec::new(),
        added_id: None,
        plan: None,
    }
}

pub fn node_kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Agent => "agent",
        NodeKind::Script => "script",
        NodeKind::Gate => "gate",
        NodeKind::HumanApproval => "human_approval",
        NodeKind::Review => "review",
        NodeKind::Qa => "qa",
        NodeKind::Merge => "merge",
        NodeKind::Condition => "condition",
        NodeKind::Loop => "loop",
        NodeKind::Parallel => "parallel",
        NodeKind::Join => "join",
        NodeKind::Subflow => "subflow",
        NodeKind::MemoryRead => "memory_read",
        NodeKind::MemoryWrite => "memory_write",
        NodeKind::LessonCapture => "lesson_capture",
    }
}

fn default_prompt(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Agent => "Named agent. Set the role prompt before expecting a run.",
        NodeKind::Script => "Run a command in the card workspace. The exit code is evidence.",
        NodeKind::Gate => "Pass or fail. A failure edge is required before a run is accepted.",
        NodeKind::HumanApproval => "Wait for a person to approve or answer.",
        NodeKind::Review => "Review from a different model family than the author.",
        NodeKind::Qa => "Check the acceptance criteria against the running change.",
        NodeKind::Merge => "Merge only after green CI and owner approval.",
        NodeKind::Condition => "Choose one outgoing edge.",
        NodeKind::Loop => "Repeat until the exit edge passes.",
        NodeKind::Parallel => "Start every outgoing edge together.",
        NodeKind::Join => "Wait until every incoming edge has arrived.",
        NodeKind::Subflow => "A group of nodes.",
        NodeKind::MemoryRead => "Read a memory bank this role is allowed to see.",
        NodeKind::MemoryWrite => "Write a memory note for this role.",
        NodeKind::LessonCapture => "Record a lesson when the card reaches Learned.",
    }
}

const LIBRARY: [LibraryEntry; 15] = [
    LibraryEntry {
        kind: NodeKind::Agent,
        title: "Agent",
        summary: "A named agent with a role prompt, model, skills, and tools.",
    },
    LibraryEntry {
        kind: NodeKind::Script,
        title: "Script",
        summary: "A command whose exit code is evidence.",
    },
    LibraryEntry {
        kind: NodeKind::Gate,
        title: "Gate",
        summary: "A pass or fail check. It needs a failure edge.",
    },
    LibraryEntry {
        kind: NodeKind::HumanApproval,
        title: "Human approval",
        summary: "A person answers before the graph continues.",
    },
    LibraryEntry {
        kind: NodeKind::Review,
        title: "Review",
        summary: "A review by a model family other than the author's.",
    },
    LibraryEntry {
        kind: NodeKind::Qa,
        title: "QA",
        summary: "Exercise the change the way a user would.",
    },
    LibraryEntry {
        kind: NodeKind::Merge,
        title: "Merge",
        summary: "Land the branch after CI is green and the owner approves.",
    },
    LibraryEntry {
        kind: NodeKind::Condition,
        title: "Condition",
        summary: "Pick one outgoing path.",
    },
    LibraryEntry {
        kind: NodeKind::Loop,
        title: "Loop",
        summary: "A cycle is allowed only when a Loop node sits on it.",
    },
    LibraryEntry {
        kind: NodeKind::Parallel,
        title: "Parallel",
        summary: "Fan out along every outgoing edge.",
    },
    LibraryEntry {
        kind: NodeKind::Join,
        title: "Join",
        summary: "Wait for the incoming branches.",
    },
    LibraryEntry {
        kind: NodeKind::Subflow,
        title: "Subflow",
        summary: "A named group of nodes.",
    },
    LibraryEntry {
        kind: NodeKind::MemoryRead,
        title: "Memory read",
        summary: "Read a memory bank named on the node.",
    },
    LibraryEntry {
        kind: NodeKind::MemoryWrite,
        title: "Memory write",
        summary: "Write a memory note named on the node.",
    },
    LibraryEntry {
        kind: NodeKind::LessonCapture,
        title: "Lesson capture",
        summary: "Keep a lesson id with the card.",
    },
];

const PALETTE: [PaletteAgent; 2] = [
    PaletteAgent {
        id: "claude-code",
        label: "Claude Code",
        role_prompt: "Implement the card in its worktree and stop when the gate command exits.",
        model: "anthropic",
        skills: &["edit", "test"],
        tools: &["shell", "editor"],
    },
    PaletteAgent {
        id: "codex",
        label: "Codex",
        role_prompt: "Implement the card in its worktree and stop when the gate command exits.",
        model: "open_ai",
        skills: &["edit", "test"],
        tools: &["shell", "editor"],
    },
];

const TEMPLATES: [TemplateInfo; 5] = [
    TemplateInfo {
        id: "software-factory-12-stage",
        name: "Software factory 12-stage",
    },
    TemplateInfo {
        id: "seven-agent-chain",
        name: "Seven-agent chain",
    },
    TemplateInfo {
        id: "bug-fix-loop",
        name: "Bug fix loop",
    },
    TemplateInfo {
        id: "spec-to-pr-openspec",
        name: "Spec to PR (OpenSpec)",
    },
    TemplateInfo {
        id: "spec-to-pr-spec-kit",
        name: "Spec to PR (Spec Kit)",
    },
];

pub fn node_library() -> &'static [LibraryEntry] {
    &LIBRARY
}

pub fn search_library(query: &str) -> Vec<LibraryEntry> {
    let needle = query.trim().to_ascii_lowercase();
    LIBRARY
        .into_iter()
        .filter(|entry| {
            needle.is_empty()
                || entry.title.to_ascii_lowercase().contains(&needle)
                || entry.summary.to_ascii_lowercase().contains(&needle)
                || node_kind_name(entry.kind).contains(&needle)
        })
        .collect()
}

pub fn palette() -> &'static [PaletteAgent] {
    &PALETTE
}

pub fn templates() -> &'static [TemplateInfo] {
    &TEMPLATES
}

impl Workflow {
    pub fn blank(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            template: String::new(),
            template_id: String::new(),
            version: 0,
            next_id: 1,
            nodes: Vec::new(),
            edges: Vec::new(),
            pending_commands: Vec::new(),
        }
    }
}

/// Stored commands never claim they ran.
pub fn for_storage(mut workflow: Workflow) -> Workflow {
    for command in &mut workflow.pending_commands {
        command.executed = false;
        command.label = MOCK.to_owned();
    }
    workflow
}

pub fn instantiate(template_id: &str, name: &str) -> Result<Workflow, Fault> {
    let mut workflow = match template_id {
        "software-factory-12-stage" => software_factory_12_stage(),
        "seven-agent-chain" => seven_agent_chain(),
        "bug-fix-loop" => bug_fix_loop(),
        "spec-to-pr-openspec" => spec_to_pr_openspec(),
        "spec-to-pr-spec-kit" => spec_to_pr_spec_kit(),
        other => {
            return Err(fault(
                "unknown_template",
                "",
                format!("unknown template {other}"),
            ));
        }
    };
    workflow.name = name.to_owned();
    Ok(workflow)
}

pub fn apply(workflow: &Workflow, op: Op) -> Result<OpOutput, Fault> {
    let mut next = workflow.clone();
    match op {
        Op::FromTemplate { template_id } => {
            let name = if next.name.is_empty() {
                template_id.clone()
            } else {
                next.name.clone()
            };
            let mut result = output(instantiate(&template_id, &name)?);
            result.added_id = result.workflow.nodes.first().map(|node| node.id.clone());
            Ok(result)
        }
        Op::AddNode { kind, x, y } => {
            let id = alloc_node_id(&mut next);
            let entry = LIBRARY
                .into_iter()
                .find(|entry| entry.kind == kind)
                .expect("every node kind is in the library");
            next.nodes.push(new_node(&id, kind, entry.title, x, y));
            let mut result = output(next);
            result.added_id = Some(id);
            Ok(result)
        }
        Op::PlaceAgent { agent_id, x, y } => {
            let Some(agent) = PALETTE.into_iter().find(|agent| agent.id == agent_id) else {
                return Err(fault(
                    "unknown_agent",
                    &agent_id,
                    format!("unknown agent {agent_id}"),
                ));
            };
            let id = alloc_node_id(&mut next);
            let mut node = new_node(&id, NodeKind::Agent, agent.label, x, y);
            node.role_prompt = agent.role_prompt.to_owned();
            node.model = agent.model.to_owned();
            node.skills = agent
                .skills
                .iter()
                .map(|skill| (*skill).to_owned())
                .collect();
            node.tools = agent.tools.iter().map(|tool| (*tool).to_owned()).collect();
            node.agent_id = Some(agent.id.to_owned());
            next.nodes.push(node);
            let mut result = output(next);
            result.added_id = Some(id);
            Ok(result)
        }
        Op::PlaceCustomAgent {
            agent_id,
            name,
            role_prompt,
            model,
            skills,
            tools,
            x,
            y,
        } => {
            if agent_id.trim().is_empty() {
                return Err(fault("unknown_agent", "", "agent id is empty"));
            }
            let id = alloc_node_id(&mut next);
            let label = if name.trim().is_empty() {
                agent_id.clone()
            } else {
                name
            };
            let mut node = new_node(&id, NodeKind::Agent, &label, x, y);
            node.role_prompt = if role_prompt.trim().is_empty() {
                default_prompt(NodeKind::Agent).to_owned()
            } else {
                role_prompt
            };
            node.model = model;
            node.skills = skills;
            node.tools = tools;
            node.agent_id = Some(agent_id);
            next.nodes.push(node);
            let mut result = output(next);
            result.added_id = Some(id);
            Ok(result)
        }
        Op::MoveNode { id, x, y } => {
            let Some(node) = next.nodes.iter_mut().find(|node| node.id == id) else {
                return Err(fault("unknown_node", &id, format!("unknown node {id}")));
            };
            node.x = x;
            node.y = y;
            Ok(output(next))
        }
        Op::RemoveNode { id } => {
            let before = next.nodes.len();
            next.nodes.retain(|node| node.id != id);
            if next.nodes.len() == before {
                return Err(fault("unknown_node", &id, format!("unknown node {id}")));
            }
            next.edges.retain(|edge| edge.from != id && edge.to != id);
            for node in &mut next.nodes {
                if node.group.as_deref() == Some(id.as_str()) {
                    node.group = None;
                }
            }
            Ok(output(next))
        }
        Op::SetNode {
            id,
            name,
            role_prompt,
            model,
            skills,
            tools,
        } => {
            let Some(node) = next.nodes.iter_mut().find(|node| node.id == id) else {
                return Err(fault("unknown_node", &id, format!("unknown node {id}")));
            };
            node.name = name;
            node.role_prompt = role_prompt;
            node.model = model;
            node.skills = skills;
            node.tools = tools;
            Ok(output(next))
        }
        Op::Connect { from, to, kind } => {
            require_node(&next, &from)?;
            require_node(&next, &to)?;
            if next
                .edges
                .iter()
                .any(|edge| edge.from == from && edge.to == to && edge.kind == kind)
            {
                return Err(fault(
                    "duplicate_edge",
                    &from,
                    format!("edge {from} -> {to} already exists"),
                ));
            }
            let id = alloc_edge_id(&mut next);
            next.edges.push(WorkflowEdge {
                id: id.clone(),
                from,
                to,
                kind,
            });
            let mut result = output(next);
            result.added_id = Some(id);
            Ok(result)
        }
        Op::Disconnect { edge_id } => {
            let before = next.edges.len();
            next.edges.retain(|edge| edge.id != edge_id);
            if next.edges.len() == before {
                return Err(fault(
                    "unknown_edge",
                    &edge_id,
                    format!("unknown edge {edge_id}"),
                ));
            }
            Ok(output(next))
        }
        Op::Group { node_ids, name } => {
            if node_ids.is_empty() {
                return Err(fault(
                    "empty_group",
                    "",
                    "select at least one node to group",
                ));
            }
            for id in &node_ids {
                require_node(&next, id)?;
            }
            let id = alloc_node_id(&mut next);
            let (x, y) = group_origin(&next, &node_ids);
            next.nodes
                .push(new_node(&id, NodeKind::Subflow, &name, x, y));
            for node in &mut next.nodes {
                if node_ids.iter().any(|picked| picked == &node.id) {
                    node.group = Some(id.clone());
                }
            }
            let mut result = output(next);
            result.added_id = Some(id);
            Ok(result)
        }
        Op::Copy { node_ids } => {
            if node_ids.is_empty() {
                return Err(fault("empty_copy", "", "select at least one node to copy"));
            }
            for id in &node_ids {
                require_node(&next, id)?;
            }
            let picked: BTreeSet<&str> = node_ids.iter().map(String::as_str).collect();
            let nodes = next
                .nodes
                .iter()
                .filter(|node| picked.contains(node.id.as_str()))
                .cloned()
                .collect();
            let edges = next
                .edges
                .iter()
                .filter(|edge| {
                    picked.contains(edge.from.as_str()) && picked.contains(edge.to.as_str())
                })
                .cloned()
                .collect();
            let mut result = output(next);
            result.clipboard = Some(Clipboard { nodes, edges });
            Ok(result)
        }
        Op::Paste { clipboard, x, y } => {
            if clipboard.nodes.is_empty() {
                return Err(fault("empty_paste", "", "clipboard is empty"));
            }
            let mut map: BTreeMap<String, String> = BTreeMap::new();
            for node in &clipboard.nodes {
                map.insert(node.id.clone(), alloc_node_id(&mut next));
            }
            for node in clipboard.nodes {
                let id = map.get(&node.id).expect("paste id").clone();
                let group = node
                    .group
                    .as_ref()
                    .and_then(|group| map.get(group).cloned());
                next.nodes.push(WorkflowNode {
                    id,
                    x: node.x.saturating_add(x),
                    y: node.y.saturating_add(y),
                    group,
                    ..node
                });
            }
            for edge in clipboard.edges {
                let Some(from) = map.get(&edge.from) else {
                    continue;
                };
                let Some(to) = map.get(&edge.to) else {
                    continue;
                };
                let id = alloc_edge_id(&mut next);
                next.edges.push(WorkflowEdge {
                    id,
                    from: from.clone(),
                    to: to.clone(),
                    kind: edge.kind,
                });
            }
            let added = map.into_values().next();
            let mut result = output(next);
            result.added_id = added;
            Ok(result)
        }
        Op::Earlier { node_id } => {
            require_node(&next, &node_id)?;
            let mut result = output(next);
            result.earlier = earlier_than(&result.workflow, &node_id);
            Ok(result)
        }
    }
}

pub fn validate(workflow: &Workflow) -> Result<(), Vec<Fault>> {
    let mut faults = Vec::new();
    let mut seen = BTreeSet::new();
    for node in &workflow.nodes {
        if !seen.insert(node.id.as_str()) {
            push_fault(
                &mut faults,
                fault(
                    "duplicate_node",
                    &node.id,
                    format!("duplicate node {}", node.id),
                ),
            );
        }
    }
    let ids: BTreeSet<&str> = workflow.nodes.iter().map(|node| node.id.as_str()).collect();
    for edge in &workflow.edges {
        if !ids.contains(edge.from.as_str()) {
            push_fault(
                &mut faults,
                fault(
                    "unknown_node",
                    &edge.from,
                    format!("unknown node {}", edge.from),
                ),
            );
        }
        if !ids.contains(edge.to.as_str()) {
            push_fault(
                &mut faults,
                fault(
                    "unknown_node",
                    &edge.to,
                    format!("unknown node {}", edge.to),
                ),
            );
        }
    }
    for node in &workflow.nodes {
        if node.kind != NodeKind::Gate {
            continue;
        }
        let has_failure = workflow
            .edges
            .iter()
            .any(|edge| edge.from == node.id && edge.kind == FlowKind::Failure);
        if !has_failure {
            push_fault(
                &mut faults,
                fault(
                    "gate_without_failure_edge",
                    &node.id,
                    format!("gate {} has no failure edge", node.id),
                ),
            );
        }
    }
    for node_id in cycles_without_loop(workflow) {
        push_fault(
            &mut faults,
            fault(
                "cycle_without_loop",
                &node_id,
                format!("cycle through {node_id} has no Loop node"),
            ),
        );
    }
    if faults.is_empty() {
        Ok(())
    } else {
        Err(faults)
    }
}

pub fn run_report(workflow: &Workflow) -> RunReport {
    match validate(workflow) {
        Ok(()) => RunReport {
            executed: false,
            label: MOCK,
            reason: "no workflow runner; the event log is unchanged".to_owned(),
            faults: Vec::new(),
        },
        Err(faults) => RunReport {
            executed: false,
            label: MOCK,
            reason: "refused".to_owned(),
            faults,
        },
    }
}

/// Record retry, rerun-from, or send-back. `live_failed` comes from the event
/// log projection. The command is not executed.
pub fn plan_recovery(
    workflow: &Workflow,
    action: &str,
    node_id: &str,
    to: Option<&str>,
    live_failed: bool,
) -> Result<OpOutput, Fault> {
    require_node(workflow, node_id)?;
    if !live_failed {
        return Err(fault(
            "no_live_failure",
            node_id,
            format!("node {node_id} is not failed on the event log"),
        ));
    }
    let target = match action {
        "retry" | "rerun_from" => None,
        "send_back" => {
            let Some(to) = to.map(str::trim).filter(|value| !value.is_empty()) else {
                return Err(fault(
                    "missing_target",
                    node_id,
                    "send back needs an earlier node",
                ));
            };
            require_node(workflow, to)?;
            let earlier = earlier_than(workflow, node_id);
            if !earlier.iter().any(|id| id == to) {
                return Err(fault(
                    "not_earlier",
                    to,
                    format!("{to} is not earlier than {node_id}"),
                ));
            }
            Some(to.to_owned())
        }
        other => {
            return Err(fault(
                "unknown_action",
                node_id,
                format!("unknown recovery {other}"),
            ));
        }
    };
    let mut next = workflow.clone();
    next.pending_commands.push(PendingCommand {
        action: action.to_owned(),
        node_id: node_id.to_owned(),
        to: target.clone(),
        executed: false,
        label: MOCK.to_owned(),
    });
    let mut result = output(next);
    result.plan = Some(RecoveryPlan {
        action: action.to_owned(),
        node_id: node_id.to_owned(),
        to: target,
        executed: false,
        label: MOCK,
        reason: NOT_RUN,
    });
    Ok(result)
}

pub fn overlay(workflow: &Workflow, canvas: &FactoryCanvas) -> Vec<NodeLive> {
    workflow
        .nodes
        .iter()
        .map(|node| match node.lane {
            Some(lane) => match canvas.stages.iter().find(|stage| stage.id == lane) {
                Some(stage) => NodeLive {
                    id: node.id.clone(),
                    state: stage.state,
                    elapsed_ms: stage.elapsed_ms,
                    source: "event_log",
                },
                None => unbound(&node.id),
            },
            None => unbound(&node.id),
        })
        .collect()
}

fn unbound(id: &str) -> NodeLive {
    NodeLive {
        id: id.to_owned(),
        state: StageState::Idle,
        elapsed_ms: 0,
        source: "unbound",
    }
}

fn new_node(id: &str, kind: NodeKind, name: &str, x: i32, y: i32) -> WorkflowNode {
    WorkflowNode {
        id: id.to_owned(),
        kind,
        name: name.to_owned(),
        lane: None,
        role_prompt: default_prompt(kind).to_owned(),
        model: String::new(),
        skills: Vec::new(),
        tools: Vec::new(),
        agent_id: None,
        group: None,
        x,
        y,
    }
}

fn require_node(workflow: &Workflow, id: &str) -> Result<(), Fault> {
    if workflow.nodes.iter().any(|node| node.id == id) {
        Ok(())
    } else {
        Err(fault("unknown_node", id, format!("unknown node {id}")))
    }
}

fn alloc_node_id(workflow: &mut Workflow) -> String {
    alloc_id(workflow, "n")
}

fn alloc_edge_id(workflow: &mut Workflow) -> String {
    alloc_id(workflow, "e")
}

fn alloc_id(workflow: &mut Workflow, prefix: &str) -> String {
    loop {
        let id = format!("{prefix}{}", workflow.next_id);
        workflow.next_id = workflow.next_id.saturating_add(1);
        let taken = workflow.nodes.iter().any(|node| node.id == id)
            || workflow.edges.iter().any(|edge| edge.id == id);
        if !taken {
            return id;
        }
        if workflow.next_id == u64::MAX {
            return id;
        }
    }
}

fn group_origin(workflow: &Workflow, ids: &[String]) -> (i32, i32) {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for node in &workflow.nodes {
        if ids.iter().any(|id| id == &node.id) {
            xs.push(node.x);
            ys.push(node.y);
        }
    }
    let x = xs.into_iter().min().unwrap_or(0).saturating_sub(24);
    let y = ys.into_iter().min().unwrap_or(0).saturating_sub(24);
    (x, y)
}

fn push_fault(faults: &mut Vec<Fault>, fault: Fault) {
    if !faults
        .iter()
        .any(|have| have.code == fault.code && have.node_id == fault.node_id)
    {
        faults.push(fault);
    }
}

fn earlier_than(workflow: &Workflow, node_id: &str) -> Vec<String> {
    let mut incoming: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for edge in &workflow.edges {
        if edge.kind == FlowKind::Success {
            incoming
                .entry(edge.to.as_str())
                .or_default()
                .push(edge.from.as_str());
        }
    }
    let mut seen = BTreeSet::new();
    let mut stack = vec![node_id];
    while let Some(id) = stack.pop() {
        let Some(preds) = incoming.get(id) else {
            continue;
        };
        for pred in preds {
            if *pred == node_id || !seen.insert((*pred).to_owned()) {
                continue;
            }
            stack.push(*pred);
        }
    }
    seen.into_iter().collect()
}

fn cycles_without_loop(workflow: &Workflow) -> Vec<String> {
    let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for node in &workflow.nodes {
        adj.insert(node.id.as_str(), Vec::new());
    }
    for edge in &workflow.edges {
        if edge.kind == FlowKind::Wait {
            continue;
        }
        if adj.contains_key(edge.from.as_str()) {
            adj.get_mut(edge.from.as_str())
                .expect("from node")
                .push(edge.to.as_str());
        }
    }
    let mut color: BTreeMap<&str, u8> = adj.keys().map(|id| (*id, 0)).collect();
    let mut stack: Vec<&str> = Vec::new();
    let mut found = Vec::new();
    let starts: Vec<&str> = adj.keys().copied().collect();
    for start in starts {
        if color.get(start).copied().unwrap_or(0) == 0 {
            walk(start, &adj, &mut color, &mut stack, workflow, &mut found);
        }
    }
    found.sort();
    found.dedup();
    found
}

fn walk<'a>(
    id: &'a str,
    adj: &BTreeMap<&'a str, Vec<&'a str>>,
    color: &mut BTreeMap<&'a str, u8>,
    stack: &mut Vec<&'a str>,
    workflow: &Workflow,
    found: &mut Vec<String>,
) {
    color.insert(id, 1);
    stack.push(id);
    for next in adj.get(id).into_iter().flatten() {
        match color.get(next).copied().unwrap_or(0) {
            0 => walk(next, adj, color, stack, workflow, found),
            1 => {
                if let Some(at) = stack.iter().position(|item| item == next) {
                    let cycle = &stack[at..];
                    let has_loop = cycle.iter().any(|node_id| {
                        workflow
                            .nodes
                            .iter()
                            .any(|node| node.id == *node_id && node.kind == NodeKind::Loop)
                    });
                    if !has_loop {
                        found.push((*next).to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    stack.pop();
    color.insert(id, 2);
}

fn lane_key(lane: Lane) -> &'static str {
    match lane {
        Lane::Ideas => "ideas",
        Lane::Specced => "specced",
        Lane::Ready => "ready",
        Lane::Working => "working",
        Lane::NeedsYou => "needs_you",
        Lane::Review => "review",
        Lane::Qa => "qa",
        Lane::ReadyToMerge => "ready_to_merge",
        Lane::Merged => "merged",
        Lane::Shipped => "shipped",
        Lane::Learned => "learned",
        Lane::Dropped => "dropped",
    }
}

fn main_column(lane: Lane) -> Option<i32> {
    match lane {
        Lane::Ideas => Some(0),
        Lane::Specced => Some(1),
        Lane::Ready => Some(2),
        Lane::Working => Some(3),
        Lane::Review => Some(4),
        Lane::Qa => Some(5),
        Lane::ReadyToMerge => Some(6),
        Lane::Merged => Some(7),
        Lane::Shipped => Some(8),
        Lane::Learned => Some(9),
        Lane::NeedsYou | Lane::Dropped => None,
    }
}

struct Draft {
    workflow: Workflow,
}

impl Draft {
    fn new(template_id: &str, template: &str) -> Self {
        let mut workflow = Workflow::blank(template_id);
        workflow.template = template.to_owned();
        workflow.template_id = template_id.to_owned();
        Self { workflow }
    }

    fn node(&mut self, id: &str, kind: NodeKind, name: &str, lane: Option<Lane>, x: i32, y: i32) {
        let mut node = new_node(id, kind, name, x, y);
        node.lane = lane;
        if let Some(lane) = lane {
            node.role_prompt = canvas::role_name(lane).to_owned();
        }
        self.workflow.nodes.push(node);
    }

    fn edge(&mut self, from: &str, to: &str, kind: FlowKind) {
        let kind_name = match kind {
            FlowKind::Success => "success",
            FlowKind::Failure => "failure",
            FlowKind::Wait => "wait",
            FlowKind::Loop => "loop",
        };
        self.workflow.edges.push(WorkflowEdge {
            id: format!("{from}>{to}:{kind_name}"),
            from: from.to_owned(),
            to: to.to_owned(),
            kind,
        });
    }

    fn chain(&mut self, ids: &[&str]) {
        for pair in ids.windows(2) {
            self.edge(pair[0], pair[1], FlowKind::Success);
        }
    }

    fn finish(self) -> Workflow {
        self.workflow
    }
}

fn software_factory_12_stage() -> Workflow {
    let mut draft = Draft::new("software-factory-12-stage", "Software factory 12-stage");
    for lane in Lane::ALL {
        let (x, y) = match main_column(lane) {
            Some(column) => (column * 200, 40),
            None if lane == Lane::NeedsYou => (600, 220),
            None => (2000, 220),
        };
        let kind = match lane {
            Lane::NeedsYou => NodeKind::HumanApproval,
            Lane::Review => NodeKind::Review,
            Lane::Qa => NodeKind::Qa,
            Lane::ReadyToMerge => NodeKind::Merge,
            Lane::Shipped => NodeKind::Script,
            Lane::Learned => NodeKind::LessonCapture,
            Lane::Dropped => NodeKind::Condition,
            _ => NodeKind::Agent,
        };
        draft.node(lane_key(lane), kind, lane.label(), Some(lane), x, y);
    }
    draft.node("rebuild", NodeKind::Loop, "Rebuild", None, 600, 400);
    for edge in canvas::template_edges() {
        match edge.kind {
            canvas::EdgeKind::Forward => {
                draft.edge(lane_key(edge.from), lane_key(edge.to), FlowKind::Success);
            }
            canvas::EdgeKind::Wait => {
                draft.edge(lane_key(edge.from), lane_key(edge.to), FlowKind::Wait);
            }
            canvas::EdgeKind::Resume => {
                draft.edge(lane_key(edge.from), lane_key(edge.to), FlowKind::Success);
            }
            canvas::EdgeKind::Return => {
                draft.edge(lane_key(edge.from), "rebuild", FlowKind::Failure);
            }
        }
    }
    draft.edge("rebuild", "working", FlowKind::Loop);
    draft.finish()
}

fn seven_agent_chain() -> Workflow {
    let mut draft = Draft::new("seven-agent-chain", "Seven-agent chain");
    let roles = [
        (
            "researcher",
            "Researcher",
            "Find the constraint and the files it touches.",
        ),
        (
            "spec-writer",
            "Spec writer",
            "Write the spec the board can approve.",
        ),
        (
            "story-writer",
            "Story writer",
            "Split the spec into one story with acceptance tests.",
        ),
        (
            "frontend-builder",
            "Frontend builder",
            "Build the visible part of the story.",
        ),
        (
            "backend-builder",
            "Backend builder",
            "Build the daemon part of the story.",
        ),
        (
            "test-verifier",
            "Test verifier",
            "Run the story's acceptance tests and keep the output.",
        ),
        (
            "validator",
            "Validator",
            "Check the story against the spec before review.",
        ),
    ];
    for (index, (id, name, prompt)) in roles.iter().enumerate() {
        draft.node(id, NodeKind::Agent, name, None, index as i32 * 200, 40);
        draft.workflow.nodes.last_mut().expect("node").role_prompt = (*prompt).to_owned();
    }
    draft.chain(&[
        "researcher",
        "spec-writer",
        "story-writer",
        "frontend-builder",
        "backend-builder",
        "test-verifier",
        "validator",
    ]);
    draft.finish()
}

fn bug_fix_loop() -> Workflow {
    let mut draft = Draft::new("bug-fix-loop", "Bug fix loop");
    draft.node("reproduce", NodeKind::Agent, "Reproduce", None, 0, 40);
    draft.node("test", NodeKind::Script, "Test", None, 200, 40);
    draft.node("check", NodeKind::Gate, "Check", None, 400, 40);
    draft.node("ship", NodeKind::Merge, "Ship", None, 600, 40);
    draft.node("again", NodeKind::Loop, "Again", None, 400, 220);
    draft.chain(&["reproduce", "test", "check", "ship"]);
    draft.edge("check", "again", FlowKind::Failure);
    draft.edge("again", "reproduce", FlowKind::Loop);
    draft.finish()
}

fn spec_to_pr_openspec() -> Workflow {
    let mut draft = Draft::new("spec-to-pr-openspec", "Spec to PR (OpenSpec)");
    let steps = [
        ("capture", "Capture", "Capture the change request."),
        (
            "spec",
            "Spec",
            "Write the change under openspec/changes and wait for approval.",
        ),
        ("implement", "Implement", "Implement the approved change."),
        (
            "review",
            "Review",
            "Ask a different model family to review.",
        ),
        (
            "open-pr",
            "Open PR",
            "Open the pull request. Merge stays on the board rules.",
        ),
    ];
    line_of_agents(&mut draft, &steps);
    draft.workflow.nodes[3].kind = NodeKind::Review;
    draft.workflow.nodes[4].kind = NodeKind::Merge;
    draft.finish()
}

fn spec_to_pr_spec_kit() -> Workflow {
    let mut draft = Draft::new("spec-to-pr-spec-kit", "Spec to PR (Spec Kit)");
    let steps = [
        ("specify", NodeKind::Agent, "Specify", "Write the spec."),
        (
            "plan",
            NodeKind::Agent,
            "Plan",
            "Write the plan from the spec.",
        ),
        (
            "tasks",
            NodeKind::Script,
            "Tasks",
            "List the tasks the plan names.",
        ),
        (
            "implement",
            NodeKind::Agent,
            "Implement",
            "Implement the tasks.",
        ),
        (
            "open-pr",
            NodeKind::Merge,
            "Open PR",
            "Open the pull request. Merge stays on the board rules.",
        ),
    ];
    for (index, (id, kind, name, prompt)) in steps.iter().enumerate() {
        draft.node(id, *kind, name, None, index as i32 * 200, 40);
        draft.workflow.nodes.last_mut().expect("node").role_prompt = (*prompt).to_owned();
    }
    draft.chain(&["specify", "plan", "tasks", "implement", "open-pr"]);
    draft.finish()
}

fn line_of_agents(draft: &mut Draft, steps: &[(&str, &str, &str)]) {
    for (index, (id, name, prompt)) in steps.iter().enumerate() {
        draft.node(id, NodeKind::Agent, name, None, index as i32 * 200, 40);
        draft.workflow.nodes.last_mut().expect("node").role_prompt = (*prompt).to_owned();
    }
    let ids: Vec<&str> = steps.iter().map(|step| step.0).collect();
    draft.chain(&ids);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Board;
    use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};

    fn kinds() -> BTreeSet<&'static str> {
        search_library("")
            .into_iter()
            .map(|entry| node_kind_name(entry.kind))
            .collect()
    }

    #[test]
    fn fr_5_1_node_library_lists_agent_script_gate_human_approval_review_qa_merge_condition_loop_parallel_join_subflow_memory_read_memory_write_and_lesson_capture(
    ) {
        let expected = [
            "agent",
            "script",
            "gate",
            "human_approval",
            "review",
            "qa",
            "merge",
            "condition",
            "loop",
            "parallel",
            "join",
            "subflow",
            "memory_read",
            "memory_write",
            "lesson_capture",
        ];
        assert_eq!(kinds(), expected.into_iter().collect());
        let mut workflow = Workflow::blank("kinds");
        for entry in search_library("") {
            let added = apply(
                &workflow,
                Op::AddNode {
                    kind: entry.kind,
                    x: 0,
                    y: 0,
                },
            )
            .expect("add");
            workflow = added.workflow;
        }
        assert_eq!(workflow.nodes.len(), 15);
    }

    #[test]
    fn fr_5_2_placing_an_agent_names_it_and_sets_role_prompt_model_skills_and_tools() {
        let workflow = Workflow::blank("place");
        let placed = apply(
            &workflow,
            Op::PlaceAgent {
                agent_id: "claude-code".into(),
                x: 12,
                y: 24,
            },
        )
        .expect("place");
        let node = &placed.workflow.nodes[0];
        assert_eq!(node.name, "Claude Code");
        assert_eq!(
            node.role_prompt,
            "Implement the card in its worktree and stop when the gate command exits."
        );
        assert_eq!(node.model, "anthropic");
        assert_eq!(node.skills, vec!["edit".to_owned(), "test".to_owned()]);
        assert_eq!(node.tools, vec!["shell".to_owned(), "editor".to_owned()]);
        assert_eq!(node.agent_id.as_deref(), Some("claude-code"));
        assert_eq!(node.x, 12);
        assert_eq!(node.y, 24);
        let missing = apply(
            &workflow,
            Op::PlaceAgent {
                agent_id: "not-an-agent".into(),
                x: 0,
                y: 0,
            },
        )
        .expect_err("unknown agent");
        assert_eq!(missing.code, "unknown_agent");
        assert_eq!(missing.node_id, "not-an-agent");
    }

    #[test]
    fn fr_5_3_lane_nodes_show_event_log_state_and_elapsed_time_without_token_or_cost() {
        let mut board = Board::default();
        start_builder(&mut board, "qa-fail");
        apply_event(
            &mut board,
            event(5, 100, "qa-fail", EventKind::AgentFinished),
        );
        apply_event(
            &mut board,
            event(
                6,
                200,
                "qa-fail",
                EventKind::ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".into(),
                },
            ),
        );
        apply_event(
            &mut board,
            event(
                7,
                300,
                "qa-fail",
                EventKind::QaResult {
                    passed: false,
                    evidence: "qa/fail".into(),
                },
            ),
        );
        let canvas = canvas::project(&board, 1_300);
        let workflow = instantiate("software-factory-12-stage", "factory-graph").unwrap();
        let live = overlay(&workflow, &canvas);
        let working = live.iter().find(|node| node.id == "working").unwrap();
        assert_eq!(working.state, StageState::Failed);
        assert_eq!(working.elapsed_ms, 1_000);
        assert_eq!(working.source, "event_log");
        let qa = live.iter().find(|node| node.id == "qa").unwrap();
        assert_eq!(qa.state, StageState::Idle);
        assert_eq!(qa.source, "event_log");
        let rebuild = live.iter().find(|node| node.id == "rebuild").unwrap();
        assert_eq!(rebuild.state, StageState::Idle);
        assert_eq!(rebuild.source, "unbound");
        let json = serde_json::to_value(&live).unwrap();
        let text = json.to_string();
        assert!(!text.contains("tokens"), "{text}");
        assert!(!text.contains("cost"), "{text}");
    }

    #[test]
    fn fr_5_4_workflow_json_round_trips_without_loss() {
        let mut workflow = instantiate("bug-fix-loop", "bug-fix").unwrap();
        workflow.version = 3;
        workflow.pending_commands.push(PendingCommand {
            action: "retry".into(),
            node_id: "check".into(),
            to: None,
            executed: false,
            label: MOCK.into(),
        });
        let json = serde_json::to_value(&workflow).unwrap();
        let text = serde_json::to_string(&json).unwrap();
        assert!(!text.contains("tokens") && !text.contains("cost"), "{text}");
        let back: Workflow = serde_json::from_value(json).unwrap();
        assert_eq!(back, workflow);
    }

    #[test]
    fn fr_5_5_templates_are_software_factory_12_stage_seven_agent_chain_bug_fix_loop_spec_to_pr_openspec_and_spec_to_pr_spec_kit(
    ) {
        let names: Vec<&str> = templates().iter().map(|info| info.name).collect();
        assert_eq!(
            names,
            vec![
                "Software factory 12-stage",
                "Seven-agent chain",
                "Bug fix loop",
                "Spec to PR (OpenSpec)",
                "Spec to PR (Spec Kit)",
            ]
        );
        for info in templates() {
            let workflow = instantiate(info.id, "factory-graph").unwrap();
            assert_eq!(workflow.template, info.name);
            validate(&workflow).unwrap_or_else(|faults| panic!("{} {faults:?}", info.id));
        }
        let seven = instantiate("seven-agent-chain", "factory-graph").unwrap();
        assert_eq!(seven.nodes.len(), 7);
        assert!(seven.nodes.iter().all(|node| node.kind == NodeKind::Agent));
        let factory = instantiate("software-factory-12-stage", "factory-graph").unwrap();
        assert_eq!(factory.nodes.len(), 13);
        assert!(factory
            .nodes
            .iter()
            .any(|node| node.id == "rebuild" && node.kind == NodeKind::Loop));
        let returns = factory
            .edges
            .iter()
            .filter(|edge| edge.kind == FlowKind::Failure)
            .map(|edge| edge.to.as_str())
            .collect::<Vec<_>>();
        assert!(returns.iter().all(|to| *to == "rebuild"), "{returns:?}");
    }

    #[test]
    fn fr_5_6_a_cycle_without_a_loop_node_is_refused_and_names_the_node() {
        let mut workflow = Workflow::blank("cycle");
        workflow = apply(
            &workflow,
            Op::AddNode {
                kind: NodeKind::Agent,
                x: 0,
                y: 0,
            },
        )
        .unwrap()
        .workflow;
        workflow = apply(
            &workflow,
            Op::AddNode {
                kind: NodeKind::Agent,
                x: 40,
                y: 0,
            },
        )
        .unwrap()
        .workflow;
        let left = workflow.nodes[0].id.clone();
        let right = workflow.nodes[1].id.clone();
        workflow = apply(
            &workflow,
            Op::Connect {
                from: left.clone(),
                to: right.clone(),
                kind: FlowKind::Success,
            },
        )
        .unwrap()
        .workflow;
        workflow = apply(
            &workflow,
            Op::Connect {
                from: right.clone(),
                to: left.clone(),
                kind: FlowKind::Loop,
            },
        )
        .unwrap()
        .workflow;
        let faults = validate(&workflow).expect_err("a loop edge is not a Loop node");
        assert!(
            faults.iter().any(|fault| {
                fault.code == "cycle_without_loop"
                    && (fault.node_id == left || fault.node_id == right)
            }),
            "{faults:?}"
        );
        let waited = wait_cycle();
        validate(&waited).expect("wait edges are not a cycle");
    }

    #[test]
    fn fr_5_6_a_gate_without_a_failure_edge_is_refused_and_names_the_node() {
        let workflow = apply(
            &Workflow::blank("gate"),
            Op::AddNode {
                kind: NodeKind::Gate,
                x: 0,
                y: 0,
            },
        )
        .unwrap()
        .workflow;
        let id = workflow.nodes[0].id.clone();
        let faults = validate(&workflow).expect_err("gate");
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].code, "gate_without_failure_edge");
        assert_eq!(faults[0].node_id, id);
        let mut with_failure = workflow.clone();
        with_failure = apply(
            &with_failure,
            Op::AddNode {
                kind: NodeKind::Loop,
                x: 20,
                y: 20,
            },
        )
        .unwrap()
        .workflow;
        let loop_id = with_failure.nodes[1].id.clone();
        with_failure = apply(
            &with_failure,
            Op::Connect {
                from: id,
                to: loop_id,
                kind: FlowKind::Failure,
            },
        )
        .unwrap()
        .workflow;
        validate(&with_failure).expect("gate with a failure edge");
    }

    #[test]
    fn fr_5_7_retry_rerun_from_and_send_back_are_recorded_and_not_executed() {
        let workflow = instantiate("software-factory-12-stage", "factory-graph").unwrap();
        let earlier = apply(
            &workflow,
            Op::Earlier {
                node_id: "working".into(),
            },
        )
        .unwrap()
        .earlier;
        assert_eq!(
            earlier,
            vec![
                "ideas".to_owned(),
                "needs_you".to_owned(),
                "ready".to_owned(),
                "specced".to_owned()
            ]
        );
        for action in ["retry", "rerun_from"] {
            let planned = plan_recovery(&workflow, action, "working", None, true).unwrap();
            let plan = planned.plan.expect("plan");
            assert!(!plan.executed);
            assert_eq!(plan.label, "MOCK");
            assert_eq!(plan.reason, NOT_RUN);
            assert!(!planned.workflow.pending_commands[0].executed);
            assert_eq!(planned.workflow.pending_commands[0].label, "MOCK");
        }
        let sent = plan_recovery(&workflow, "send_back", "working", Some("ready"), true).unwrap();
        assert_eq!(sent.plan.unwrap().to.as_deref(), Some("ready"));
        assert!(!sent.workflow.pending_commands[0].executed);
        let downstream = plan_recovery(&workflow, "send_back", "working", Some("shipped"), true)
            .expect_err("shipped is later");
        assert_eq!(downstream.code, "not_earlier");
        assert_eq!(downstream.node_id, "shipped");
        let idle = plan_recovery(&workflow, "retry", "ideas", None, false).expect_err("not failed");
        assert_eq!(idle.code, "no_live_failure");
        assert_eq!(idle.node_id, "ideas");
        let mut claimed = sent.workflow;
        claimed.pending_commands[0].executed = true;
        claimed.pending_commands[0].label = "done".into();
        let stored = for_storage(claimed);
        assert!(!stored.pending_commands[0].executed);
        assert_eq!(stored.pending_commands[0].label, "MOCK");
    }

    #[test]
    fn fr_5_8_node_search_groups_a_subflow_and_copy_paste_keeps_the_edges() {
        let found = search_library("memory");
        let titles: Vec<&str> = found.iter().map(|entry| entry.title).collect();
        assert_eq!(titles, vec!["Memory read", "Memory write"]);
        assert!(search_library("zzzz").is_empty());
        assert_eq!(search_library("").len(), 15);

        let mut workflow = Workflow::blank("group");
        workflow = apply(
            &workflow,
            Op::AddNode {
                kind: NodeKind::Agent,
                x: 10,
                y: 10,
            },
        )
        .unwrap()
        .workflow;
        workflow = apply(
            &workflow,
            Op::AddNode {
                kind: NodeKind::Script,
                x: 30,
                y: 10,
            },
        )
        .unwrap()
        .workflow;
        let left = workflow.nodes[0].id.clone();
        let right = workflow.nodes[1].id.clone();
        workflow = apply(
            &workflow,
            Op::Connect {
                from: left.clone(),
                to: right.clone(),
                kind: FlowKind::Success,
            },
        )
        .unwrap()
        .workflow;
        let grouped = apply(
            &workflow,
            Op::Group {
                node_ids: vec![left.clone(), right.clone()],
                name: "Build".into(),
            },
        )
        .unwrap();
        let subflow = grouped.added_id.expect("subflow");
        assert_eq!(
            grouped
                .workflow
                .nodes
                .iter()
                .find(|node| node.id == subflow)
                .unwrap()
                .kind,
            NodeKind::Subflow
        );
        assert!(grouped
            .workflow
            .nodes
            .iter()
            .any(|node| { node.id == left && node.group.as_deref() == Some(subflow.as_str()) }));

        let copied = apply(
            &grouped.workflow,
            Op::Copy {
                node_ids: vec![left, right],
            },
        )
        .unwrap();
        let clipboard = copied.clipboard.expect("clipboard");
        assert_eq!(clipboard.edges.len(), 1);
        let pasted = apply(
            &Workflow::blank("other"),
            Op::Paste {
                clipboard,
                x: 5,
                y: 7,
            },
        )
        .unwrap();
        assert_eq!(pasted.workflow.nodes.len(), 2);
        assert_eq!(pasted.workflow.edges.len(), 1);
        assert_eq!(pasted.workflow.nodes[0].x, 15);
        assert_eq!(pasted.workflow.nodes[0].y, 17);
        assert!(pasted
            .workflow
            .nodes
            .iter()
            .all(|node| node.group.is_none()));
        let report = run_report(&instantiate("bug-fix-loop", "bug-fix").unwrap());
        assert!(!report.executed);
        assert_eq!(report.label, "MOCK");
        assert!(report.faults.is_empty());
    }

    fn wait_cycle() -> Workflow {
        let mut workflow = Workflow::blank("wait");
        workflow = apply(
            &workflow,
            Op::AddNode {
                kind: NodeKind::Agent,
                x: 0,
                y: 0,
            },
        )
        .unwrap()
        .workflow;
        workflow = apply(
            &workflow,
            Op::AddNode {
                kind: NodeKind::HumanApproval,
                x: 20,
                y: 0,
            },
        )
        .unwrap()
        .workflow;
        let left = workflow.nodes[0].id.clone();
        let right = workflow.nodes[1].id.clone();
        workflow = apply(
            &workflow,
            Op::Connect {
                from: left.clone(),
                to: right.clone(),
                kind: FlowKind::Wait,
            },
        )
        .unwrap()
        .workflow;
        apply(
            &workflow,
            Op::Connect {
                from: right,
                to: left,
                kind: FlowKind::Wait,
            },
        )
        .unwrap()
        .workflow
    }

    fn event(seq: u64, ts: i64, card: &str, kind: EventKind) -> Envelope {
        Envelope {
            id: format!("c{seq}"),
            seq,
            ts_ms: ts,
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: "jarvis".into(),
                card_id: card.into(),
                agent_id: Some("devon".into()),
                ..Correlation::default()
            },
            kind,
        }
    }

    fn apply_event(board: &mut Board, event: Envelope) {
        board.apply(&event).unwrap_or_else(|err| panic!("{err:?}"));
    }

    fn start_builder(board: &mut Board, card: &str) {
        apply_event(
            board,
            event(1, 0, card, EventKind::IdeaCaptured { title: card.into() }),
        );
        apply_event(
            board,
            event(
                2,
                10,
                card,
                EventKind::SpecApproved {
                    spec_ref: format!("openspec/changes/{card}"),
                    size: TaskSize::M,
                    touched_paths: vec![],
                },
            ),
        );
        apply_event(board, event(3, 20, card, EventKind::TaskReady));
        apply_event(
            board,
            event(
                4,
                30,
                card,
                EventKind::AgentStarted {
                    family: ModelFamily::Anthropic,
                    workspace: Workspace::Worktree {
                        path: "/wt/x".into(),
                    },
                    branch: format!("jarvis/{card}"),
                },
            ),
        );
    }

    #[test]
    fn move_node_disconnect_remove_node_and_place_custom_agent_mutate_graph_cleanly() {
        let workflow = Workflow::blank("visual");
        let custom = apply(
            &workflow,
            Op::PlaceCustomAgent {
                agent_id: "qa-ninja".into(),
                name: "QA Ninja".into(),
                role_prompt: "Verify acceptance criteria in a real browser.".into(),
                model: "gpt-5.4".into(),
                skills: vec!["playwright".into()],
                tools: vec!["browser".into()],
                x: 80,
                y: 120,
            },
        )
        .expect("place custom agent");
        let first_id = custom.added_id.clone().expect("added id");
        assert_eq!(custom.workflow.nodes[0].name, "QA Ninja");
        assert_eq!(
            custom.workflow.nodes[0].agent_id.as_deref(),
            Some("qa-ninja")
        );

        let moved = apply(
            &custom.workflow,
            Op::MoveNode {
                id: first_id.clone(),
                x: 340,
                y: 220,
            },
        )
        .expect("move node");
        assert_eq!(moved.workflow.nodes[0].x, 340);
        assert_eq!(moved.workflow.nodes[0].y, 220);

        let second = apply(
            &moved.workflow,
            Op::AddNode {
                kind: NodeKind::Review,
                x: 600,
                y: 220,
            },
        )
        .expect("add review");
        let second_id = second.added_id.clone().expect("second id");

        let connected = apply(
            &second.workflow,
            Op::Connect {
                from: first_id.clone(),
                to: second_id.clone(),
                kind: FlowKind::Success,
            },
        )
        .expect("connect");
        let edge_id = connected.added_id.clone().expect("edge id");
        assert_eq!(connected.workflow.edges.len(), 1);

        let disconnected =
            apply(&connected.workflow, Op::Disconnect { edge_id }).expect("disconnect");
        assert!(disconnected.workflow.edges.is_empty());

        let reconnected = apply(
            &disconnected.workflow,
            Op::Connect {
                from: first_id.clone(),
                to: second_id.clone(),
                kind: FlowKind::Success,
            },
        )
        .expect("reconnect");
        let removed = apply(
            &reconnected.workflow,
            Op::RemoveNode {
                id: first_id.clone(),
            },
        )
        .expect("remove node");
        assert_eq!(removed.workflow.nodes.len(), 1);
        assert!(removed.workflow.edges.is_empty());
    }
}
