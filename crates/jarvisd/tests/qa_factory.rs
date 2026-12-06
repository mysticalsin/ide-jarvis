//! jarvisd maps QA adapter signals onto event kinds.
//!
//! The adapter crate returns observations. This test checks the daemon seam:
//! start, pass, and fail-return-to-build become event kinds here, not inside
//! the adapter.

use jarvis_events::EventKind;
use jarvis_qa::{plan_from_gates_json, QaObservation, StepObservation};

fn step(step_id: &str, attempt: u32, exit_code: i32, evidence: Option<&str>) -> QaObservation {
    QaObservation::Step(StepObservation {
        step_id: step_id.to_owned(),
        attempt,
        exit_code,
        evidence: evidence.map(str::to_owned),
        class_hint: None,
    })
}

/// QA start, pass, and fail return-to-build are event kinds produced by jarvisd.
#[test]
fn jarvisd_maps_qa_start_pass_and_fail_return_to_build_onto_event_kinds() {
    let plan =
        plan_from_gates_json(r#"{"commands":[{"id":"unit","argv":["cargo","test"]}]}"#).unwrap();
    let passed = jarvisd::events_from_qa_observations(
        "run-pass",
        &plan,
        &[step("unit", 1, 0, Some("qa/unit.log"))],
        &[],
    );
    assert!(matches!(
        &passed[0],
        EventKind::QaStarted { run_id } if run_id == "run-pass"
    ));
    assert!(matches!(
        &passed[1],
        EventKind::QaPassed { run_id, evidence }
            if run_id == "run-pass" && evidence == "qa/unit.log"
    ));

    let failed = jarvisd::events_from_qa_observations(
        "run-fail",
        &plan,
        &[step("unit", 1, 1, Some("qa/fail.log"))],
        &[],
    );
    assert!(matches!(
        &failed[0],
        EventKind::QaStarted { run_id } if run_id == "run-fail"
    ));
    assert!(matches!(
        &failed[1],
        EventKind::QaReturnToBuild { run_id, evidence, .. }
            if run_id == "run-fail" && evidence == "qa/fail.log"
    ));
}
