//! Fold a card's event log into live node state.
//!
//! Nothing here is stored. Replaying the same events produces the same nodes.
//! A failing QA result follows that node's failure edge back to build and clears
//! the stages in between, which must run again. Passing is only recorded when the
//! event says so: a missing gate run is skipped, and a same-family review does not
//! pass the review node.

use jarvis_events::{Envelope, EventKind, ModelFamily};
use serde::Serialize;

use crate::template::{Activity, NodeType, When, Workflow, NO_GATES_CONFIGURED};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    Idle,
    Running,
    Waiting,
    Passed,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NodeProjection {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: NodeType,
    pub title: String,
    pub stage: u32,
    pub state: NodeState,
    pub elapsed_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The event log has no token count. This stays null.
    pub tokens: Option<i64>,
    /// The event log has no cost. This stays null.
    pub cost: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Projection {
    pub template_id: String,
    pub name: String,
    /// Always `event-log`. Node state is this fold, not a second store.
    pub source: &'static str,
    pub active_node: Option<String>,
    pub returned_to: Option<String>,
    pub halted: Option<String>,
    /// Fields the log can support.
    pub measured: &'static [&'static str],
    /// Fields with no event behind them. Callers must label these MOCK.
    pub mock: &'static [&'static str],
    pub nodes: Vec<NodeProjection>,
}

/// Project `events` (one card, seq order) through `workflow` at `now_ms`.
pub fn project(workflow: &Workflow, events: &[Envelope], now_ms: i64) -> Projection {
    let mut live = Live::new(workflow.nodes.len());
    for event in events {
        if live.halted.is_some() {
            break;
        }
        live.observe(event);
        live.fold(workflow, event);
    }
    live.view(workflow, now_ms)
}

struct Live {
    state: Vec<NodeState>,
    entered: Vec<Option<i64>>,
    left: Vec<Option<i64>>,
    detail: Vec<Option<String>>,
    active: Option<usize>,
    returned_to: Option<usize>,
    halted: Option<String>,
    author: Option<ModelFamily>,
    merge_approved: bool,
    gate_saw_any: bool,
    paused: bool,
}

impl Live {
    fn new(len: usize) -> Self {
        Self {
            state: vec![NodeState::Idle; len],
            entered: vec![None; len],
            left: vec![None; len],
            detail: vec![None; len],
            active: None,
            returned_to: None,
            halted: None,
            author: None,
            merge_approved: false,
            gate_saw_any: false,
            paused: false,
        }
    }

    fn observe(&mut self, event: &Envelope) {
        if let EventKind::AgentStarted { family, .. } = &event.kind {
            self.author = Some(family.clone());
        }
    }

    fn fold(&mut self, workflow: &Workflow, event: &Envelope) {
        if let EventKind::Dropped { reason } = &event.kind {
            self.halted = Some(reason.clone());
            self.active = None;
            return;
        }
        if let EventKind::MergeApproved { by } = &event.kind {
            self.merge_approved = true;
            if let Some(index) = self.active {
                if workflow.nodes[index].hold.as_deref() == Some("merge_approved") {
                    self.detail[index] = Some(format!("approved by {by}"));
                }
            }
            return;
        }
        if self.active.is_none() {
            self.boot(workflow, event);
            return;
        }
        for _ in 0..=workflow.nodes.len() {
            let Some(index) = self.active else {
                return;
            };
            match self.classify(workflow, index, event) {
                Step::Consumed => return,
                Step::Forward => {
                    self.leave_unvisited(workflow, index, event.ts_ms);
                    if self.active.is_none() {
                        return;
                    }
                }
                Step::Ignore => return,
            }
        }
    }

    fn boot(&mut self, workflow: &Workflow, event: &Envelope) {
        let name = kind_name(&event.kind);
        if workflow.nodes[0].pass_event == name {
            self.mark(0, NodeState::Passed, event.ts_ms);
            self.advance(workflow, 0, event.ts_ms);
        }
    }

