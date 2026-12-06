//! Append-only harness log and its projection.
//!
//! Production moves only through [`Studio::promote`] and [`Studio::rollback`].
//! Both require a human and non-empty evidence. Neither one starts an agent.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::diff::diff_files;
use crate::model::{
    Actor, Approval, ApprovalAction, Assignment, AuditEntry, DiffReport, EvalCase, EvalView,
    FailedRun, HarnessFile, OfferView, ReplayReport, RolloutView, Snapshot, Trace, VersionRecord,
    LIVE_FLEET_METRICS_LABEL, PROMOTION_DEPLOY_LABEL, PROMOTION_EFFECT,
};

/// Why a studio command was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reject {
    InvalidVersion(String),
    VersionExists(String),
    UnknownVersion(String),
    InvalidId(String),
    HarnessIdMismatch,
    EmptyActor,
    EmptyInput,
    AgentProductionEdit,
    DirectProductionEdit,
    AgentEvalEdit,
    FrozenEval,
    NoEvalSet,
    DuplicateCase,
    RunDidNotFail,
    UnknownOffer,
    OfferExists,
    AgentCannotAccept,
    CaseExists,
    UnknownCase,
    TraceExists,
    MissingTrace { version: String, case_id: String },
    NoProduction,
    EmptyEval,
    CandidateIsProduction,
    ReplayNotPassed,
    RolloutActive,
    ShareOutOfRange,
    NoRollout,
    AgentCannotApprove,
    MissingEvidence,
    AlreadyProduction,
    NothingToRollBack,
}

impl Reject {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidVersion(_) => "invalid_version",
            Self::VersionExists(_) => "version_exists",
            Self::UnknownVersion(_) => "unknown_version",
            Self::InvalidId(_) => "invalid_id",
            Self::HarnessIdMismatch => "harness_id_mismatch",
            Self::EmptyActor => "empty_actor",
            Self::EmptyInput => "empty_input",
            Self::AgentProductionEdit => "agent_production_edit",
            Self::DirectProductionEdit => "direct_production_edit",
            Self::AgentEvalEdit => "agent_eval_edit",
            Self::FrozenEval => "frozen_eval",
            Self::NoEvalSet => "no_eval_set",
            Self::DuplicateCase => "duplicate_case",
            Self::RunDidNotFail => "run_did_not_fail",
            Self::UnknownOffer => "unknown_offer",
            Self::OfferExists => "offer_exists",
            Self::AgentCannotAccept => "agent_cannot_accept",
            Self::CaseExists => "case_exists",
            Self::UnknownCase => "unknown_case",
            Self::TraceExists => "trace_exists",
            Self::MissingTrace { .. } => "missing_trace",
            Self::NoProduction => "no_production",
            Self::EmptyEval => "empty_eval",
            Self::CandidateIsProduction => "candidate_is_production",
            Self::ReplayNotPassed => "replay_not_passed",
            Self::RolloutActive => "rollout_active",
            Self::ShareOutOfRange => "share_out_of_range",
            Self::NoRollout => "no_rollout",
            Self::AgentCannotApprove => "agent_cannot_approve",
            Self::MissingEvidence => "missing_evidence",
            Self::AlreadyProduction => "already_production",
            Self::NothingToRollBack => "nothing_to_roll_back",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::InvalidVersion(raw) => format!("invalid semantic version: {raw}"),
            Self::VersionExists(version) => format!("version already exists: {version}"),
            Self::UnknownVersion(version) => format!("unknown version: {version}"),
            Self::InvalidId(label) => format!("invalid {label}"),
            Self::HarnessIdMismatch => "harness id does not match the studio".to_owned(),
            Self::EmptyActor => "actor id is empty".to_owned(),
            Self::EmptyInput => "regression input is empty".to_owned(),
            Self::AgentProductionEdit => "agent cannot change the production harness".to_owned(),
            Self::DirectProductionEdit => {
                "production harness changes only with human approval".to_owned()
            }
            Self::AgentEvalEdit => "agent cannot edit the frozen evaluation set".to_owned(),
            Self::FrozenEval => "frozen evaluation set cannot be edited".to_owned(),
            Self::NoEvalSet => "no frozen evaluation set".to_owned(),
            Self::DuplicateCase => "duplicate evaluation case id".to_owned(),
            Self::RunDidNotFail => "run did not fail".to_owned(),
            Self::UnknownOffer => "unknown regression offer".to_owned(),
            Self::OfferExists => "regression offer already exists".to_owned(),
            Self::AgentCannotAccept => "agent cannot freeze a regression case".to_owned(),
            Self::CaseExists => "evaluation case already frozen".to_owned(),
            Self::UnknownCase => "unknown evaluation case".to_owned(),
            Self::TraceExists => "trace already recorded".to_owned(),
            Self::MissingTrace { version, case_id } => {
                format!("no recording for {version} case {case_id}")
            }
            Self::NoProduction => "no production harness".to_owned(),
            Self::EmptyEval => "frozen evaluation set is empty".to_owned(),
            Self::CandidateIsProduction => "candidate is the production version".to_owned(),
            Self::ReplayNotPassed => "replay has not passed".to_owned(),
            Self::RolloutActive => "a gray rollout is already active".to_owned(),
            Self::ShareOutOfRange => "rollout share must be from 1 to 100".to_owned(),
            Self::NoRollout => "no gray rollout is active".to_owned(),
            Self::AgentCannotApprove => "agent cannot approve a harness change".to_owned(),
            Self::MissingEvidence => "missing evidence".to_owned(),
            Self::AlreadyProduction => "version is already production".to_owned(),
            Self::NothingToRollBack => "no production harness to roll back".to_owned(),
        }
    }

    /// True when the refusal was appended to the harness log.
    pub fn recorded(&self) -> bool {
        matches!(
            self,
            Self::AgentProductionEdit
                | Self::DirectProductionEdit
                | Self::AgentEvalEdit
                | Self::FrozenEval
                | Self::AgentCannotAccept
                | Self::AgentCannotApprove
        )
    }
}

