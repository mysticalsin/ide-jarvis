//! Stage 2 M9 QA factory skeleton.
//!
//! A [`QaAdapter`] returns [`QaObservation`] values. It has no handle on the
//! event log. [`decide`] turns those observations into [`QaSignal`] values.
//! `jarvisd` is the only code that maps a signal onto an event kind and
//! appends it.
//!
//! This crate does not run browsers, Dagger, or performance checks. It plans
//! steps from `gates.json` and applies the pass, route, and flake rules below.
//! Detailed Stage 2 stories are not written yet. See
//! `docs/pack/stage-2-qa-factory.md`.

#![forbid(unsafe_code)]

mod adapter;
mod decide;
mod plan;

pub use adapter::{QaAdapter, QaObservation, QaRequest, StepObservation};
pub use decide::{
    decide, CriterionLink, FailureClass, FailureRoute, QaDecision, QaSignal, RoutedFailure,
    MAX_RERUNS,
};
pub use plan::{plan_from_gates_json, QaPlan, QaStep};

/// Stages from PRD FR-9.2. The wire name is [`QaStage::as_str`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QaStage {
    Lint,
    Typecheck,
    Unit,
    Integration,
    ApiContract,
    Migration,
    BrowserE2e,
    VisualRegression,
    Accessibility,
    Security,
    Performance,
    IndependentReview,
    SmokeAfterDeploy,
}

impl QaStage {
    pub const ALL: [QaStage; 13] = [
        QaStage::Lint,
        QaStage::Typecheck,
        QaStage::Unit,
        QaStage::Integration,
        QaStage::ApiContract,
        QaStage::Migration,
        QaStage::BrowserE2e,
        QaStage::VisualRegression,
        QaStage::Accessibility,
        QaStage::Security,
        QaStage::Performance,
        QaStage::IndependentReview,
        QaStage::SmokeAfterDeploy,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            QaStage::Lint => "lint",
            QaStage::Typecheck => "typecheck",
            QaStage::Unit => "unit",
            QaStage::Integration => "integration",
            QaStage::ApiContract => "api_contract",
            QaStage::Migration => "migration",
            QaStage::BrowserE2e => "browser_e2e",
            QaStage::VisualRegression => "visual_regression",
            QaStage::Accessibility => "accessibility",
            QaStage::Security => "security",
            QaStage::Performance => "performance",
            QaStage::IndependentReview => "independent_review",
            QaStage::SmokeAfterDeploy => "smoke_after_deploy",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|stage| stage.as_str() == raw)
            .ok_or_else(|| format!("unknown qa stage: {raw}"))
    }
}
