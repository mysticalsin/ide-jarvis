//! Turn adapter observations into QA signals.
//!
//! A pass requires exit code 0 and a non-empty evidence path (FR-9.3).
//! A failure is classified and routed (FR-9.4). A failure that passes on
//! rerun 1 or 2 is flaky (FR-9.5). Acceptance criteria with no test are
//! listed (FR-9.6). Signals are not events.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::adapter::{QaObservation, StepObservation};
use crate::plan::QaPlan;

/// First run plus this many reruns. Attempt numbers above `1 + MAX_RERUNS`
/// are ignored.
pub const MAX_RERUNS: u32 = 2;

const MAX_ATTEMPTS: u32 = 1 + MAX_RERUNS;

/// Why a step failed, when the runner says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    ProductCode,
    Test,
    Flaky,
    Environment,
    Infrastructure,
}

impl FailureClass {
    pub const fn as_str(self) -> &'static str {
        match self {
            FailureClass::ProductCode => "product_code",
            FailureClass::Test => "test",
            FailureClass::Flaky => "flaky",
            FailureClass::Environment => "environment",
            FailureClass::Infrastructure => "infrastructure",
        }
    }

    pub const fn route(self) -> FailureRoute {
        match self {
            FailureClass::ProductCode | FailureClass::Test => FailureRoute::OwningAgent,
            FailureClass::Flaky => FailureRoute::FlakeTracker,
            FailureClass::Environment | FailureClass::Infrastructure => FailureRoute::Human,
        }
    }
}

/// Where a classified failure goes (FR-9.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureRoute {
    OwningAgent,
    FlakeTracker,
    Human,
}

/// One acceptance criterion and the tests that cover it (FR-9.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionLink {
    pub id: String,
    pub tests: Vec<String>,
}

/// A classified step. Not an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutedFailure {
    pub step_id: String,
    pub class: FailureClass,
    pub route: FailureRoute,
}

/// Adapter outcome after [`decide`]. `jarvisd` maps these onto event kinds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum QaSignal {
    Started {
        run_id: String,
    },
    Passed {
        run_id: String,
        evidence: String,
    },
    ReturnToBuild {
        run_id: String,
        evidence: String,
        reason: String,
    },
}

/// Signals plus the routes and uncovered criteria a run produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QaDecision {
    pub signals: Vec<QaSignal>,
    pub routes: Vec<RoutedFailure>,
    pub uncovered: Vec<String>,
}

#[derive(Clone, Copy)]
enum FailDetail {
    NoResult,
    ExitWithoutEvidence,
    Failed,
}

struct StepFail {
    class: FailureClass,
    evidence: String,
    detail: FailDetail,
}

enum StepOutcome {
    Pass { evidence: String },
    FlakyPass { evidence: String },
    Fail(StepFail),
}

/// Decide start, pass, or return-to-build from a plan and observations.
///
/// The first signal is always [`QaSignal::Started`]. A pass is emitted only
/// when every step has exit code 0 and a stored evidence path inside the
/// attempt window. Otherwise the second signal is [`QaSignal::ReturnToBuild`].
pub fn decide(
    run_id: &str,
    plan: &QaPlan,
    observations: &[QaObservation],
    criteria: &[CriterionLink],
) -> QaDecision {
    let uncovered = uncovered_criteria(criteria);
    let mut signals = vec![QaSignal::Started {
        run_id: run_id.to_owned(),
    }];
    if plan.steps.is_empty() {
        signals.push(return_to_build(
            run_id,
            "no evidence file",
            "no gates configured",
        ));
        return QaDecision {
            signals,
            routes: Vec::new(),
            uncovered,
        };
    }

    let mut pass_evidence = Vec::new();
    let mut fail_evidence = Vec::new();
    let mut reasons = Vec::new();
    let mut routes = Vec::new();
    for step in &plan.steps {
        let owned = observations_for(&step.id, observations);
        match judge_step(&owned) {
            StepOutcome::Pass { evidence } => pass_evidence.push(evidence),
            StepOutcome::FlakyPass { evidence } => {
                routes.push(RoutedFailure {
                    step_id: step.id.clone(),
                    class: FailureClass::Flaky,
                    route: FailureRoute::FlakeTracker,
                });
                pass_evidence.push(evidence);
            }
            StepOutcome::Fail(fail) => {
                reasons.push(fail_reason(&step.id, &fail));
                if !fail.evidence.trim().is_empty() {
                    fail_evidence.push(fail.evidence.clone());
                }
                routes.push(RoutedFailure {
                    step_id: step.id.clone(),
                    class: fail.class,
                    route: fail.class.route(),
                });
            }
        }
    }

    if reasons.is_empty() {
        signals.push(QaSignal::Passed {
            run_id: run_id.to_owned(),
            evidence: pass_evidence.join(", "),
        });
    } else {
        let evidence = if fail_evidence.is_empty() {
            "no evidence file".to_owned()
        } else {
            fail_evidence.join(", ")
        };
        signals.push(return_to_build(run_id, &evidence, &reasons.join("; ")));
    }
    QaDecision {
        signals,
        routes,
        uncovered,
    }
}

