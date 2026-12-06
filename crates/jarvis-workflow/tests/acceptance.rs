//! Stage 2 factory template. Each test names the rule it checks.

use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};
use jarvis_workflow::{project, template_source, NodeState, When, Workflow, NO_GATES_CONFIGURED};
use serde_json::Value;

fn envelope(seq: u64, ts: i64, kind: EventKind) -> Envelope {
    Envelope {
        id: format!("e{seq}"),
        seq,
        ts_ms: ts,
        corr: Correlation {
            org_id: "amaris".into(),
            project_id: "jarvis".into(),
            card_id: "ticket".into(),
            agent_id: Some("devon".into()),
            ..Default::default()
        },
        kind,
    }
}

fn started(family: ModelFamily) -> EventKind {
    EventKind::AgentStarted {
        family,
        workspace: Workspace::Worktree {
            path: "/tmp/ticket".into(),
        },
        branch: "jarvis/ticket-fix".into(),
    }
}

fn gate(passed: bool, advisory: bool) -> EventKind {
    EventKind::GateResult {
        gate: "check".into(),
        passed,
        evidence: "evidence/check.log".into(),
        advisory,
    }
}

fn review(family: ModelFamily, passed: bool) -> EventKind {
    EventKind::ReviewVerdict {
        family,
        passed,
        head_sha: "abc".into(),
    }
}

/// Events through a finished build and one passing gate. The gates node stays open.
fn through_build(out: &mut Vec<Envelope>) {
    let kinds = [
        EventKind::IdeaCaptured {
            title: "Ticket".into(),
        },
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/ticket/proposal.md".into(),
            size: TaskSize::M,
            touched_paths: vec![],
        },
        EventKind::TaskReady,
        started(ModelFamily::Anthropic),
        EventKind::AgentFinished,
        gate(true, false),
    ];
    for (index, kind) in kinds.into_iter().enumerate() {
        let n = (index + 1) as u64;
        out.push(envelope(n, n as i64, kind));
    }
}

fn state<'a>(
    nodes: &'a [jarvis_workflow::NodeProjection],
    id: &str,
) -> &'a jarvis_workflow::NodeProjection {
    nodes.iter().find(|node| node.id == id).expect(id)
}

/// Software factory 12-stage template JSON has twelve stages and loads back without loss.
#[test]
fn software_factory_12_stage_template_json_has_twelve_stages_and_loads_back_without_loss() {
    let workflow = Workflow::load(template_source()).expect("template loads");
    assert_eq!(workflow.id, "software-factory-12-stage");
    assert_eq!(workflow.name, "Software factory 12-stage");
    assert_eq!(workflow.nodes.len(), 12, "twelve stages");
    let stages: Vec<u32> = workflow.nodes.iter().map(|node| node.stage).collect();
    assert_eq!(stages, (1..=12).collect::<Vec<_>>());
    let ids = [
        "intake",
        "spec",
        "ready",
        "build",
        "gates",
        "review",
        "qa",
        "pull_request",
        "ci",
        "merge",
        "ship",
        "learn",
    ];
    assert_eq!(
        workflow
            .nodes
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        ids
    );
    let build = workflow
        .nodes
        .iter()
        .find(|node| node.id == "build")
        .unwrap();
    assert_eq!(build.title, "Build");
    let qa_fail = workflow
        .edges
        .iter()
        .find(|edge| edge.from == "qa" && edge.when == When::Fail)
        .expect("qa failure edge");
    assert_eq!(qa_fail.to, "build");
    let gates = workflow
        .nodes
        .iter()
        .find(|node| node.id == "gates")
        .unwrap();
    let hook = gates.hook.as_ref().expect("gates hook");
    assert_eq!(hook.kind, "gates_json");
    assert_eq!(hook.file, "gates.json");
    let encoded = serde_json::to_string(&workflow).unwrap();
    let again = Workflow::load(&encoded).expect("round trip");
    assert_eq!(again, workflow, "load back without loss");
}

