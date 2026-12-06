//! Map QA factory signals onto event kinds.
//!
//! [`jarvis_qa`] adapters return observations. They never append to the log.
//! This module is the seam: [`events_from_qa_observations`] calls [`decide`]
//! and turns each [`QaSignal`] into an [`EventKind`]. A later route can append
//! those kinds through `append_assigned_kind`. This skeleton does not run the
//! steps.

use jarvis_events::EventKind;
use jarvis_qa::{decide, CriterionLink, QaObservation, QaPlan, QaSignal};

/// Map one signal onto the event kind `jarvisd` is allowed to append.
pub fn map_qa_signal(signal: &QaSignal) -> EventKind {
    match signal {
        QaSignal::Started { run_id } => EventKind::QaStarted {
            run_id: run_id.clone(),
        },
        QaSignal::Passed { run_id, evidence } => EventKind::QaPassed {
            run_id: run_id.clone(),
            evidence: evidence.clone(),
        },
        QaSignal::ReturnToBuild {
            run_id,
            evidence,
            reason,
        } => EventKind::QaReturnToBuild {
            run_id: run_id.clone(),
            evidence: evidence.clone(),
            reason: reason.clone(),
        },
    }
}

/// Decide a run and map every signal. This is the only QA path that produces
/// event kinds.
pub fn events_from_qa_observations(
    run_id: &str,
    plan: &QaPlan,
    observations: &[QaObservation],
    criteria: &[CriterionLink],
) -> Vec<EventKind> {
    decide(run_id, plan, observations, criteria)
        .signals
        .iter()
        .map(map_qa_signal)
        .collect()
}
