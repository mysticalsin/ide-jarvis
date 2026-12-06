//! Acceptance tests for the M9 QA factory skeleton.
//!
//! Each test names one acceptance idea from PRD FR-9 or the adapter rule.
//! The skeleton plans steps and classifies observations. It does not execute
//! gate commands, browsers, or performance checks.

use jarvis_qa::{
    decide, plan_from_gates_json, CriterionLink, FailureClass, FailureRoute, QaAdapter,
    QaObservation, QaRequest, QaSignal, QaStage, StepObservation, MAX_RERUNS,
};

fn step(
    step_id: &str,
    attempt: u32,
    exit_code: i32,
    evidence: Option<&str>,
    class_hint: Option<FailureClass>,
) -> QaObservation {
    QaObservation::Step(StepObservation {
        step_id: step_id.to_owned(),
        attempt,
        exit_code,
        evidence: evidence.map(str::to_owned),
        class_hint,
    })
}

fn plan(text: &str) -> jarvis_qa::QaPlan {
    plan_from_gates_json(text).unwrap_or_else(|err| panic!("plan: {err}"))
}

struct Scripted {
    observations: Vec<QaObservation>,
}

impl QaAdapter for Scripted {
    fn id(&self) -> &str {
        "scripted"
    }

    fn observe(&self, request: &QaRequest<'_>) -> Result<Vec<QaObservation>, String> {
        let _ = (request.card_id, request.run_id, request.plan);
        Ok(self.observations.clone())
    }
}

/// FR-9.1 The system shall read a project's `gates.json` and run each gate as an isolated step with its own logs, exit code and evidence file.
#[test]
fn fr_9_1_reads_gates_json_into_one_isolated_step_per_command() {
    let text = r#"{
        "commands": [
            {"id": "lint", "argv": ["cargo", "fmt", "--check"], "stage": "lint"},
            {"id": "unit", "argv": ["cargo", "test", "ac"]}
        ]
    }"#;
    let parsed = plan(text);
    assert_eq!(parsed.steps.len(), 2);
    assert_eq!(parsed.steps[0].id, "lint");
    assert_eq!(
        parsed.steps[0].argv,
        vec!["cargo".to_owned(), "fmt".to_owned(), "--check".to_owned()]
    );
    assert_eq!(parsed.steps[0].stage, QaStage::Lint);
    assert_eq!(parsed.steps[1].id, "unit");
    assert_eq!(
        parsed.steps[1].argv,
        vec!["cargo".to_owned(), "test".to_owned(), "ac".to_owned()]
    );
    assert_eq!(parsed.steps[1].stage, QaStage::Unit);
    assert_ne!(parsed.steps[0].argv, parsed.steps[1].argv);

    let err = plan_from_gates_json("{").unwrap_err();
    assert!(!err.is_empty());
}

