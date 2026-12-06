//! FR-11 acceptance tests. Each test name is the criterion it checks.
//!
//! Hindsight banks are not implemented here. `memory_policy` is a string on
//! the harness file.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use jarvis_harness::{
    Actor, ApprovalAction, EvalCase, FailedRun, HarnessFile, LoopBudgets, Reject, ReplayReport,
    Studio, StudioError, Trace, LIVE_FLEET_METRICS_LABEL, PROMOTION_DEPLOY_LABEL, PROMOTION_EFFECT,
};

fn temp(label: &str) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("jarvis-harness-{label}-{n}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn human() -> Actor {
    Actor::Human { id: "owner".into() }
}

fn agent() -> Actor {
    Actor::Agent {
        id: "agent-1".into(),
    }
}

fn sample(version: &str, instructions: &str) -> HarnessFile {
    HarnessFile {
        id: "default".into(),
        version: version.into(),
        instructions: instructions.into(),
        model_routing: "frontier: plan".into(),
        context_policy: "surgical".into(),
        memory_policy: "names the banks a role may read".into(),
        skills: vec!["review".into()],
        tools: vec!["shell".into()],
        permissions: vec!["workspace-write".into()],
        loop_budgets: LoopBudgets {
            max_iterations: 8,
            max_tokens: 20_000,
        },
        stop_conditions: vec!["tests-pass".into()],
    }
}

fn case(id: &str, mandatory: bool) -> EvalCase {
    EvalCase {
        id: id.into(),
        title: id.into(),
        mandatory,
        input: format!("input {id}"),
        tool_calls: vec![],
        model_responses: vec![],
    }
}

fn trace(
    version: &str,
    case_id: &str,
    passed: bool,
    cost: u64,
    tokens: u64,
    duration_ms: u64,
) -> Trace {
    Trace {
        version: version.into(),
        case_id: case_id.into(),
        passed,
        cost,
        tokens,
        duration_ms,
        tool_calls: vec!["tool".into()],
        model_responses: vec!["response".into()],
    }
}

fn rejection(err: StudioError) -> Reject {
    match err {
        StudioError::Reject(reject) => reject,
        StudioError::Store(message) => panic!("store error: {message}"),
    }
}

fn staged(label: &str) -> (PathBuf, Studio) {
    let root = temp(label);
    let mut studio = Studio::open(&root).unwrap();
    studio
        .publish(human(), sample("1.0.0", "baseline instructions"))
        .unwrap();
    studio
        .promote(human(), "1.0.0", "initial human approval")
        .unwrap();
    studio
        .publish(agent(), sample("1.1.0", "candidate instructions"))
        .unwrap();
    studio
        .freeze_eval_set(human(), vec![case("keep", true), case("extra", false)])
        .unwrap();
    studio
        .record_trace(trace("1.0.0", "keep", true, 4, 40, 20))
        .unwrap();
    studio
        .record_trace(trace("1.0.0", "extra", false, 6, 60, 30))
        .unwrap();
    studio
        .record_trace(trace("1.1.0", "keep", true, 3, 30, 15))
        .unwrap();
    studio
        .record_trace(trace("1.1.0", "extra", true, 5, 50, 25))
        .unwrap();
    (root, studio)
}

/// FR-11.1 The system shall version every harness as a file with a semantic version.
#[test]
fn fr_11_1_harness_file_is_stored_with_a_semantic_version() {
    let root = temp("fr111");
    let mut studio = Studio::open(&root).unwrap();
    studio
        .publish(human(), sample("1.2.3", "baseline instructions"))
        .unwrap();
    studio
        .publish(agent(), sample("1.2.4", "next instructions"))
        .unwrap();
    let path = root.join("versions/1.2.3.json");
    let text = fs::read_to_string(&path).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    for key in [
        "instructions",
        "model_routing",
        "context_policy",
        "memory_policy",
        "skills",
        "tools",
        "permissions",
        "loop_budgets",
        "stop_conditions",
    ] {
        assert!(value.get(key).is_some(), "{key} missing from {text}");
    }
    assert_eq!(value["memory_policy"], "names the banks a role may read");
    assert_eq!(value["version"], "1.2.3");
    for bad in ["1.2", "v1.0.0", "01.0.0", "1.0.0-rc1"] {
        let err = rejection(studio.publish(human(), sample(bad, "nope")).unwrap_err());
        assert!(
            matches!(err, Reject::InvalidVersion(ref raw) if raw == bad),
            "{bad}: {err:?}"
        );
    }
    drop(studio);
    let studio = Studio::open(&root).unwrap();
    let snap = studio.snapshot("demo");
    assert_eq!(snap.versions.len(), 2);
    assert_eq!(snap.versions[0].path, "versions/1.2.3.json");
    assert!(root.join(&snap.versions[0].path).is_file());
}

