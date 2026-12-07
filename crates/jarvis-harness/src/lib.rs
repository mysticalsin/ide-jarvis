//! Harness Studio (FR-11), except Hindsight memory banks.
//!
//! A project keeps harness files in a directory. Every change is an append to
//! `harness.jsonl`, and the studio view is the projection of that log.
//! `jarvisd` is the only writer. This crate does not call a model, does not
//! open a memory bank, and does not deploy a harness to a live agent.
//!
//! Recorded replay sums traces the daemon already stored. Gray rollout assigns
//! new cards locally. Promotion updates the recorded production pointer after
//! a human approval and leaves live agents untouched (`effect` = `stub`).

mod catalog;
mod diff;
mod model;
mod studio;

pub use catalog::{
    builtin_profiles, supported_task_types, CatalogSnapshot, HarnessCatalog, HarnessProfile,
    MatchedSignals, RankedCandidate, TaskMatchRules, TaskSelectionRequest, TaskSelectionResult,
};
pub use diff::diff_files;
pub use model::{
    Actor, Approval, ApprovalAction, Assignment, AuditEntry, DiffReport, EvalCase, EvalView,
    FailedRun, FieldChange, HarnessFile, LoopBudgets, OfferView, ReplayReport, RolloutView,
    Snapshot, Trace, VersionRecord, LIVE_FLEET_METRICS_LABEL, PROMOTION_DEPLOY_LABEL,
    PROMOTION_EFFECT,
};
pub use studio::{assignment_bucket, Reject, Studio, StudioError};