    fn classify(&mut self, workflow: &Workflow, index: usize, event: &Envelope) -> Step {
        let name = kind_name(&event.kind);
        let ts = event.ts_ms;
        match &event.kind {
            EventKind::AgentNeedsInput { reason } => {
                self.paused = self.state[index] == NodeState::Running;
                self.state[index] = NodeState::Waiting;
                self.detail[index] = Some(reason.clone());
                return Step::Consumed;
            }
            EventKind::AgentResumed => {
                if self.paused {
                    self.state[index] = NodeState::Running;
                    self.paused = false;
                }
                self.detail[index] = None;
                return Step::Consumed;
            }
            EventKind::Blocked { reason }
                if reason == NO_GATES_CONFIGURED
                    && workflow.nodes[index].node_type == NodeType::Gate
                    && workflow.nodes[index].stays_open =>
            {
                self.state[index] = NodeState::Waiting;
                self.detail[index] = Some(reason.clone());
                return Step::Consumed;
            }
            _ => {}
        }

        let node = &workflow.nodes[index];
        if node.start.as_deref() == Some(name) {
            self.state[index] = NodeState::Running;
            return Step::Consumed;
        }
        if node.pass_event != name {
            if self.later_listens(workflow, index, name) {
                return Step::Forward;
            }
            return Step::Ignore;
        }
        if let EventKind::ReviewVerdict { family, .. } = &event.kind {
            if self.author.as_ref() == Some(family) {
                self.detail[index] = Some("same family review".to_owned());
                return Step::Consumed;
            }
        }
        if node.fail_on_false && is_failure(&event.kind) {
            if node.stays_open {
                self.gate_saw_any = true;
            }
            self.fail_to(workflow, index, ts);
            return Step::Consumed;
        }
        if node.stays_open {
            self.gate_saw_any = true;
            self.state[index] = NodeState::Running;
            return Step::Consumed;
        }
        if node.node_type == NodeType::Merge && !self.merge_approved {
            self.detail[index] = Some("merge without approval".to_owned());
            return Step::Consumed;
        }
        self.mark(index, NodeState::Passed, ts);
        self.advance(workflow, index, ts);
        Step::Consumed
    }

    fn later_listens(&self, workflow: &Workflow, from: usize, name: &str) -> bool {
        let mut cursor = from;
        for _ in 0..workflow.nodes.len() {
            let Some(next) = workflow.pass_target(cursor) else {
                return false;
            };
            let node = &workflow.nodes[next];
            if node.pass_event == name || node.start.as_deref() == Some(name) {
                return true;
            }
            cursor = next;
        }
        false
    }

    fn leave_unvisited(&mut self, workflow: &Workflow, index: usize, ts: i64) {
        if workflow.nodes[index].stays_open {
            self.finalize_open(workflow, index, ts);
            return;
        }
        self.mark(index, NodeState::Skipped, ts);
        self.advance(workflow, index, ts);
    }

    fn finalize_open(&mut self, workflow: &Workflow, index: usize, ts: i64) {
        if self.gate_saw_any {
            self.mark(index, NodeState::Passed, ts);
        } else {
            self.mark(index, NodeState::Skipped, ts);
        }
        self.gate_saw_any = false;
        self.advance(workflow, index, ts);
    }

    fn fail_to(&mut self, workflow: &Workflow, from: usize, ts: i64) {
        self.mark(from, NodeState::Failed, ts);
        let Some(target) = self.fail_target(workflow, from) else {
            self.active = None;
            return;
        };
        let mut cursor = target;
        for _ in 0..workflow.nodes.len() {
            let Some(next) = workflow.pass_target(cursor) else {
                break;
            };
            if next == from {
                break;
            }
            self.state[next] = NodeState::Idle;
            self.entered[next] = None;
            self.left[next] = None;
            self.detail[next] = None;
            cursor = next;
        }
        let reason = format!("returned from {}", workflow.nodes[from].id);
        self.activate(workflow, target, ts);
        self.detail[target] = Some(reason);
        self.returned_to = Some(target);
    }

    fn fail_target(&self, workflow: &Workflow, from: usize) -> Option<usize> {
        let id = &workflow.nodes[from].id;
        let edge = workflow
            .edges
            .iter()
            .find(|edge| edge.from == *id && edge.when == When::Fail)?;
        workflow.nodes.iter().position(|node| node.id == edge.to)
    }

