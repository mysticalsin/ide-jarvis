//! Adapter contract for the QA factory.
//!
//! Implementors return observations. They do not receive an event log, a
//! store, or a board. `jarvisd` maps [`crate::QaSignal`] to event kinds.

use crate::plan::QaPlan;

/// One reported attempt of one planned step.
///
/// `attempt` is 1 for the first run. Attempts 2 and 3 are the two reruns
/// from FR-9.5. Higher attempts are ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepObservation {
    pub step_id: String,
    pub attempt: u32,
    pub exit_code: i32,
    /// Path of the stored evidence artifact, when the runner wrote one.
    pub evidence: Option<String>,
    /// Optional classification from the runner. A pass on rerun overrides this
    /// with [`crate::FailureClass::Flaky`].
    pub class_hint: Option<crate::FailureClass>,
}

/// What an adapter is allowed to report. Not an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QaObservation {
    Step(StepObservation),
}

/// The run an adapter is asked to observe. No log handle.
pub struct QaRequest<'a> {
    pub card_id: &'a str,
    pub run_id: &'a str,
    pub plan: &'a QaPlan,
}

/// A QA runner.
///
/// `observe` returns observations only. Writing `qa_started`, `qa_passed`,
/// or `qa_return_to_build` is `jarvisd`'s job.
pub trait QaAdapter {
    fn id(&self) -> &str;

    fn observe(&self, request: &QaRequest<'_>) -> Result<Vec<QaObservation>, String>;
}