/// Live node state is projected from the event log.
#[test]
fn live_node_state_is_projected_from_the_event_log() {
    let workflow = Workflow::load(template_source()).unwrap();
    let empty = project(&workflow, &[], 10);
    assert_eq!(empty.source, "event-log");
    assert_eq!(empty.mock, ["tokens", "cost"]);
    assert_eq!(empty.measured, ["state", "elapsed_ms"]);
    assert!(empty.active_node.is_none());
    assert!(empty
        .nodes
        .iter()
        .all(|node| node.state == NodeState::Idle && node.tokens.is_none() && node.cost.is_none()));

    let mut events = Vec::new();
    through_build(&mut events);
    let rest = [
        review(ModelFamily::OpenAi, true),
        EventKind::QaResult {
            passed: true,
            evidence: "qa/ok".into(),
        },
        EventKind::PrOpened {
            number: 7,
            url: "https://example.test/pull/7".into(),
        },
        EventKind::CiResult { passed: true },
        EventKind::MergeApproved { by: "tony".into() },
        EventKind::Merged { sha: "def".into() },
        EventKind::Deployed { env: "prod".into() },
        EventKind::LessonCaptured {
            lesson_id: "L-1".into(),
        },
    ];
    for kind in rest {
        let n = events.len() as u64 + 1;
        events.push(envelope(n, n as i64, kind));
    }
    let view = project(&workflow, &events, 14);
    assert!(view
        .nodes
        .iter()
        .all(|node| node.state == NodeState::Passed));
    assert!(view.active_node.is_none(), "the run finished: {view:?}");
    assert!(view.returned_to.is_none());
    assert_eq!(state(&view.nodes, "build").elapsed_ms, 2);
    assert_eq!(state(&view.nodes, "learn").elapsed_ms, 1);
    assert!(view.nodes.iter().all(|node| node.tokens.is_none()));
    let again = project(&workflow, &events, 14);
    assert_eq!(again, view, "replaying the log rebuilds the same nodes");
}

/// QA failure follows the return edge to the build node.
#[test]
fn qa_failure_follows_the_return_edge_to_the_build_node() {
    let workflow = Workflow::load(template_source()).unwrap();
    let mut events = Vec::new();
    through_build(&mut events);
    let n = events.len() as u64 + 1;
    events.push(envelope(n, n as i64, review(ModelFamily::OpenAi, true)));
    let n = events.len() as u64 + 1;
    events.push(envelope(
        n,
        n as i64,
        EventKind::QaResult {
            passed: false,
            evidence: "qa/fail".into(),
        },
    ));
    let view = project(&workflow, &events, 100);
    assert_eq!(state(&view.nodes, "qa").state, NodeState::Failed);
    assert_eq!(state(&view.nodes, "build").state, NodeState::Waiting);
    assert_eq!(
        state(&view.nodes, "build").detail.as_deref(),
        Some("returned from qa")
    );
    assert_eq!(view.active_node.as_deref(), Some("build"));
    assert_eq!(view.returned_to.as_deref(), Some("build"));
    assert_eq!(state(&view.nodes, "gates").state, NodeState::Idle);
    assert_eq!(state(&view.nodes, "review").state, NodeState::Idle);
    assert_eq!(state(&view.nodes, "intake").state, NodeState::Passed);
    assert_eq!(state(&view.nodes, "ship").state, NodeState::Idle);
    assert_eq!(state(&view.nodes, "build").elapsed_ms, 100 - n as i64);

    let n = events.len() as u64 + 1;
    events.push(envelope(n, n as i64, started(ModelFamily::Anthropic)));
    let rerun = project(&workflow, &events, 100);
    assert_eq!(state(&rerun.nodes, "build").state, NodeState::Running);
    assert_eq!(state(&rerun.nodes, "qa").state, NodeState::Failed);
    assert_eq!(rerun.returned_to.as_deref(), Some("build"));
}

/// A gate without a failure edge is refused.
#[test]
fn a_gate_without_a_failure_edge_is_refused() {
    let workflow = without_edge("gates", "fail");
    let err = workflow
        .validate()
        .expect_err("gate must have a failure edge");
    assert!(err.contains("gate gates has no failure edge"), "{err}");
}

/// A QA node without a failure edge is refused.
#[test]
fn a_qa_node_without_a_failure_edge_is_refused() {
    let workflow = without_edge("qa", "fail");
    let err = workflow
        .validate()
        .expect_err("qa must have a failure edge");
    assert!(err.contains("qa qa has no failure edge"), "{err}");
}