/// FR-11.2 The system shall show a diff between any two harness versions.
#[test]
fn fr_11_2_diff_between_any_two_harness_versions() {
    let root = temp("fr112");
    let mut studio = Studio::open(&root).unwrap();
    studio
        .publish(human(), sample("1.0.0", "baseline instructions"))
        .unwrap();
    studio
        .publish(human(), sample("1.1.0", "candidate instructions"))
        .unwrap();
    let diff = studio.diff("1.0.0", "1.1.0").unwrap();
    assert!(diff.changes.iter().any(|change| {
        change.field == "instructions"
            && change.before == "baseline instructions"
            && change.after == "candidate instructions"
    }));
    assert!(diff
        .changes
        .iter()
        .all(|change| change.field != "model_routing"));
    assert!(studio.diff("1.0.0", "1.0.0").unwrap().changes.is_empty());
    let err = rejection(studio.diff("1.0.0", "9.9.9").unwrap_err());
    assert!(matches!(err, Reject::UnknownVersion(_)));
}

/// FR-11.3 A failed run can be frozen with its input, tool calls, and model responses.
/// Replay of that recording makes no model calls.
#[test]
fn fr_11_3_failed_run_freezes_as_a_regression_and_replay_makes_no_model_calls() {
    let root = temp("fr113");
    let mut studio = Studio::open(&root).unwrap();
    studio
        .publish(human(), sample("1.0.0", "baseline instructions"))
        .unwrap();
    studio
        .promote(human(), "1.0.0", "initial human approval")
        .unwrap();
    let passing = FailedRun {
        run_id: "run-ok".into(),
        failed: false,
        harness_version: "1.0.0".into(),
        case_id: "keep".into(),
        title: "keep".into(),
        mandatory: true,
        input: "input keep".into(),
        tool_calls: vec!["read file".into()],
        model_responses: vec!["done".into()],
        passed: true,
        cost: 1,
        tokens: 1,
        duration_ms: 1,
    };
    let err = rejection(studio.offer_regression(passing).unwrap_err());
    assert!(matches!(err, Reject::RunDidNotFail));

    let failed = FailedRun {
        run_id: "run-bad".into(),
        failed: true,
        harness_version: "1.0.0".into(),
        case_id: "keep".into(),
        title: "keep".into(),
        mandatory: true,
        input: "input keep".into(),
        tool_calls: vec!["read file".into()],
        model_responses: vec!["no".into()],
        passed: false,
        cost: 9,
        tokens: 90,
        duration_ms: 40,
    };
    assert_eq!(studio.offer_regression(failed).unwrap(), "run-bad");
    let err = rejection(studio.accept_regression(agent(), "run-bad").unwrap_err());
    assert!(matches!(err, Reject::AgentCannotAccept));
    assert!(err.recorded());
    assert_eq!(studio.snapshot("demo").offers.len(), 1);
    assert!(!studio.snapshot("demo").eval_set.frozen);

    studio.accept_regression(human(), "run-bad").unwrap();
    let snap = studio.snapshot("demo");
    assert!(snap.eval_set.frozen);
    assert_eq!(snap.offers.len(), 0);
    let frozen = &snap.eval_set.cases[0];
    assert_eq!(frozen.input, "input keep");
    assert_eq!(frozen.tool_calls, vec!["read file".to_owned()]);
    assert_eq!(frozen.model_responses, vec!["no".to_owned()]);
    let recorded = studio.recorded_trace("1.0.0", "keep").unwrap();
    assert_eq!(recorded.tool_calls, vec!["read file".to_owned()]);
    assert_eq!(recorded.model_responses, vec!["no".to_owned()]);

    studio
        .publish(human(), sample("1.1.0", "candidate instructions"))
        .unwrap();
    studio
        .record_trace(trace("1.1.0", "keep", true, 4, 40, 20))
        .unwrap();
    let report = studio.replay("1.1.0").unwrap();
    assert_eq!(report.model_calls, 0);
    assert_eq!(report.source, "recorded");
    assert!(report.passed);

    drop(studio);
    let studio = Studio::open(&root).unwrap();
    let report = studio.snapshot("demo").replay.unwrap();
    assert_eq!(report.model_calls, 0);
    assert_eq!(
        studio
            .recorded_trace("1.0.0", "keep")
            .unwrap()
            .model_responses,
        vec!["no".to_owned()]
    );
}

