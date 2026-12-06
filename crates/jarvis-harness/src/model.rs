//! Harness file and the studio projection.
//!
//! `memory_policy` is a string on the harness file (which policy a role claims).
//! Memory banks themselves are not stored or queried here.

use serde::{Deserialize, Serialize};

/// Shown wherever the studio would otherwise invent live fleet numbers.
pub const LIVE_FLEET_METRICS_LABEL: &str = "MOCK";

/// Shown wherever a promotion would otherwise claim a live deploy.
pub const PROMOTION_DEPLOY_LABEL: &str = "MOCK";

/// Recorded effect of promote and rollback in this scaffold.
pub const PROMOTION_EFFECT: &str = "stub";

/// Who is asking. Agents can publish a candidate. They cannot edit production,
/// the frozen eval set, or approve a promotion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Actor {
    Agent { id: String },
    Human { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopBudgets {
    pub max_iterations: u32,
    pub max_tokens: u64,
}

/// One semantic version of a harness, stored as a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessFile {
    pub id: String,
    pub version: String,
    pub instructions: String,
    pub model_routing: String,
    pub context_policy: String,
    pub memory_policy: String,
    pub skills: Vec<String>,
    pub tools: Vec<String>,
    pub permissions: Vec<String>,
    pub loop_budgets: LoopBudgets,
    pub stop_conditions: Vec<String>,
}

/// A case in the project's frozen evaluation set.
///
/// `tool_calls` and `model_responses` are the recording from the run that
/// froze the case. They are empty when a human imports a case with no trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalCase {
    pub id: String,
    pub title: String,
    pub mandatory: bool,
    pub input: String,
    pub tool_calls: Vec<String>,
    pub model_responses: Vec<String>,
}

/// A failed run offered as a regression case. Replay reads the recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedRun {
    pub run_id: String,
    pub failed: bool,
    pub harness_version: String,
    pub case_id: String,
    pub title: String,
    pub mandatory: bool,
    pub input: String,
    pub tool_calls: Vec<String>,
    pub model_responses: Vec<String>,
    pub passed: bool,
    pub cost: u64,
    pub tokens: u64,
    pub duration_ms: u64,
}

/// Metrics for one harness version on one frozen case. Supplied by the daemon
/// from a recording. The studio does not produce these by calling a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trace {
    pub version: String,
    pub case_id: String,
    pub passed: bool,
    pub cost: u64,
    pub tokens: u64,
    pub duration_ms: u64,
    pub tool_calls: Vec<String>,
    pub model_responses: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayReport {
    pub candidate: String,
    pub baseline: String,
    pub candidate_passed: u32,
    pub baseline_passed: u32,
    pub case_count: u32,
    pub candidate_cost: u64,
    pub baseline_cost: u64,
    pub candidate_tokens: u64,
    pub baseline_tokens: u64,
    pub candidate_duration_ms: u64,
    pub baseline_duration_ms: u64,
    pub model_calls: u64,
    pub mandatory_regressions: Vec<String>,
    pub passed: bool,
    /// `recorded`: sums of stored traces. Never a live model run.
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalAction {
    Promote,
    Rollback,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub action: ApprovalAction,
    pub version: String,
    pub by: String,
    pub evidence: String,
    /// Always false in this scaffold. The pointer change is recorded only.
    pub deployed_to_live_agents: bool,
    /// Always [`PROMOTION_EFFECT`].
    pub effect: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub card_id: String,
    pub version: String,
    pub bucket: u8,
    pub share_percent: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffReport {
    pub from: String,
    pub to: String,
    pub changes: Vec<FieldChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRecord {
    pub path: String,
    pub file: HarnessFile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalView {
    pub frozen: bool,
    /// Agents cannot edit the set. This stays false before and after freeze.
    pub agents_can_edit: bool,
    pub cases: Vec<EvalCase>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferView {
    pub id: String,
    pub run_id: String,
    pub case_id: String,
    pub harness_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolloutView {
    pub candidate: String,
    pub baseline: String,
    pub share_percent: u8,
    pub live_fleet_metrics: String,
    pub live_agents_connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub seq: u64,
    pub kind: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub project: String,
    pub harness_id: Option<String>,
    pub production: Option<String>,
    pub versions: Vec<VersionRecord>,
    pub eval_set: EvalView,
    pub offers: Vec<OfferView>,
    pub replay: Option<ReplayReport>,
    pub rollout: Option<RolloutView>,
    pub approvals: Vec<Approval>,
    pub audit: Vec<AuditEntry>,
    pub mock_live_fleet_metrics: String,
    pub mock_promotion_deploy: String,
    pub promotion_effect: String,
    pub deployed_to_live_agents: bool,
}