/// FR-9.2 The system shall support stages: lint, typecheck, unit, integration, API contract, migration, browser E2E, visual regression, accessibility, security, performance, independent review, smoke after deploy.
#[test]
fn fr_9_2_supports_lint_typecheck_unit_integration_api_contract_migration_browser_e2e_visual_regression_accessibility_security_performance_independent_review_and_smoke_after_deploy(
) {
    let expected = [
        "lint",
        "typecheck",
        "unit",
        "integration",
        "api_contract",
        "migration",
        "browser_e2e",
        "visual_regression",
        "accessibility",
        "security",
        "performance",
        "independent_review",
        "smoke_after_deploy",
    ];
    assert_eq!(QaStage::ALL.map(QaStage::as_str), expected);
    for stage in QaStage::ALL {
        let name = stage.as_str();
        let text = format!(r#"{{"commands":[{{"id":"only","argv":["true"],"stage":"{name}"}}]}}"#);
        let parsed = plan(&text);
        assert_eq!(parsed.steps[0].stage, stage);
    }
    let err =
        plan_from_gates_json(r#"{"commands":[{"id":"only","argv":["true"],"stage":"mystery"}]}"#)
            .unwrap_err();
    assert!(err.contains("unknown qa stage"), "{err}");
}

/// FR-9.3 The system shall never record a gate as passed without a command exit code of 0 and a stored evidence artifact.
#[test]
fn fr_9_3_never_records_a_pass_without_exit_code_0_and_a_stored_evidence_artifact() {
    let parsed = plan(r#"{"commands":[{"id":"unit","argv":["cargo","test"]}]}"#);
    let cases = [
        step("unit", 1, 0, None, None),
        step("unit", 1, 0, Some(""), None),
        step("unit", 1, 0, Some("   "), None),
        step("unit", 1, 1, Some("qa/unit.log"), None),
    ];
    for observation in cases {
        let decision = decide("run-1", &parsed, &[observation], &[]);
        assert!(
            decision
                .signals
                .iter()
                .all(|signal| !matches!(signal, QaSignal::Passed { .. })),
            "recorded a pass: {:?}",
            decision.signals
        );
        assert!(matches!(
            decision.signals.last(),
            Some(QaSignal::ReturnToBuild { .. })
        ));
    }

    let passed = decide(
        "run-ok",
        &parsed,
        &[step("unit", 1, 0, Some("qa/unit.log"), None)],
        &[],
    );
    assert_eq!(
        passed.signals,
        vec![
            QaSignal::Started {
                run_id: "run-ok".into(),
            },
            QaSignal::Passed {
                run_id: "run-ok".into(),
                evidence: "qa/unit.log".into(),
            },
        ]
    );

    let empty = decide("run-empty", &plan_from_gates_json("{}").unwrap(), &[], &[]);
    assert!(matches!(
        empty.signals.last(),
        Some(QaSignal::ReturnToBuild { reason, .. }) if reason == "no gates configured"
    ));
}

/// FR-9.4 When a gate fails, the system shall classify the failure (product code, test, flaky, environment, infrastructure) and route it: product code and test to the owning agent, flaky to the flake tracker, environment and infrastructure to a human.
#[test]
fn fr_9_4_routes_product_code_and_test_to_the_owning_agent_flaky_to_the_flake_tracker_and_environment_and_infrastructure_to_a_human(
) {
    let text = r#"{
        "commands": [
            {"id": "product", "argv": ["true"]},
            {"id": "tests", "argv": ["true"]},
            {"id": "flake", "argv": ["true"]},
            {"id": "env", "argv": ["true"]},
            {"id": "infra", "argv": ["true"]}
        ]
    }"#;
    let parsed = plan(text);
    let observations = vec![
        step(
            "product",
            1,
            2,
            Some("qa/product.log"),
            Some(FailureClass::ProductCode),
        ),
        step(
            "tests",
            1,
            2,
            Some("qa/tests.log"),
            Some(FailureClass::Test),
        ),
        step(
            "flake",
            1,
            2,
            Some("qa/flake.log"),
            Some(FailureClass::Flaky),
        ),
        step(
            "env",
            1,
            2,
            Some("qa/env.log"),
            Some(FailureClass::Environment),
        ),
        step(
            "infra",
            1,
            2,
            Some("qa/infra.log"),
            Some(FailureClass::Infrastructure),
        ),
    ];
    let decision = decide("run-route", &parsed, &observations, &[]);
    assert!(matches!(
        decision.signals.last(),
        Some(QaSignal::ReturnToBuild { .. })
    ));
    let routes: Vec<_> = decision
        .routes
        .iter()
        .map(|routed| (routed.step_id.as_str(), routed.class, routed.route))
        .collect();
    assert_eq!(
        routes,
        vec![
            (
                "product",
                FailureClass::ProductCode,
                FailureRoute::OwningAgent
            ),
            ("tests", FailureClass::Test, FailureRoute::OwningAgent),
            ("flake", FailureClass::Flaky, FailureRoute::FlakeTracker),
            ("env", FailureClass::Environment, FailureRoute::Human),
            ("infra", FailureClass::Infrastructure, FailureRoute::Human),
        ]
    );
}

/// FR-9.5 The system shall detect flaky tests by rerunning failures up to 2 times and marking tests that pass on rerun.
#[test]
fn fr_9_5_marks_a_failure_that_passes_within_two_reruns_as_flaky() {
    assert_eq!(MAX_RERUNS, 2);
    let parsed = plan(r#"{"commands":[{"id":"unit","argv":["cargo","test"]}]}"#);
    for passing_attempt in [2_u32, 3] {
        let observations = vec![
            step(
                "unit",
                1,
                1,
                Some("qa/fail.log"),
                Some(FailureClass::ProductCode),
            ),
            step("unit", passing_attempt, 0, Some("qa/pass.log"), None),
        ];
        let decision = decide("run-flake", &parsed, &observations, &[]);
        assert_eq!(
            decision.signals.last(),
            Some(&QaSignal::Passed {
                run_id: "run-flake".into(),
                evidence: "qa/pass.log".into(),
            })
        );
        assert_eq!(decision.routes.len(), 1);
        assert_eq!(decision.routes[0].class, FailureClass::Flaky);
        assert_eq!(decision.routes[0].route, FailureRoute::FlakeTracker);
    }
}

/// FR-9.5 A pass after more than two reruns does not count.
#[test]
fn fr_9_5_does_not_accept_a_pass_after_more_than_two_reruns() {
    let parsed = plan(r#"{"commands":[{"id":"unit","argv":["cargo","test"]}]}"#);
    let observations = vec![
        step("unit", 1, 1, Some("qa/1.log"), None),
        step("unit", 2, 1, Some("qa/2.log"), None),
        step("unit", 3, 1, Some("qa/3.log"), None),
        step("unit", 4, 0, Some("qa/4.log"), None),
    ];
    let decision = decide("run-late", &parsed, &observations, &[]);
    assert!(matches!(
        decision.signals.last(),
        Some(QaSignal::ReturnToBuild { .. })
    ));
    assert!(decision
        .signals
        .iter()
        .all(|signal| !matches!(signal, QaSignal::Passed { .. })));
}

/// FR-9.6 The system shall map each acceptance criterion (AC-n) to at least one test and show uncovered criteria on the card.
#[test]
fn fr_9_6_lists_acceptance_criteria_that_map_to_no_test() {
    let parsed = plan(r#"{"commands":[{"id":"unit","argv":["cargo","test"]}]}"#);
    let criteria = vec![
        CriterionLink {
            id: "AC-1".into(),
            tests: vec!["tests/ac1.rs".into()],
        },
        CriterionLink {
            id: "AC-2".into(),
            tests: vec![],
        },
        CriterionLink {
            id: "AC-3".into(),
            tests: vec!["   ".into()],
        },
    ];
    let decision = decide(
        "run-ac",
        &parsed,
        &[step("unit", 1, 0, Some("qa/unit.log"), None)],
        &criteria,
    );
    assert_eq!(
        decision.uncovered,
        vec!["AC-2".to_owned(), "AC-3".to_owned()]
    );
    assert!(!decision.uncovered.iter().any(|id| id == "AC-1"));
}

/// Adapters never write the event log. jarvisd maps signals.
#[test]
fn qa_adapter_returns_observations_and_does_not_write_the_event_log() {
    let manifest = include_str!("../Cargo.toml");
    assert!(
        !manifest.contains("jarvis-store"),
        "the QA adapter crate must not depend on the event log"
    );
    assert!(
        !manifest.contains("jarvis-events"),
        "the QA adapter crate must not emit event kinds"
    );
    assert!(
        !manifest.contains("jarvisd"),
        "the QA adapter crate must not append through the daemon"
    );

    let parsed = plan(r#"{"commands":[{"id":"unit","argv":["cargo","test"],"stage":"unit"}]}"#);
    let observations = vec![step("unit", 1, 0, Some("qa/unit.log"), None)];
    let adapter = Scripted {
        observations: observations.clone(),
    };
    let request = QaRequest {
        card_id: "card-1",
        run_id: "run-1",
        plan: &parsed,
    };
    let got = adapter.observe(&request).expect("observe");
    assert_eq!(got, observations);
    let decision = decide("run-1", &parsed, &got, &[]);
    let encoded = serde_json::to_value(&decision.signals).unwrap();
    let text = encoded.to_string();
    assert!(!text.contains("\"seq\""));
    assert!(!text.contains("card_id"));
    assert!(matches!(
        decision.signals[0],
        QaSignal::Started { ref run_id } if run_id == "run-1"
    ));
}