/// FR-11.4 The frozen evaluation set cannot be edited by an agent.
#[test]
fn fr_11_4_frozen_eval_set_rejects_agent_edits() {
    let root = temp("fr114");
    let mut studio = Studio::open(&root).unwrap();
    studio
        .publish(human(), sample("1.0.0", "baseline instructions"))
        .unwrap();
    let err = rejection(
        studio
            .freeze_eval_set(agent(), vec![case("keep", true)])
            .unwrap_err(),
    );
    assert!(matches!(err, Reject::AgentEvalEdit));
    assert!(err.recorded());
    studio
        .freeze_eval_set(human(), vec![case("keep", true)])
        .unwrap();
    let proposed = EvalCase {
        id: "keep".into(),
        title: "rewritten".into(),
        mandatory: false,
        input: "tampered".into(),
        tool_calls: vec!["tampered".into()],
        model_responses: vec!["tampered".into()],
    };
    let err = rejection(studio.edit_eval_set(agent(), vec![proposed]).unwrap_err());
    assert_eq!(err, Reject::AgentEvalEdit);
    assert!(err.recorded());
    let snap = studio.snapshot("demo");
    assert!(snap.eval_set.frozen);
    assert!(!snap.eval_set.agents_can_edit);
    assert_eq!(snap.eval_set.cases[0].input, "input keep");
    assert!(snap
        .audit
        .iter()
        .any(|entry| entry.kind == "eval_edit_rejected"));
    let err = rejection(
        studio
            .edit_eval_set(human(), vec![case("other", true)])
            .unwrap_err(),
    );
    assert_eq!(err, Reject::FrozenEval);
    assert_eq!(studio.snapshot("demo").eval_set.cases.len(), 1);

    drop(studio);
    let studio = Studio::open(&root).unwrap();
    assert_eq!(
        studio.snapshot("demo").eval_set.cases[0].input,
        "input keep"
    );
}

/// FR-11.5 Replay compares pass rate, cost, tokens, and duration, and does not invent a missing trace.
#[test]
fn fr_11_5_replay_compares_pass_rate_cost_tokens_and_duration() {
    let (_root, mut studio) = staged("fr115");
    let report = studio.replay("1.1.0").unwrap();
    assert_eq!(
        report,
        ReplayReport {
            candidate: "1.1.0".into(),
            baseline: "1.0.0".into(),
            candidate_passed: 2,
            baseline_passed: 1,
            case_count: 2,
            candidate_cost: 8,
            baseline_cost: 10,
            candidate_tokens: 80,
            baseline_tokens: 100,
            candidate_duration_ms: 40,
            baseline_duration_ms: 50,
            model_calls: 0,
            mandatory_regressions: vec![],
            passed: true,
            source: "recorded".into(),
        }
    );

    let root = temp("fr115-missing");
    let mut missing = Studio::open(&root).unwrap();
    missing
        .publish(human(), sample("1.0.0", "baseline instructions"))
        .unwrap();
    missing
        .promote(human(), "1.0.0", "initial human approval")
        .unwrap();
    missing
        .publish(human(), sample("1.1.0", "candidate instructions"))
        .unwrap();
    missing
        .freeze_eval_set(human(), vec![case("keep", true)])
        .unwrap();
    missing
        .record_trace(trace("1.0.0", "keep", true, 1, 1, 1))
        .unwrap();
    let err = rejection(missing.replay("1.1.0").unwrap_err());
    assert_eq!(
        err,
        Reject::MissingTrace {
            version: "1.1.0".into(),
            case_id: "keep".into(),
        }
    );
    assert!(missing.snapshot("demo").replay.is_none());

    let root = temp("fr115-equal");
    let mut equal = Studio::open(&root).unwrap();
    equal
        .publish(human(), sample("1.0.0", "baseline instructions"))
        .unwrap();
    equal
        .promote(human(), "1.0.0", "initial human approval")
        .unwrap();
    equal
        .publish(human(), sample("1.1.0", "candidate instructions"))
        .unwrap();
    equal
        .freeze_eval_set(human(), vec![case("keep", true)])
        .unwrap();
    equal
        .record_trace(trace("1.0.0", "keep", true, 1, 1, 1))
        .unwrap();
    equal
        .record_trace(trace("1.1.0", "keep", true, 1, 1, 1))
        .unwrap();
    let report = equal.replay("1.1.0").unwrap();
    assert!(!report.passed);
    assert!(report.mandatory_regressions.is_empty());
    assert_eq!(report.model_calls, 0);
}

