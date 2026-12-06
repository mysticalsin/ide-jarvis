//! FR-4.3–FR-4.6. Each test name states its criterion.
//!
//! The registry log is real. No agent process is spawned.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use jarvis_agents::{
    family_for, Budget, ExitOutcome, HireRequest, HiredAgent, MockProcess, PermissionPolicy,
    Permissions, PhaseView, Registry, RegistryError, RunSpec, RuntimeKind, WorkspaceType,
    OUTPUT_TAIL_LINES,
};
use jarvis_events::{EventKind, ModelFamily, RequestKind, Workspace};

static TEMP: AtomicU64 = AtomicU64::new(0);

fn open() -> (PathBuf, Registry) {
    let n = TEMP.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("jarvis-registry-{n}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("registry.jsonl");
    let registry = Registry::open(&path).unwrap();
    (dir, registry)
}

fn hire_request() -> HireRequest {
    HireRequest {
        org_id: "amaris".into(),
        project_id: "jarvis".into(),
        name: "Devon".into(),
        role: "builder".into(),
        avatar: "comet-blue".into(),
        runtime: RuntimeKind::Codex,
        model: "gpt-5.2".into(),
        fallback_model: "gpt-5.1".into(),
        harness_version: "harness-9.9.9+build.3".into(),
        skills: vec!["review".into(), "gates".into()],
        mcp_tools: vec!["github".into(), "filesystem".into()],
        workspace_type: WorkspaceType::Worktree,
        permissions: Permissions {
            file_write_outside_workspace: PermissionPolicy::Ask,
            command: PermissionPolicy::Ask,
            network: PermissionPolicy::Deny,
            secret: PermissionPolicy::Ask,
        },
        budget: Budget {
            per_task_usd_micros: 500_000,
            per_day_usd_micros: 5_000_000,
        },
    }
}

fn spec(model_id: &str) -> RunSpec {
    RunSpec {
        org_id: "amaris".into(),
        project_id: "jarvis".into(),
        card_id: "c1".into(),
        workspace_id: "/data/worktrees/c1".into(),
        branch: "jarvis/c1-fix".into(),
        model_id: model_id.into(),
        adapter_version: "adapter-1.2.3".into(),
        workspace_snapshot_id: "snap-abc".into(),
    }
}

/// FR-4.3 The system shall keep an agent registry where the user hires an agent: name, role, avatar, runtime, model and fallback, harness version, skills, MCP tools, workspace type, permissions, budget per task and per day.
#[test]
fn fr_4_3_hire_records_name_role_avatar_runtime_model_fallback_harness_skills_mcp_workspace_permissions_and_budget(
) {
    let (dir, mut registry) = open();
    let hired = registry.hire(hire_request(), 1_700_000_000_000).unwrap();
    assert_eq!(
        hired,
        HiredAgent {
            id: "devon".into(),
            org_id: "amaris".into(),
            project_id: "jarvis".into(),
            name: "Devon".into(),
            role: "builder".into(),
            avatar: "comet-blue".into(),
            runtime: RuntimeKind::Codex,
            model: "gpt-5.2".into(),
            fallback_model: "gpt-5.1".into(),
            harness_version: "harness-9.9.9+build.3".into(),
            skills: vec!["review".into(), "gates".into()],
            mcp_tools: vec!["github".into(), "filesystem".into()],
            workspace_type: WorkspaceType::Worktree,
            permissions: Permissions {
                file_write_outside_workspace: PermissionPolicy::Ask,
                command: PermissionPolicy::Ask,
                network: PermissionPolicy::Deny,
                secret: PermissionPolicy::Ask,
            },
            budget: Budget {
                per_task_usd_micros: 500_000,
                per_day_usd_micros: 5_000_000,
            },
            hired_at_ms: 1_700_000_000_000,
        }
    );

    let reopened = Registry::open(dir.join("registry.jsonl")).unwrap();
    assert_eq!(reopened.agents("amaris", "jarvis"), vec![hired]);
    assert!(
        fs::read_dir(&dir)
            .unwrap()
            .all(|entry| entry.unwrap().file_name() == "registry.jsonl"),
        "the registry writes its own log and does not open the board event log"
    );
    let _ = fs::remove_dir_all(dir);
}

/// FR-4.3 A hire without a budget, with an empty name, or with a duplicate name is rejected and not stored.
#[test]
fn fr_4_3_hire_rejects_a_missing_budget_a_blank_name_and_a_duplicate_name() {
    let (dir, mut registry) = open();
    let mut over = hire_request();
    over.budget.per_task_usd_micros = 9;
    over.budget.per_day_usd_micros = 1;
    let err = registry.hire(over, 1).unwrap_err();
    assert!(
        matches!(err, RegistryError::Budget { .. }),
        "per-task budget cannot exceed the day budget: {err}"
    );

    let mut blank = hire_request();
    blank.name = "  ".into();
    let err = registry.hire(blank, 1).unwrap_err();
    assert!(
        matches!(err, RegistryError::Invalid { field: "name", .. }),
        "blank name is rejected: {err}"
    );

    registry.hire(hire_request(), 2).unwrap();
    let mut again = hire_request();
    again.name = "devon".into();
    let err = registry.hire(again, 3).unwrap_err();
    assert!(
        matches!(err, RegistryError::DuplicateName { .. }),
        "the same name in one project is rejected: {err}"
    );
    assert_eq!(registry.agents("amaris", "jarvis").len(), 1);
    let _ = fs::remove_dir_all(dir);
}

/// FR-4.4 When an agent emits a permission request, the system shall emit agent_needs_input with the request text and a typed request kind.
#[test]
fn fr_4_4_permission_request_emits_agent_needs_input_with_text_and_typed_kind() {
    let (dir, mut registry) = open();
    let agent = registry.hire(hire_request(), 1).unwrap();
    let (run, _) = registry.begin_run(&agent.id, spec("gpt-5.2"), 2).unwrap();
    let cases = [
        (
            RequestKind::FileWriteOutsideWorkspace,
            "write /etc/hosts",
            "file_write_outside_workspace",
        ),
        (RequestKind::Command, "allow cargo test", "command"),
        (RequestKind::Network, "connect to crates.io", "network"),
        (RequestKind::Secret, "read API_TOKEN", "secret"),
    ];
    for (kind, text, wire) in cases {
        let (notice, event) = registry.permission(&run.run_id, text, kind).unwrap();
        assert_eq!(notice.text, text);
        assert_eq!(notice.request_kind, kind);
        match event.kind {
            EventKind::AgentNeedsInput { ref reason } => assert_eq!(reason, text),
            other => panic!("expected agent_needs_input, got {other:?}"),
        }
        assert_eq!(event.corr.request_kind, Some(kind));
        let encoded = serde_json::to_string(&event).unwrap();
        assert!(
            encoded.contains(&format!("\"request_kind\":\"{wire}\"")),
            "typed kind must be on the event: {encoded}"
        );
        assert!(
            encoded.contains(&format!("\"reason\":\"{text}\"")),
            "request text must be on the event: {encoded}"
        );
    }
    let _ = fs::remove_dir_all(dir);
}

/// FR-4.5 The system shall record, on every run, the exact harness version, model id, adapter version and workspace snapshot id.
#[test]
fn fr_4_5_every_run_records_harness_version_model_id_adapter_version_and_workspace_snapshot_id() {
    let (dir, mut registry) = open();
    let agent = registry.hire(hire_request(), 1).unwrap();
    let (run, event) = registry.begin_run(&agent.id, spec("gpt-5.1"), 2).unwrap();
    assert_eq!(run.harness_version, "harness-9.9.9+build.3");
    assert_eq!(
        run.model_id, "gpt-5.1",
        "the fallback that actually runs is recorded"
    );
    assert_eq!(run.adapter_version, "adapter-1.2.3");
    assert_eq!(run.workspace_snapshot_id, "snap-abc");
    assert_eq!(run.family, family_for(RuntimeKind::Codex));
    assert_eq!(run.family, ModelFamily::OpenAi);
    assert_eq!(
        event.corr.harness_version.as_deref(),
        Some(run.harness_version.as_str())
    );
    assert_eq!(event.corr.model_id.as_deref(), Some("gpt-5.1"));
    assert_eq!(event.corr.adapter_version.as_deref(), Some("adapter-1.2.3"));
    assert_eq!(
        event.corr.workspace_snapshot_id.as_deref(),
        Some("snap-abc")
    );
    assert_eq!(event.corr.run_id.as_deref(), Some(run.run_id.as_str()));
    assert!(matches!(
        event.kind,
        EventKind::AgentStarted {
            workspace: Workspace::Worktree { ref path },
            ..
        } if path == "/data/worktrees/c1"
    ));

    let rejected = registry
        .begin_run(&agent.id, spec("not-hired"), 3)
        .unwrap_err();
    assert!(matches!(rejected, RegistryError::ModelNotHired { .. }));
    let _ = fs::remove_dir_all(dir);
}

/// FR-4.6 If an agent process exits unexpectedly, the system shall emit blocked with the exit code and last 200 lines of output, and offer restart in the same workspace.
#[test]
fn fr_4_6_unexpected_exit_emits_blocked_with_exit_code_last_200_lines_and_restart_in_the_same_workspace(
) {
    let (dir, mut registry) = open();
    let agent = registry.hire(hire_request(), 1).unwrap();
    let (run, _) = registry.begin_run(&agent.id, spec("gpt-5.2"), 2).unwrap();
    let lines: Vec<String> = (0..OUTPUT_TAIL_LINES + 5)
        .map(|n| format!("line-{n:04}"))
        .collect();
    registry.push_lines(&run.run_id, lines).unwrap();

    let outcome = registry.finish(&run.run_id, Some(9)).unwrap();
    let ExitOutcome::Unexpected { exit, event } = outcome else {
        panic!("non-zero exit must be blocked");
    };
    assert_eq!(exit.exit_code, Some(9));
    assert_eq!(exit.output_tail_lines, OUTPUT_TAIL_LINES);
    assert_eq!(exit.restart_workspace_id, "/data/worktrees/c1");
    assert_eq!(exit.workspace_snapshot_id, "snap-abc");
    let tail_lines: Vec<&str> = exit.output_tail.split('\n').collect();
    assert_eq!(tail_lines.len(), OUTPUT_TAIL_LINES);
    assert_eq!(tail_lines[0], "line-0005");
    assert_eq!(*tail_lines.last().unwrap(), "line-0204");
    assert!(!exit.output_tail.contains("line-0000"));
    assert!(!exit.output_tail.contains("line-0004"));

    match &event.kind {
        EventKind::Blocked { reason } => assert_eq!(reason, "process exit 9"),
        other => panic!("expected blocked, got {other:?}"),
    }
    assert_eq!(event.corr.exit_code, Some(9));
    assert_eq!(
        event.corr.output_tail.as_deref(),
        Some(exit.output_tail.as_str())
    );
    assert_eq!(
        event.corr.restart_workspace_id.as_deref(),
        Some("/data/worktrees/c1")
    );
    assert_eq!(
        event.corr.workspace_snapshot_id.as_deref(),
        Some("snap-abc")
    );
    assert_eq!(
        event.corr.harness_version.as_deref(),
        Some("harness-9.9.9+build.3")
    );
    assert_eq!(event.corr.model_id.as_deref(), Some("gpt-5.2"));
    assert_eq!(event.corr.adapter_version.as_deref(), Some("adapter-1.2.3"));

    let (restarted, restart_event) = registry.accept_restart(&run.run_id, 3).unwrap();
    assert_eq!(
        restarted.parent_run_id.as_deref(),
        Some(run.run_id.as_str())
    );
    assert_eq!(restarted.workspace_id, run.workspace_id);
    assert_eq!(restarted.workspace_snapshot_id, run.workspace_snapshot_id);
    assert_eq!(restarted.harness_version, run.harness_version);
    assert_eq!(restarted.model_id, run.model_id);
    assert_eq!(restarted.adapter_version, run.adapter_version);
    assert_eq!(
        restart_event.corr.workspace_snapshot_id.as_deref(),
        Some("snap-abc")
    );
    assert!(matches!(restart_event.kind, EventKind::AgentStarted { .. }));
    let again = registry.accept_restart(&run.run_id, 4).unwrap_err();
    assert!(matches!(again, RegistryError::NoRestartOffer { .. }));
    assert_eq!(MockProcess::LABEL, "MOCK");
    let _ = fs::remove_dir_all(dir);
}

/// FR-4.6 A signal is an unexpected exit. Exit code 0 is not blocked.
#[test]
fn fr_4_6_signal_exit_offers_restart_and_clean_exit_zero_does_not_emit_blocked() {
    let (dir, mut registry) = open();
    let agent = registry.hire(hire_request(), 1).unwrap();
    let (clean_run, _) = registry.begin_run(&agent.id, spec("gpt-5.2"), 2).unwrap();
    registry
        .push_lines(&clean_run.run_id, vec!["done".into()])
        .unwrap();
    let clean = registry.finish(&clean_run.run_id, Some(0)).unwrap();
    assert!(matches!(clean, ExitOutcome::Clean { .. }));
    assert!(matches!(
        registry.run(&clean_run.run_id).unwrap().phase,
        PhaseView::Clean
    ));

    let mut signal_spec = spec("gpt-5.2");
    signal_spec.card_id = "c2".into();
    let (signal_run, _) = registry.begin_run(&agent.id, signal_spec, 3).unwrap();
    registry
        .push_lines(&signal_run.run_id, vec!["partial".into()])
        .unwrap();
    let outcome = registry.finish(&signal_run.run_id, None).unwrap();
    let ExitOutcome::Unexpected { exit, event } = outcome else {
        panic!("a signal must be blocked");
    };
    assert_eq!(exit.exit_code, None);
    assert_eq!(exit.output_tail, "partial");
    assert_eq!(exit.output_tail_lines, 1);
    assert_eq!(exit.restart_workspace_id, signal_run.workspace_id);
    match event.kind {
        EventKind::Blocked { reason } => assert_eq!(reason, "process exit signal"),
        other => panic!("expected blocked, got {other:?}"),
    }
    assert!(event.corr.exit_code.is_none());
    assert_eq!(event.corr.output_tail.as_deref(), Some("partial"));
    assert_eq!(
        event.corr.restart_workspace_id.as_deref(),
        Some(signal_run.workspace_id.as_str())
    );
    let _ = fs::remove_dir_all(dir);
}