fn uncovered_criteria(criteria: &[CriterionLink]) -> Vec<String> {
    criteria
        .iter()
        .filter(|link| !is_covered(link))
        .map(|link| link.id.clone())
        .collect()
}

fn is_covered(link: &CriterionLink) -> bool {
    link.tests.iter().any(|test| !test.trim().is_empty())
}

fn observations_for(step_id: &str, observations: &[QaObservation]) -> Vec<StepObservation> {
    observations
        .iter()
        .filter_map(|observation| match observation {
            QaObservation::Step(step) if step.step_id == step_id => Some(step.clone()),
            QaObservation::Step(_) => None,
        })
        .collect()
}

fn judge_step(observations: &[StepObservation]) -> StepOutcome {
    let mut by_attempt: BTreeMap<u32, &StepObservation> = BTreeMap::new();
    for observation in observations {
        if (1..=MAX_ATTEMPTS).contains(&observation.attempt) {
            by_attempt.insert(observation.attempt, observation);
        }
    }
    if by_attempt.is_empty() {
        return StepOutcome::Fail(StepFail {
            class: FailureClass::ProductCode,
            evidence: String::new(),
            detail: FailDetail::NoResult,
        });
    }
    let mut saw_failure = false;
    let mut last_fail = None;
    for attempt in 1..=MAX_ATTEMPTS {
        let Some(observation) = by_attempt.get(&attempt).copied() else {
            continue;
        };
        if step_passed(observation) {
            let evidence = observation.evidence.clone().unwrap_or_default();
            if saw_failure {
                return StepOutcome::FlakyPass { evidence };
            }
            return StepOutcome::Pass { evidence };
        }
        saw_failure = true;
        last_fail = Some(StepFail::from_observation(observation));
    }
    StepOutcome::Fail(last_fail.unwrap_or(StepFail {
        class: FailureClass::ProductCode,
        evidence: String::new(),
        detail: FailDetail::NoResult,
    }))
}

fn step_passed(observation: &StepObservation) -> bool {
    observation.exit_code == 0 && evidence_stored(observation.evidence.as_deref())
}

fn evidence_stored(evidence: Option<&str>) -> bool {
    evidence.is_some_and(|value| !value.trim().is_empty())
}

impl StepFail {
    fn from_observation(observation: &StepObservation) -> Self {
        let detail = if observation.exit_code == 0 {
            FailDetail::ExitWithoutEvidence
        } else {
            FailDetail::Failed
        };
        Self {
            class: observation.class_hint.unwrap_or(FailureClass::ProductCode),
            evidence: observation.evidence.clone().unwrap_or_default(),
            detail,
        }
    }
}

fn fail_reason(step_id: &str, fail: &StepFail) -> String {
    match fail.detail {
        FailDetail::NoResult => format!("step {step_id}: no result"),
        FailDetail::ExitWithoutEvidence => format!("step {step_id}: exit 0 without evidence"),
        FailDetail::Failed => {
            let class = fail.class.as_str();
            format!("step {step_id}: {class}")
        }
    }
}

fn return_to_build(run_id: &str, evidence: &str, reason: &str) -> QaSignal {
    QaSignal::ReturnToBuild {
        run_id: run_id.to_owned(),
        evidence: evidence.to_owned(),
        reason: reason.to_owned(),
    }
}