/// FR-11.6 A candidate that passes replay can roll out to a share of new cards. The default share is 50%.
#[test]
fn fr_11_6_gray_rollout_defaults_to_half_of_new_cards() {
    let (_root, mut blocked) = staged("fr116-block");
    let err = rejection(blocked.start_rollout("1.1.0", None).unwrap_err());
    assert_eq!(err, Reject::ReplayNotPassed);
    let err = rejection(blocked.start_rollout("1.1.0", Some(0)).unwrap_err());
    assert_eq!(err, Reject::ShareOutOfRange);

    let root = temp("fr116-regress");
    let mut regress = Studio::open(&root).unwrap();
    regress
        .publish(human(), sample("1.0.0", "baseline instructions"))
        .unwrap();
    regress
        .promote(human(), "1.0.0", "initial human approval")
        .unwrap();
    regress
        .publish(human(), sample("1.1.0", "candidate instructions"))
        .unwrap();
    regress
        .freeze_eval_set(human(), vec![case("keep", true)])
        .unwrap();
    regress
        .record_trace(trace("1.0.0", "keep", true, 1, 1, 1))
        .unwrap();
    regress
        .record_trace(trace("1.1.0", "keep", false, 1, 1, 1))
        .unwrap();
    let report = regress.replay("1.1.0").unwrap();
    assert!(!report.passed);
    assert_eq!(report.mandatory_regressions, vec!["keep".to_owned()]);
    let err = rejection(regress.start_rollout("1.1.0", None).unwrap_err());
    assert_eq!(err, Reject::ReplayNotPassed);
    assert!(regress.snapshot("demo").rollout.is_none());

    let (_root, mut studio) = staged("fr116");
    studio.replay("1.1.0").unwrap();
    let rollout = studio.start_rollout("1.1.0", None).unwrap();
    assert_eq!(rollout.share_percent, 50);
    assert_eq!(rollout.live_fleet_metrics, LIVE_FLEET_METRICS_LABEL);
    assert!(!rollout.live_agents_connected);
    let low = card_for_bucket(10);
    let high = card_for_bucket(60);
    let low_assignment = studio.assign(&low).unwrap();
    assert_eq!(low_assignment.version, "1.1.0");
    assert!(low_assignment.bucket < 50);
    let high_assignment = studio.assign(&high).unwrap();
    assert_eq!(high_assignment.version, "1.0.0");
    assert_eq!(studio.assign(&low).unwrap(), low_assignment);
    let assigned = studio
        .snapshot("demo")
        .audit
        .iter()
        .filter(|entry| entry.kind == "card_assigned")
        .count();
    assert_eq!(assigned, 2);

    let (_root, mut narrow) = staged("fr116-25");
    narrow.replay("1.1.0").unwrap();
    narrow.start_rollout("1.1.0", Some(25)).unwrap();
    assert_eq!(
        narrow.assign(&card_for_bucket(10)).unwrap().version,
        "1.1.0"
    );
    assert_eq!(
        narrow.assign(&card_for_bucket(30)).unwrap().version,
        "1.0.0"
    );
}