/// A pass-edge cycle without a Loop node is refused.
#[test]
fn a_pass_edge_cycle_without_a_loop_node_is_refused() {
    let mut value: Value = serde_json::from_str(template_source()).unwrap();
    value["edges"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "from": "learn",
            "to": "intake",
            "when": "pass"
        }));
    let workflow = Workflow::parse(&value.to_string()).unwrap();
    let err = workflow.validate().expect_err("cycle");
    assert!(err.contains("cycle without a loop node"), "{err}");
    assert!(err.contains("intake"), "{err}");
}

/// An advisory gate failure does not return work to the build node.
#[test]
fn an_advisory_gate_failure_does_not_return_work_to_the_build_node() {
    let workflow = Workflow::load(template_source()).unwrap();
    let mut events = Vec::new();
    through_build(&mut events);
    events.pop();
    let n = events.len() as u64 + 1;
    events.push(envelope(n, n as i64, gate(false, true)));
    let n = events.len() as u64 + 1;
    events.push(envelope(n, n as i64, review(ModelFamily::OpenAi, true)));
    let view = project(&workflow, &events, n as i64);
    assert_eq!(state(&view.nodes, "gates").state, NodeState::Passed);
    assert_eq!(state(&view.nodes, "build").state, NodeState::Passed);
    assert_eq!(state(&view.nodes, "review").state, NodeState::Passed);
    assert!(view.returned_to.is_none());
    assert_eq!(view.active_node.as_deref(), Some("qa"));
}

/// A missing gate run skips the gates node instead of marking it passed.
#[test]
fn a_missing_gate_run_skips_the_gates_node_instead_of_marking_it_passed() {
    let workflow = Workflow::load(template_source()).unwrap();
    let mut events = Vec::new();
    through_build(&mut events);
    events.pop();
    let n = events.len() as u64 + 1;
    events.push(envelope(n, n as i64, review(ModelFamily::OpenAi, true)));
    let view = project(&workflow, &events, n as i64);
    assert_eq!(state(&view.nodes, "gates").state, NodeState::Skipped);
    assert_ne!(state(&view.nodes, "gates").state, NodeState::Passed);
    assert_eq!(state(&view.nodes, "review").state, NodeState::Passed);
}

/// A same-family review does not mark the review node passed.
#[test]
fn a_same_family_review_does_not_mark_the_review_node_passed() {
    let workflow = Workflow::load(template_source()).unwrap();
    let mut events = Vec::new();
    through_build(&mut events);
    let n = events.len() as u64 + 1;
    events.push(envelope(n, n as i64, review(ModelFamily::Anthropic, true)));
    let view = project(&workflow, &events, n as i64);
    assert_eq!(state(&view.nodes, "review").state, NodeState::Waiting);
    assert_eq!(
        state(&view.nodes, "review").detail.as_deref(),
        Some("same family review")
    );
    assert_eq!(state(&view.nodes, "qa").state, NodeState::Idle);
}

/// A repo without gates.json leaves the gates node waiting.
#[test]
fn a_repo_without_gates_json_leaves_the_gates_node_waiting() {
    let workflow = Workflow::load(template_source()).unwrap();
    let mut events = Vec::new();
    through_build(&mut events);
    events.pop();
    let n = events.len() as u64 + 1;
    events.push(envelope(
        n,
        n as i64,
        EventKind::Blocked {
            reason: NO_GATES_CONFIGURED.to_owned(),
        },
    ));
    let view = project(&workflow, &events, n as i64);
    assert_eq!(state(&view.nodes, "gates").state, NodeState::Waiting);
    assert_eq!(
        state(&view.nodes, "gates").detail.as_deref(),
        Some(NO_GATES_CONFIGURED)
    );
    assert_eq!(state(&view.nodes, "build").state, NodeState::Passed);
    assert!(view.returned_to.is_none());
}

fn without_edge(from: &str, when: &str) -> Workflow {
    let mut value: Value = serde_json::from_str(template_source()).unwrap();
    value["edges"]
        .as_array_mut()
        .unwrap()
        .retain(|edge| edge["from"] != from || edge["when"] != when);
    Workflow::parse(&value.to_string()).unwrap()
}