#[derive(Debug)]
pub enum StudioError {
    Reject(Reject),
    Store(String),
}

impl From<Reject> for StudioError {
    fn from(reject: Reject) -> Self {
        Self::Reject(reject)
    }
}

impl From<std::io::Error> for StudioError {
    fn from(err: std::io::Error) -> Self {
        Self::Store(err.to_string())
    }
}

impl std::fmt::Display for StudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(message) => write!(f, "{message}"),
            Self::Reject(reject) => write!(f, "{}", reject.message()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LogEvent {
    seq: u64,
    ts_ms: i64,
    kind: LogKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum LogKind {
    VersionPublished {
        actor: Actor,
        file: HarnessFile,
    },
    ProductionEditRejected {
        actor: Actor,
        message: String,
    },
    EvalSetFrozen {
        actor: Actor,
        cases: Vec<EvalCase>,
    },
    EvalEditRejected {
        actor: Actor,
        message: String,
    },
    RegressionOffered {
        offer: Offer,
    },
    RegressionFrozen {
        actor: Actor,
        case: EvalCase,
        trace: Trace,
    },
    TraceRecorded {
        trace: Trace,
    },
    ReplayCompared {
        report: ReplayReport,
    },
    RolloutStarted {
        candidate: String,
        baseline: String,
        share_percent: u8,
    },
    CardAssigned {
        assignment: Assignment,
    },
    Promoted {
        approval: Approval,
    },
    RolledBack {
        approval: Approval,
    },
    ApprovalRejected {
        actor: Actor,
        message: String,
    },
}

impl LogKind {
    fn name(&self) -> &'static str {
        match self {
            Self::VersionPublished { .. } => "version_published",
            Self::ProductionEditRejected { .. } => "production_edit_rejected",
            Self::EvalSetFrozen { .. } => "eval_set_frozen",
            Self::EvalEditRejected { .. } => "eval_edit_rejected",
            Self::RegressionOffered { .. } => "regression_offered",
            Self::RegressionFrozen { .. } => "regression_frozen",
            Self::TraceRecorded { .. } => "trace_recorded",
            Self::ReplayCompared { .. } => "replay_compared",
            Self::RolloutStarted { .. } => "rollout_started",
            Self::CardAssigned { .. } => "card_assigned",
            Self::Promoted { .. } => "promoted",
            Self::RolledBack { .. } => "rolled_back",
            Self::ApprovalRejected { .. } => "approval_rejected",
        }
    }

    fn message(&self) -> String {
        match self {
            Self::VersionPublished { file, .. } => format!("published {}", file.version),
            Self::ProductionEditRejected { message, .. }
            | Self::EvalEditRejected { message, .. }
            | Self::ApprovalRejected { message, .. } => message.clone(),
            Self::EvalSetFrozen { cases, .. } => format!("froze {} case(s)", cases.len()),
            Self::RegressionOffered { offer } => format!("offered regression {}", offer.id),
            Self::RegressionFrozen { case, .. } => format!("froze regression {}", case.id),
            Self::TraceRecorded { trace } => {
                format!("recorded {} case {}", trace.version, trace.case_id)
            }
            Self::ReplayCompared { report } => format!(
                "replay {} against {} model_calls {}",
                report.candidate, report.baseline, report.model_calls
            ),
            Self::RolloutStarted { share_percent, .. } => {
                format!("gray rollout {share_percent}%")
            }
            Self::CardAssigned { assignment } => {
                format!("assigned {} to {}", assignment.card_id, assignment.version)
            }
            Self::Promoted { approval } => {
                format!("promoted {} ({})", approval.version, approval.effect)
            }
            Self::RolledBack { approval } => {
                format!("rolled back to {} ({})", approval.version, approval.effect)
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Offer {
    id: String,
    run_id: String,
    harness_version: String,
    case_id: String,
    title: String,
    mandatory: bool,
    input: String,
    tool_calls: Vec<String>,
    model_responses: Vec<String>,
    passed: bool,
    cost: u64,
    tokens: u64,
    duration_ms: u64,
}

#[derive(Debug, Clone)]
struct Rollout {
    candidate: String,
    baseline: String,
    share_percent: u8,
}

#[derive(Default)]
struct State {
    seq: u64,
    harness_id: Option<String>,
    versions: BTreeMap<(u64, u64, u64), HarnessFile>,
    production: Option<String>,
    eval: Option<Vec<EvalCase>>,
    offers: BTreeMap<String, Offer>,
    traces: BTreeMap<(String, String), Trace>,
    replay: Option<ReplayReport>,
    rollout: Option<Rollout>,
    assignments: BTreeMap<String, Assignment>,
    approvals: Vec<Approval>,
    audit: Vec<AuditEntry>,
}

pub struct Studio {
    root: PathBuf,
    state: State,
}

impl Studio {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, StudioError> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(root.join("versions"))?;
        let log_path = root.join("harness.jsonl");
        if !log_path.exists() {
            fs::File::create(&log_path)?;
        }
        let mut studio = Self {
            root,
            state: State::default(),
        };
        studio.replay_log()?;
        Ok(studio)
    }

    /// FR-11.1: write the harness file under `versions/<semver>.json`.
    pub fn publish(&mut self, actor: Actor, file: HarnessFile) -> Result<(), StudioError> {
        require_actor(&actor)?;
        let key = parse_semver(&file.version)?;
        safe_key(&file.id, "harness id")?;
        if let Some(existing) = &self.state.harness_id {
            if existing != &file.id {
                return Err(Reject::HarnessIdMismatch.into());
            }
        }
        if self.state.versions.contains_key(&key) {
            return Err(Reject::VersionExists(file.version).into());
        }
        self.commit(LogKind::VersionPublished { actor, file })
    }

    /// FR-11.7: a direct production write is refused and appended to the log.
    /// Humans use [`Self::promote`]. The file argument is not stored.
    pub fn reject_production_edit(&mut self, actor: Actor) -> Result<(), StudioError> {
        require_actor(&actor)?;
        let message = match &actor {
            Actor::Agent { .. } => Reject::AgentProductionEdit.message(),
            Actor::Human { .. } => Reject::DirectProductionEdit.message(),
        };
        let reject = match &actor {
            Actor::Agent { .. } => Reject::AgentProductionEdit,
            Actor::Human { .. } => Reject::DirectProductionEdit,
        };
        self.commit(LogKind::ProductionEditRejected { actor, message })?;
        Err(reject.into())
    }

    /// FR-11.2.
    pub fn diff(&self, from: &str, to: &str) -> Result<DiffReport, StudioError> {
        let earlier = self.file(from)?;
        let later = self.file(to)?;
        Ok(DiffReport {
            from: from.to_owned(),
            to: to.to_owned(),
            changes: diff_files(&earlier, &later),
        })
    }

    /// FR-11.4: freeze the project's evaluation set. Agents cannot call this.
    pub fn freeze_eval_set(
        &mut self,
        actor: Actor,
        cases: Vec<EvalCase>,
    ) -> Result<(), StudioError> {
        if matches!(actor, Actor::Agent { .. }) {
            require_actor(&actor)?;
            self.commit(LogKind::EvalEditRejected {
                actor,
                message: Reject::AgentEvalEdit.message(),
            })?;
            return Err(Reject::AgentEvalEdit.into());
        }
        require_human(&actor)?;
        if self.state.eval.is_some() {
            self.commit(LogKind::EvalEditRejected {
                actor,
                message: Reject::FrozenEval.message(),
            })?;
            return Err(Reject::FrozenEval.into());
        }
        validate_cases(&cases)?;
        self.commit(LogKind::EvalSetFrozen { actor, cases })
    }

    /// FR-11.4: an edit of the frozen set is refused. Proposed cases are discarded.
    pub fn edit_eval_set(
        &mut self,
        actor: Actor,
        _proposed: Vec<EvalCase>,
    ) -> Result<(), StudioError> {
        require_actor(&actor)?;
        let agent = matches!(actor, Actor::Agent { .. });
        let frozen = self.state.eval.is_some();
        if agent {
            self.commit(LogKind::EvalEditRejected {
                actor,
                message: Reject::AgentEvalEdit.message(),
            })?;
            return Err(Reject::AgentEvalEdit.into());
        }
        if frozen {
            self.commit(LogKind::EvalEditRejected {
                actor,
                message: Reject::FrozenEval.message(),
            })?;
            return Err(Reject::FrozenEval.into());
        }
        Err(Reject::NoEvalSet.into())
    }

    /// FR-11.3: a failed run becomes an offer. A passing run is not offered.
    pub fn offer_regression(&mut self, run: FailedRun) -> Result<String, StudioError> {
        if !run.failed {
            return Err(Reject::RunDidNotFail.into());
        }
        safe_key(&run.run_id, "run id")?;
        safe_key(&run.case_id, "case id")?;
        if run.input.trim().is_empty() {
            return Err(Reject::EmptyInput.into());
        }
        self.file(&run.harness_version)?;
        if self.state.offers.contains_key(&run.run_id) {
            return Err(Reject::OfferExists.into());
        }
        let id = run.run_id.clone();
        let offer = Offer {
            id: id.clone(),
            run_id: run.run_id,
            harness_version: run.harness_version,
            case_id: run.case_id,
            title: run.title,
            mandatory: run.mandatory,
            input: run.input,
            tool_calls: run.tool_calls,
            model_responses: run.model_responses,
            passed: run.passed,
            cost: run.cost,
            tokens: run.tokens,
            duration_ms: run.duration_ms,
        };
        self.commit(LogKind::RegressionOffered { offer })?;
        Ok(id)
    }

    /// FR-11.3: a human accepts the offer. The recording is stored for replay.
    pub fn accept_regression(&mut self, actor: Actor, offer_id: &str) -> Result<(), StudioError> {
        let Some(offer) = self.state.offers.get(offer_id).cloned() else {
            return Err(Reject::UnknownOffer.into());
        };
        if matches!(actor, Actor::Agent { .. }) {
            require_actor(&actor)?;
            self.commit(LogKind::EvalEditRejected {
                actor,
                message: Reject::AgentCannotAccept.message(),
            })?;
            return Err(Reject::AgentCannotAccept.into());
        }
        require_human(&actor)?;
        if self
            .state
            .eval
            .as_ref()
            .is_some_and(|cases| cases.iter().any(|case| case.id == offer.case_id))
        {
            return Err(Reject::CaseExists.into());
        }
        let case = EvalCase {
            id: offer.case_id.clone(),
            title: offer.title.clone(),
            mandatory: offer.mandatory,
            input: offer.input.clone(),
            tool_calls: offer.tool_calls.clone(),
            model_responses: offer.model_responses.clone(),
        };
        let trace = Trace {
            version: offer.harness_version.clone(),
            case_id: offer.case_id.clone(),
            passed: offer.passed,
            cost: offer.cost,
            tokens: offer.tokens,
            duration_ms: offer.duration_ms,
            tool_calls: offer.tool_calls.clone(),
            model_responses: offer.model_responses.clone(),
        };
        if self
            .state
            .traces
            .contains_key(&(trace.version.clone(), trace.case_id.clone()))
        {
            return Err(Reject::TraceExists.into());
        }
        self.commit(LogKind::RegressionFrozen { actor, case, trace })
    }

    /// Store a recorded trace for a later replay. Rejects a second write.
    pub fn record_trace(&mut self, trace: Trace) -> Result<(), StudioError> {
        self.file(&trace.version)?;
        let cases = self.state.eval.as_ref().ok_or(Reject::NoEvalSet)?;
        if !cases.iter().any(|case| case.id == trace.case_id) {
            return Err(Reject::UnknownCase.into());
        }
        let key = (trace.version.clone(), trace.case_id.clone());
        if self.state.traces.contains_key(&key) {
            return Err(Reject::TraceExists.into());
        }
        self.commit(LogKind::TraceRecorded { trace })
    }

    /// FR-11.5: compare recorded traces. `model_calls` is 0. Missing traces error.
    pub fn replay(&mut self, candidate: &str) -> Result<ReplayReport, StudioError> {
        let baseline = self.state.production.clone().ok_or(Reject::NoProduction)?;
        self.file(&baseline)?;
        self.file(candidate)?;
        if candidate == baseline {
            return Err(Reject::CandidateIsProduction.into());
        }
        let cases = self.state.eval.clone().ok_or(Reject::NoEvalSet)?;
        if cases.is_empty() {
            return Err(Reject::EmptyEval.into());
        }
        let mut report = ReplayReport {
            candidate: candidate.to_owned(),
            baseline: baseline.clone(),
            candidate_passed: 0,
            baseline_passed: 0,
            case_count: u32::try_from(cases.len()).unwrap_or(u32::MAX),
            candidate_cost: 0,
            baseline_cost: 0,
            candidate_tokens: 0,
            baseline_tokens: 0,
            candidate_duration_ms: 0,
            baseline_duration_ms: 0,
            model_calls: 0,
            mandatory_regressions: Vec::new(),
            passed: false,
            source: "recorded".to_owned(),
        };
        for case in &cases {
            let base = self
                .trace(&baseline, &case.id)
                .ok_or_else(|| Reject::MissingTrace {
                    version: baseline.clone(),
                    case_id: case.id.clone(),
                })?;
            let cand = self
                .trace(candidate, &case.id)
                .ok_or_else(|| Reject::MissingTrace {
                    version: candidate.to_owned(),
                    case_id: case.id.clone(),
                })?;
            if base.passed {
                report.baseline_passed += 1;
            }
            if cand.passed {
                report.candidate_passed += 1;
            }
            if case.mandatory && base.passed && !cand.passed {
                report.mandatory_regressions.push(case.id.clone());
            }
            report.baseline_cost = report.baseline_cost.saturating_add(base.cost);
            report.candidate_cost = report.candidate_cost.saturating_add(cand.cost);
            report.baseline_tokens = report.baseline_tokens.saturating_add(base.tokens);
            report.candidate_tokens = report.candidate_tokens.saturating_add(cand.tokens);
            report.baseline_duration_ms =
                report.baseline_duration_ms.saturating_add(base.duration_ms);
            report.candidate_duration_ms = report
                .candidate_duration_ms
                .saturating_add(cand.duration_ms);
        }
        report.passed = report.mandatory_regressions.is_empty()
            && improves(
                &Totals {
                    passed: report.candidate_passed,
                    cost: report.candidate_cost,
                    tokens: report.candidate_tokens,
                    duration_ms: report.candidate_duration_ms,
                },
                &Totals {
                    passed: report.baseline_passed,
                    cost: report.baseline_cost,
                    tokens: report.baseline_tokens,
                    duration_ms: report.baseline_duration_ms,
                },
                report.case_count,
            );
        self.commit(LogKind::ReplayCompared {
            report: report.clone(),
        })?;
        Ok(report)
    }

    /// FR-11.6: start a gray rollout after a passing replay. Default share is 50%.
    pub fn start_rollout(
        &mut self,
        candidate: &str,
        share_percent: Option<u8>,
    ) -> Result<RolloutView, StudioError> {
        if self.state.rollout.is_some() {
            return Err(Reject::RolloutActive.into());
        }
        let share = share_percent.unwrap_or(50);
        if share == 0 || share > 100 {
            return Err(Reject::ShareOutOfRange.into());
        }
        let baseline = self.state.production.clone().ok_or(Reject::NoProduction)?;
        self.file(candidate)?;
        if candidate == baseline {
            return Err(Reject::CandidateIsProduction.into());
        }
        let Some(report) = self.state.replay.clone() else {
            return Err(Reject::ReplayNotPassed.into());
        };
        if !report.passed || report.candidate != candidate || report.baseline != baseline {
            return Err(Reject::ReplayNotPassed.into());
        }
        self.commit(LogKind::RolloutStarted {
            candidate: candidate.to_owned(),
            baseline: baseline.clone(),
            share_percent: share,
        })?;
        self.rollout_view()
            .ok_or_else(|| StudioError::Store("rollout missing after start".into()))
    }

    /// Assign a new card. The same card keeps its version for the life of the rollout.
    pub fn assign(&mut self, card_id: &str) -> Result<Assignment, StudioError> {
        safe_key(card_id, "card id")?;
        let Some(rollout) = self.state.rollout.clone() else {
            return Err(Reject::NoRollout.into());
        };
        if let Some(existing) = self.state.assignments.get(card_id) {
            return Ok(existing.clone());
        }
        let bucket = assignment_bucket(card_id);
        let version = if bucket < rollout.share_percent {
            rollout.candidate
        } else {
            rollout.baseline
        };
        let assignment = Assignment {
            card_id: card_id.to_owned(),
            version,
            bucket,
            share_percent: rollout.share_percent,
        };
        self.commit(LogKind::CardAssigned {
            assignment: assignment.clone(),
        })?;
        Ok(assignment)
    }

    /// FR-11.8: record a human promotion. Does not deploy to live agents.
    ///
    /// The first production version needs evidence and no replay. Later
    /// promotions need a passing replay against the current production version.
    pub fn promote(
        &mut self,
        actor: Actor,
        version: &str,
        evidence: &str,
    ) -> Result<Approval, StudioError> {
        self.approve(actor, ApprovalAction::Promote, version, evidence)
    }

    /// FR-11.8: record a human rollback. Does not deploy to live agents.
    pub fn rollback(
        &mut self,
        actor: Actor,
        version: &str,
        evidence: &str,
    ) -> Result<Approval, StudioError> {
        self.approve(actor, ApprovalAction::Rollback, version, evidence)
    }

    /// Recording stored for a version and case, if the log has one.
    pub fn recorded_trace(&self, version: &str, case_id: &str) -> Option<Trace> {
        self.trace(version, case_id)
    }

    pub fn snapshot(&self, project: &str) -> Snapshot {
        let versions = self
            .state
            .versions
            .values()
            .map(|file| VersionRecord {
                path: format!("versions/{}.json", file.version),
                file: file.clone(),
            })
            .collect();
        let cases = self.state.eval.clone().unwrap_or_default();
        Snapshot {
            project: project.to_owned(),
            harness_id: self.state.harness_id.clone(),
            production: self.state.production.clone(),
            versions,
            eval_set: EvalView {
                frozen: self.state.eval.is_some(),
                agents_can_edit: false,
                cases,
            },
            offers: self
                .state
                .offers
                .values()
                .map(|offer| OfferView {
                    id: offer.id.clone(),
                    run_id: offer.run_id.clone(),
                    case_id: offer.case_id.clone(),
                    harness_version: offer.harness_version.clone(),
                })
                .collect(),
            replay: self.state.replay.clone(),
            rollout: self.rollout_view(),
            approvals: self.state.approvals.clone(),
            audit: self.state.audit.clone(),
            mock_live_fleet_metrics: LIVE_FLEET_METRICS_LABEL.to_owned(),
            mock_promotion_deploy: PROMOTION_DEPLOY_LABEL.to_owned(),
            promotion_effect: PROMOTION_EFFECT.to_owned(),
            deployed_to_live_agents: false,
        }
    }

    fn approve(
        &mut self,
        actor: Actor,
        action: ApprovalAction,
        version: &str,
        evidence: &str,
    ) -> Result<Approval, StudioError> {
        if matches!(actor, Actor::Agent { .. }) {
            require_actor(&actor)?;
            self.commit(LogKind::ApprovalRejected {
                actor,
                message: Reject::AgentCannotApprove.message(),
            })?;
            return Err(Reject::AgentCannotApprove.into());
        }
        let by = require_human(&actor)?.to_owned();
        if evidence.trim().is_empty() {
            return Err(Reject::MissingEvidence.into());
        }
        self.file(version)?;
        match action {
            ApprovalAction::Promote => self.check_promote(version)?,
            ApprovalAction::Rollback => self.check_rollback(version)?,
        }
        let approval = Approval {
            action,
            version: version.to_owned(),
            by,
            evidence: evidence.trim().to_owned(),
            deployed_to_live_agents: false,
            effect: PROMOTION_EFFECT.to_owned(),
        };
        let kind = match approval.action {
            ApprovalAction::Promote => LogKind::Promoted {
                approval: approval.clone(),
            },
            ApprovalAction::Rollback => LogKind::RolledBack {
                approval: approval.clone(),
            },
        };
        self.commit(kind)?;
        Ok(approval)
    }

    fn check_promote(&self, version: &str) -> Result<(), StudioError> {
        let Some(baseline) = self.state.production.as_deref() else {
            return Ok(());
        };
        if baseline == version {
            return Err(Reject::AlreadyProduction.into());
        }
        match &self.state.replay {
            Some(report)
                if report.passed && report.candidate == version && report.baseline == baseline =>
            {
                Ok(())
            }
            _ => Err(Reject::ReplayNotPassed.into()),
        }
    }

    fn check_rollback(&self, version: &str) -> Result<(), StudioError> {
        let Some(current) = &self.state.production else {
            return Err(Reject::NothingToRollBack.into());
        };
        if current == version {
            return Err(Reject::AlreadyProduction.into());
        }
        Ok(())
    }

    fn file(&self, version: &str) -> Result<HarnessFile, StudioError> {
        let key = parse_semver(version)?;
        self.state
            .versions
            .get(&key)
            .cloned()
            .ok_or_else(|| Reject::UnknownVersion(version.to_owned()).into())
    }

    fn trace(&self, version: &str, case_id: &str) -> Option<Trace> {
        self.state
            .traces
            .get(&(version.to_owned(), case_id.to_owned()))
            .cloned()
    }

    fn rollout_view(&self) -> Option<RolloutView> {
        self.state.rollout.as_ref().map(|rollout| RolloutView {
            candidate: rollout.candidate.clone(),
            baseline: rollout.baseline.clone(),
            share_percent: rollout.share_percent,
            live_fleet_metrics: LIVE_FLEET_METRICS_LABEL.to_owned(),
            live_agents_connected: false,
        })
    }

    fn commit(&mut self, kind: LogKind) -> Result<(), StudioError> {
        let seq = self.state.seq + 1;
        let event = LogEvent {
            seq,
            ts_ms: now_ms(),
            kind,
        };
        let line =
            serde_json::to_string(&event).map_err(|err| StudioError::Store(err.to_string()))?;
        let mut file = OpenOptions::new().append(true).open(self.log_path())?;
        writeln!(file, "{line}")?;
        file.sync_all()?;
        self.apply(&event)?;
        self.state.seq = seq;
        Ok(())
    }

    fn replay_log(&mut self) -> Result<(), StudioError> {
        let text = fs::read_to_string(self.log_path())?;
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let event: LogEvent = serde_json::from_str(line)
                .map_err(|err| StudioError::Store(format!("line {}: {err}", index + 1)))?;
            self.apply(&event)?;
            self.state.seq = event.seq;
        }
        Ok(())
    }

    fn apply(&mut self, event: &LogEvent) -> Result<(), StudioError> {
        match &event.kind {
            LogKind::VersionPublished { file, .. } => {
                let key = parse_semver(&file.version)
                    .map_err(|reject| StudioError::Store(reject.message()))?;
                write_version_file(&self.root, file)?;
                self.state.harness_id.get_or_insert_with(|| file.id.clone());
                self.state.versions.insert(key, file.clone());
            }
            LogKind::EvalSetFrozen { cases, .. } => {
                self.state.eval = Some(cases.clone());
            }
            LogKind::RegressionOffered { offer } => {
                self.state.offers.insert(offer.id.clone(), offer.clone());
            }
            LogKind::RegressionFrozen { case, trace, .. } => {
                let cases = self.state.eval.get_or_insert_with(Vec::new);
                cases.push(case.clone());
                self.state.traces.insert(
                    (trace.version.clone(), trace.case_id.clone()),
                    trace.clone(),
                );
                self.state
                    .offers
                    .retain(|_, offer| offer.case_id != case.id);
            }
            LogKind::TraceRecorded { trace } => {
                self.state.traces.insert(
                    (trace.version.clone(), trace.case_id.clone()),
                    trace.clone(),
                );
            }
            LogKind::ReplayCompared { report } => {
                let mut report = report.clone();
                report.model_calls = 0;
                report.source = "recorded".to_owned();
                self.state.replay = Some(report);
            }
            LogKind::RolloutStarted {
                candidate,
                baseline,
                share_percent,
            } => {
                self.state.rollout = Some(Rollout {
                    candidate: candidate.clone(),
                    baseline: baseline.clone(),
                    share_percent: *share_percent,
                });
            }
            LogKind::CardAssigned { assignment } => {
                self.state
                    .assignments
                    .insert(assignment.card_id.clone(), assignment.clone());
            }
            LogKind::Promoted { approval } | LogKind::RolledBack { approval } => {
                let mut approval = approval.clone();
                approval.deployed_to_live_agents = false;
                approval.effect = PROMOTION_EFFECT.to_owned();
                self.state.production = Some(approval.version.clone());
                self.state.rollout = None;
                self.state.assignments.clear();
                self.state.approvals.push(approval);
            }
            LogKind::ProductionEditRejected { .. }
            | LogKind::EvalEditRejected { .. }
            | LogKind::ApprovalRejected { .. } => {}
        }
        self.state.audit.push(AuditEntry {
            seq: event.seq,
            kind: event.kind.name().to_owned(),
            message: event.kind.message(),
        });
        Ok(())
    }

    fn log_path(&self) -> PathBuf {
        self.root.join("harness.jsonl")
    }
}

/// Stable 0–99 bucket for gray-rollout assignment.
pub fn assignment_bucket(card_id: &str) -> u8 {
    let mut hash: u32 = 2_166_136_261;
    for byte in card_id.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    u8::try_from(hash % 100).unwrap_or(0)
}

fn write_version_file(root: &Path, file: &HarnessFile) -> Result<(), StudioError> {
    let path = root.join("versions").join(format!("{}.json", file.version));
    let body =
        serde_json::to_string_pretty(file).map_err(|err| StudioError::Store(err.to_string()))?;
    fs::write(path, body + "\n")?;
    Ok(())
}

fn require_actor(actor: &Actor) -> Result<(), Reject> {
    let id = match actor {
        Actor::Agent { id } | Actor::Human { id } => id,
    };
    if id.trim().is_empty() {
        Err(Reject::EmptyActor)
    } else {
        Ok(())
    }
}

fn require_human(actor: &Actor) -> Result<&str, Reject> {
    match actor {
        Actor::Human { id } if !id.trim().is_empty() => Ok(id),
        Actor::Human { .. } => Err(Reject::EmptyActor),
        Actor::Agent { .. } => Err(Reject::AgentCannotApprove),
    }
}

fn validate_cases(cases: &[EvalCase]) -> Result<(), Reject> {
    let mut seen = BTreeSet::new();
    for case in cases {
        safe_key(&case.id, "case id")?;
        if case.input.trim().is_empty() {
            return Err(Reject::EmptyInput);
        }
        if !seen.insert(case.id.clone()) {
            return Err(Reject::DuplicateCase);
        }
    }
    Ok(())
}

fn safe_key(value: &str, label: &str) -> Result<(), Reject> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Err(Reject::InvalidId(label.to_owned()))
    } else {
        Ok(())
    }
}

pub fn parse_semver(raw: &str) -> Result<(u64, u64, u64), Reject> {
    let mut parts = raw.split('.');
    let Some(major) = parts.next() else {
        return Err(Reject::InvalidVersion(raw.to_owned()));
    };
    let Some(minor) = parts.next() else {
        return Err(Reject::InvalidVersion(raw.to_owned()));
    };
    let Some(patch) = parts.next() else {
        return Err(Reject::InvalidVersion(raw.to_owned()));
    };
    if parts.next().is_some() {
        return Err(Reject::InvalidVersion(raw.to_owned()));
    }
    Ok((
        semver_number(major, raw)?,
        semver_number(minor, raw)?,
        semver_number(patch, raw)?,
    ))
}

fn semver_number(part: &str, raw: &str) -> Result<u64, Reject> {
    if part.is_empty()
        || (part.len() > 1 && part.starts_with('0'))
        || !part.chars().all(|c| c.is_ascii_digit())
    {
        return Err(Reject::InvalidVersion(raw.to_owned()));
    }
    part.parse()
        .map_err(|_| Reject::InvalidVersion(raw.to_owned()))
}

struct Totals {
    passed: u32,
    cost: u64,
    tokens: u64,
    duration_ms: u64,
}

fn improves(candidate: &Totals, baseline: &Totals, total: u32) -> bool {
    let candidate_rate = rate_bps(candidate.passed, total);
    let baseline_rate = rate_bps(baseline.passed, total);
    if candidate_rate > baseline_rate {
        return true;
    }
    if candidate_rate < baseline_rate {
        return false;
    }
    candidate.cost < baseline.cost
        || candidate.tokens < baseline.tokens
        || candidate.duration_ms < baseline.duration_ms
}

fn rate_bps(passed: u32, total: u32) -> u32 {
    passed
        .saturating_mul(10_000)
        .checked_div(total)
        .unwrap_or(0)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