/// FR-11.7 An agent that tries to change the production harness is rejected and the attempt is recorded.
#[test]
fn fr_11_7_agent_production_edit_is_rejected_and_recorded() {
    let root = temp("fr117");
    let mut studio = Studio::open(&root).unwrap();
    studio
        .publish(human(), sample("1.0.0", "baseline instructions"))
        .unwrap();
    studio
        .promote(human(), "1.0.0", "initial human approval")
        .unwrap();
    let err = rejection(studio.reject_production_edit(agent()).unwrap_err());
    assert_eq!(err, Reject::AgentProductionEdit);
    assert!(err.recorded());
    assert_eq!(err.message(), "agent cannot change the production harness");
    assert_eq!(studio.snapshot("demo").production.as_deref(), Some("1.0.0"));
    let log = fs::read_to_string(root.join("harness.jsonl")).unwrap();
    assert!(log.contains("agent cannot change the production harness"));
    assert!(studio
        .snapshot("demo")
        .audit
        .iter()
        .any(|entry| entry.kind == "production_edit_rejected"));
    drop(studio);
    let studio = Studio::open(&root).unwrap();
    assert_eq!(studio.snapshot("demo").production.as_deref(), Some("1.0.0"));
}

/// FR-11.8 Promote and roll back only with a human approval recorded with the evidence.
/// The effect is a stub: live agents are not deployed.
#[test]
fn fr_11_8_promote_and_rollback_require_human_approval_with_evidence() {
    let (root, mut studio) = staged("fr118");
    studio.replay("1.1.0").unwrap();
    studio.start_rollout("1.1.0", None).unwrap();
    let err = rejection(studio.reject_production_edit(human()).unwrap_err());
    assert_eq!(err, Reject::DirectProductionEdit);
    assert!(err.recorded());
    assert_eq!(studio.snapshot("demo").production.as_deref(), Some("1.0.0"));

    let err = rejection(
        studio
            .promote(agent(), "1.1.0", "agent says so")
            .unwrap_err(),
    );
    assert_eq!(err, Reject::AgentCannotApprove);
    assert!(err.recorded());
    let err = rejection(studio.promote(human(), "1.1.0", "  ").unwrap_err());
    assert_eq!(err, Reject::MissingEvidence);
    assert_eq!(studio.snapshot("demo").production.as_deref(), Some("1.0.0"));

    let approval = studio
        .promote(human(), "1.1.0", "replay passed, owner approved")
        .unwrap();
    assert_eq!(approval.action, ApprovalAction::Promote);
    assert_eq!(approval.by, "owner");
    assert_eq!(approval.evidence, "replay passed, owner approved");
    assert!(!approval.deployed_to_live_agents);
    assert_eq!(approval.effect, PROMOTION_EFFECT);
    let snap = studio.snapshot("demo");
    assert_eq!(snap.production.as_deref(), Some("1.1.0"));
    assert_eq!(snap.mock_promotion_deploy, PROMOTION_DEPLOY_LABEL);
    assert!(!snap.deployed_to_live_agents);
    assert!(snap.rollout.is_none());

    let err = rejection(studio.rollback(human(), "1.0.0", "").unwrap_err());
    assert_eq!(err, Reject::MissingEvidence);
    let rollback = studio
        .rollback(
            human(),
            "1.0.0",
            "owner rolled back with the replay attached",
        )
        .unwrap();
    assert_eq!(rollback.action, ApprovalAction::Rollback);
    assert!(!rollback.deployed_to_live_agents);
    assert_eq!(
        rollback.evidence,
        "owner rolled back with the replay attached"
    );
    assert_eq!(studio.snapshot("demo").production.as_deref(), Some("1.0.0"));

    drop(studio);
    let studio = Studio::open(&root).unwrap();
    let snap = studio.snapshot("demo");
    assert_eq!(snap.production.as_deref(), Some("1.0.0"));
    assert_eq!(snap.approvals.len(), 3);
    assert!(snap
        .approvals
        .iter()
        .all(|item| !item.deployed_to_live_agents));
    assert_eq!(snap.approvals[1].evidence, "replay passed, owner approved");
}

fn card_for_bucket(target: u8) -> String {
    for n in 0..10_000 {
        let id = format!("card{n}");
        if jarvis_harness::assignment_bucket(&id) == target {
            return id;
        }
    }
    panic!("no card for bucket {target}");
}
