//! Load and refuse a workflow before anything runs it.
//!
//! A pass-edge cycle needs a Loop node. A failure edge back to an earlier node is the
//! return path (retry, or send work back), so it is not treated as that cycle.
//! Gate and QA nodes must name a failure edge. A gate with nowhere to send a failure
//! is refused.

use serde::{Deserialize, Serialize};

/// Same text the board stores when a checkout has no `gates.json`.
pub const NO_GATES_CONFIGURED: &str = "no gates configured";

const TEMPLATE: &str = include_str!("../../../factory/templates/software-factory-12-stage.json");

/// The shipped software-factory 12-stage template.
pub fn template_source() -> &'static str {
    TEMPLATE
}

/// The shipped template, parsed and validated.
pub fn software_factory_12_stage() -> Workflow {
    Workflow::load(TEMPLATE).expect("software-factory 12-stage template is valid")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub note: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: NodeType,
    pub title: String,
    pub stage: u32,
    pub activity: Activity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(rename = "pass")]
    pub pass_event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub fail_on_false: bool,
    /// A gate that emits one event per command stays here until a later stage event closes it.
    #[serde(default, rename = "open", skip_serializing_if = "is_false")]
    pub stays_open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook: Option<Hook>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hook {
    pub kind: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub when: When,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    Pass,
    Fail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Wait,
    Run,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeType {
    Agent,
    Script,
    Gate,
    HumanApproval,
    ReviewOtherFamily,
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

impl NodeType {
    pub fn as_str(self) -> &'static str {
        match self {
            NodeType::Agent => "agent",
            NodeType::Script => "script",
            NodeType::Gate => "gate",
            NodeType::HumanApproval => "human_approval",
            NodeType::ReviewOtherFamily => "review_other_family",
            NodeType::Qa => "qa",
            NodeType::Merge => "merge",
            NodeType::Condition => "condition",
            NodeType::Loop => "loop",
            NodeType::Parallel => "parallel",
            NodeType::Join => "join",
            NodeType::Subflow => "subflow",
            NodeType::MemoryRead => "memory_read",
            NodeType::MemoryWrite => "memory_write",
            NodeType::LessonCapture => "lesson_capture",
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Workflow {
    /// Parse workflow JSON. Does not apply the run rules.
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|err| err.to_string())
    }

    /// Parse and refuse a workflow that must not run.
    pub fn load(text: &str) -> Result<Self, String> {
        let workflow = Self::parse(text)?;
        workflow.validate()?;
        Ok(workflow)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        for node in &self.nodes {
            if !seen.insert(node.id.as_str()) {
                return Err(format!("duplicate node {}", node.id));
            }
            if node.hook.is_some() && node.node_type != NodeType::Gate {
                return Err(format!("hook on non-gate node {}", node.id));
            }
        }
        let mut pass_count = std::collections::BTreeMap::<&str, usize>::new();
        let mut fail_count = std::collections::BTreeMap::<&str, usize>::new();
        for edge in &self.edges {
            if !seen.contains(edge.from.as_str()) {
                return Err(format!("edge from unknown node {}", edge.from));
            }
            if !seen.contains(edge.to.as_str()) {
                return Err(format!("edge to unknown node {}", edge.to));
            }
            let bucket = match edge.when {
                When::Pass => &mut pass_count,
                When::Fail => &mut fail_count,
            };
            *bucket.entry(edge.from.as_str()).or_insert(0) += 1;
        }
        for (id, count) in &pass_count {
            if *count > 1 {
                return Err(format!("node {id} has more than one pass edge"));
            }
        }
        for (id, count) in &fail_count {
            if *count > 1 {
                return Err(format!("node {id} has more than one failure edge"));
            }
        }
        for node in &self.nodes {
            if matches!(node.node_type, NodeType::Gate | NodeType::Qa)
                && !fail_count.contains_key(node.id.as_str())
            {
                return Err(format!(
                    "{} {} has no failure edge",
                    node.node_type.as_str(),
                    node.id
                ));
            }
        }
        self.reject_pass_cycles()
    }

    /// Walk pass edges only. Failure edges are the return path, not an execution loop.
    fn reject_pass_cycles(&self) -> Result<(), String> {
        let mut color = vec![0u8; self.nodes.len()];
        for start in 0..self.nodes.len() {
            if color[start] != 0 {
                continue;
            }
            let mut stack = Vec::new();
            self.walk_pass(start, &mut color, &mut stack)?;
        }
        Ok(())
    }

    fn walk_pass(
        &self,
        index: usize,
        color: &mut [u8],
        stack: &mut Vec<usize>,
    ) -> Result<(), String> {
        color[index] = 1;
        stack.push(index);
        if let Some(next) = self.pass_target(index) {
            if color[next] == 1 {
                let at = stack.iter().position(|item| *item == next).unwrap_or(0);
                let has_loop = stack[at..]
                    .iter()
                    .any(|item| self.nodes[*item].node_type == NodeType::Loop);
                if !has_loop {
                    return Err(format!(
                        "cycle without a loop node at {}",
                        self.nodes[next].id
                    ));
                }
            } else if color[next] == 0 {
                self.walk_pass(next, color, stack)?;
            }
        }
        stack.pop();
        color[index] = 2;
        Ok(())
    }

    pub(crate) fn pass_target(&self, index: usize) -> Option<usize> {
        let id = &self.nodes[index].id;
        let edge = self
            .edges
            .iter()
            .find(|edge| edge.from == *id && edge.when == When::Pass)?;
        self.nodes.iter().position(|node| node.id == edge.to)
    }
}