    fn advance(&mut self, workflow: &Workflow, from: usize, ts: i64) {
        self.returned_to = None;
        self.paused = false;
        match workflow.pass_target(from) {
            Some(next) => self.activate(workflow, next, ts),
            None => self.active = None,
        }
    }

    fn activate(&mut self, workflow: &Workflow, index: usize, ts: i64) {
        self.active = Some(index);
        self.entered[index] = Some(ts);
        self.left[index] = None;
        self.detail[index] = None;
        self.paused = false;
        if workflow.nodes[index].stays_open {
            self.gate_saw_any = false;
        }
        self.state[index] = match workflow.nodes[index].activity {
            Activity::Wait => NodeState::Waiting,
            Activity::Run => NodeState::Running,
        };
    }

    fn mark(&mut self, index: usize, state: NodeState, ts: i64) {
        if self.entered[index].is_none() {
            self.entered[index] = Some(ts);
        }
        self.left[index] = Some(ts);
        self.state[index] = state;
    }

    fn view(&self, workflow: &Workflow, now_ms: i64) -> Projection {
        let nodes = workflow
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| NodeProjection {
                id: node.id.clone(),
                node_type: node.node_type,
                title: node.title.clone(),
                stage: node.stage,
                state: self.state[index],
                elapsed_ms: elapsed(self.entered[index], self.left[index], now_ms),
                detail: self.detail[index].clone(),
                tokens: None,
                cost: None,
            })
            .collect();
        Projection {
            template_id: workflow.id.clone(),
            name: workflow.name.clone(),
            source: "event-log",
            active_node: self.active.map(|index| workflow.nodes[index].id.clone()),
            returned_to: self
                .returned_to
                .map(|index| workflow.nodes[index].id.clone()),
            halted: self.halted.clone(),
            measured: &["state", "elapsed_ms"],
            mock: &["tokens", "cost"],
            nodes,
        }
    }
}

enum Step {
    Consumed,
    Forward,
    Ignore,
}

fn elapsed(entered: Option<i64>, left: Option<i64>, now_ms: i64) -> i64 {
    let Some(start) = entered else {
        return 0;
    };
    left.unwrap_or(now_ms).saturating_sub(start)
}

fn is_failure(kind: &EventKind) -> bool {
    match kind {
        EventKind::GateResult {
            passed, advisory, ..
        } => !passed && !advisory,
        EventKind::ReviewVerdict { passed, .. } | EventKind::QaResult { passed, .. } => !passed,
        EventKind::CiResult { passed } => !passed,
        _ => false,
    }
}

fn kind_name(kind: &EventKind) -> &'static str {
    match kind {
        EventKind::IdeaCaptured { .. } => "idea_captured",
        EventKind::SpecApproved { .. } => "spec_approved",
        EventKind::TaskReady => "task_ready",
        EventKind::AgentStarted { .. } => "agent_started",
        EventKind::AgentNeedsInput { .. } => "agent_needs_input",
        EventKind::AgentResumed => "agent_resumed",
        EventKind::AgentFinished => "agent_finished",
        EventKind::GateResult { .. } => "gate_result",
        EventKind::FactoryObserved { .. } => "factory_observed",
        EventKind::ReviewVerdict { .. } => "review_verdict",
        EventKind::HunkDecision { .. } => "hunk_decision",
        EventKind::QaResult { .. } => "qa_result",
        EventKind::QaStarted { .. } => "qa_started",
        EventKind::QaPassed { .. } => "qa_passed",
        EventKind::QaReturnToBuild { .. } => "qa_return_to_build",
        EventKind::PrOpened { .. } => "pr_opened",
        EventKind::CiResult { .. } => "ci_result",
        EventKind::MergeApproved { .. } => "merge_approved",
        EventKind::Merged { .. } => "merged",
        EventKind::Deployed { .. } => "deployed",
        EventKind::LessonCaptured { .. } => "lesson_captured",
        EventKind::Blocked { .. } => "blocked",
        EventKind::Unblocked => "unblocked",
        EventKind::Dropped { .. } => "dropped",
        EventKind::CardArchived { .. } => "card_archived",
        EventKind::CardRestored => "card_restored",
    }
}
