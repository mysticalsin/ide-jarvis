//! US-001 acceptance tests. Each test is named for one acceptance criterion
//! in `docs/pack/prd.json`. The quality-gate criterion is the cargo gate,
//! not a unit test.

use std::path::PathBuf;

use jarvis_events::{
    events_json_schema, parse_jsonl, Correlation, Envelope, EventKind, ModelFamily, TaskSize,
    Workspace,
};
use serde_json::{json, Value};

fn sample(kind: EventKind) -> Envelope {
    Envelope {
        id: "e1".into(),
        seq: 1,
        ts_ms: 1_000,
        corr: Correlation {
            org_id: "amaris".into(),
            project_id: "jarvis".into(),
            card_id: "c1".into(),
            ..Default::default()
        },
        kind,
    }
}

fn assert_envelope_shape(value: &Value) {
    for key in [
        "id",
        "seq",
        "ts_ms",
        "org_id",
        "project_id",
        "card_id",
        "kind",
    ] {
        assert!(value.get(key).is_some(), "envelope missing {key}");
    }
    for key in [
        "repo_id",
        "mission_id",
        "agent_id",
        "session_id",
        "run_id",
        "parent_run_id",
        "harness_version",
    ] {
        assert!(value.get(key).is_none(), "absent {key} must be omitted");
    }
}

fn assert_kind(kind: EventKind, type_name: &str, payload_keys: &[&str]) {
    let envelope = sample(kind);
    let value = serde_json::to_value(&envelope).unwrap();
    assert_envelope_shape(&value);
    let restored: Envelope = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(restored, envelope);

    let object = value["kind"].as_object().unwrap();
    assert_eq!(object["type"], type_name);
    let mut keys: Vec<_> = object
        .keys()
        .filter(|key| key.as_str() != "type")
        .cloned()
        .collect();
    keys.sort();
    let mut expected: Vec<String> = payload_keys.iter().map(|key| (*key).to_string()).collect();
    expected.sort();
    assert_eq!(keys, expected, "{type_name} payload");
}

#[test]
fn ac_crates_jarvis_events_defines_envelope_correlation_event_kind_as_in_event_contract() {
    // EVENT_CONTRACT.md example.
    let example = r#"{"id":"e57","seq":57,"ts_ms":60000000,"org_id":"amaris","project_id":"jarvis","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_needs_input","reason":"permission: run docker compose up"}}"#;
    let parsed: Envelope = serde_json::from_str(example).unwrap();
    assert_eq!(parsed.id, "e57");
    assert_eq!(parsed.seq, 57);
    assert_eq!(parsed.ts_ms, 60_000_000);
    assert_eq!(parsed.corr.org_id, "amaris");
    assert_eq!(parsed.corr.project_id, "jarvis");
    assert_eq!(parsed.corr.card_id, "pty-pool");
    assert_eq!(parsed.corr.agent_id.as_deref(), Some("devon-2"));
    assert!(matches!(
        parsed.kind,
        EventKind::AgentNeedsInput { reason } if reason == "permission: run docker compose up"
    ));

    // Optional correlation fields are present only when set.
    let mut with_corr = sample(EventKind::Unblocked);
    with_corr.corr.repo_id = Some("repo".into());
    with_corr.corr.mission_id = Some("mission".into());
    with_corr.corr.agent_id = Some("devon".into());
    with_corr.corr.session_id = Some("session".into());
    with_corr.corr.run_id = Some("run".into());
    with_corr.corr.parent_run_id = Some("parent".into());
    with_corr.corr.harness_version = Some("h1".into());
    let value = serde_json::to_value(&with_corr).unwrap();
    assert_eq!(value["repo_id"], "repo");
    assert_eq!(value["mission_id"], "mission");
    assert_eq!(value["agent_id"], "devon");
    assert_eq!(value["session_id"], "session");
    assert_eq!(value["run_id"], "run");
    assert_eq!(value["parent_run_id"], "parent");
    assert_eq!(value["harness_version"], "h1");

    assert_kind(
        EventKind::IdeaCaptured { title: "t".into() },
        "idea_captured",
        &["title"],
    );
    assert_kind(
        EventKind::SpecApproved {
            spec_ref: "specs/x.md".into(),
            size: TaskSize::S,
        },
        "spec_approved",
        &["spec_ref", "size"],
    );
    assert_eq!(
        serde_json::to_value(sample(EventKind::SpecApproved {
            spec_ref: "specs/x.md".into(),
            size: TaskSize::M,
        }))
        .unwrap()["kind"]["size"],
        "m"
    );
    assert_eq!(
        serde_json::to_value(sample(EventKind::SpecApproved {
            spec_ref: "specs/x.md".into(),
            size: TaskSize::L,
        }))
        .unwrap()["kind"]["size"],
        "l"
    );
    assert_kind(EventKind::TaskReady, "task_ready", &[]);
    assert_kind(
        EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace: Workspace::Worktree { path: "/w".into() },
            branch: "jarvis/c1".into(),
        },
        "agent_started",
        &["family", "workspace", "branch"],
    );
    for (family, expected) in [
        (ModelFamily::Anthropic, json!("anthropic")),
        (ModelFamily::OpenAi, json!("open_ai")),
        (ModelFamily::Google, json!("google")),
        (ModelFamily::OpenWeights, json!("open_weights")),
        (
            ModelFamily::Other("custom".into()),
            json!({"other": "custom"}),
        ),
    ] {
        let started = sample(EventKind::AgentStarted {
            family,
            workspace: Workspace::Worktree { path: "/w".into() },
            branch: "jarvis/c1".into(),
        });
        assert_eq!(
            serde_json::to_value(started).unwrap()["kind"]["family"],
            expected
        );
    }
    for (workspace, expected) in [
        (
            Workspace::Worktree { path: "/w".into() },
            json!({"kind": "worktree", "path": "/w"}),
        ),
        (
            Workspace::Container { id: "c".into() },
            json!({"kind": "container", "id": "c"}),
        ),
        (
            Workspace::MicroVm { id: "vm".into() },
            json!({"kind": "micro_vm", "id": "vm"}),
        ),
        (
            Workspace::Remote { host: "h".into() },
            json!({"kind": "remote", "host": "h"}),
        ),
    ] {
        let started = sample(EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace,
            branch: "jarvis/c1".into(),
        });
        assert_eq!(
            serde_json::to_value(started).unwrap()["kind"]["workspace"],
            expected
        );
    }
    assert_kind(
        EventKind::AgentNeedsInput {
            reason: "password:".into(),
        },
        "agent_needs_input",
        &["reason"],
    );
    assert_kind(EventKind::AgentResumed, "agent_resumed", &[]);
    assert_kind(EventKind::AgentFinished, "agent_finished", &[]);
    assert_kind(
        EventKind::GateResult {
            gate: "test".into(),
            passed: true,
            evidence: "log".into(),
        },
        "gate_result",
        &["gate", "passed", "evidence"],
    );
    assert_kind(
        EventKind::ReviewVerdict {
            family: ModelFamily::OpenAi,
            passed: false,
            head_sha: "abc".into(),
        },
        "review_verdict",
        &["family", "passed", "head_sha"],
    );
    assert_kind(
        EventKind::QaResult {
            passed: true,
            evidence: "qa".into(),
        },
        "qa_result",
        &["passed", "evidence"],
    );
    assert_kind(
        EventKind::PrOpened {
            number: 7,
            url: "https://example.test/7".into(),
        },
        "pr_opened",
        &["number", "url"],
    );
    assert_kind(
        EventKind::CiResult { passed: true },
        "ci_result",
        &["passed"],
    );
    assert_kind(
        EventKind::MergeApproved { by: "tony".into() },
        "merge_approved",
        &["by"],
    );
    assert_kind(EventKind::Merged { sha: "f00".into() }, "merged", &["sha"]);
    assert_kind(
        EventKind::Deployed { env: "prod".into() },
        "deployed",
        &["env"],
    );
    assert_kind(
        EventKind::LessonCaptured {
            lesson_id: "L-1".into(),
        },
        "lesson_captured",
        &["lesson_id"],
    );
    assert_kind(
        EventKind::Blocked {
            reason: "ci".into(),
        },
        "blocked",
        &["reason"],
    );
    assert_kind(EventKind::Unblocked, "unblocked", &[]);
    assert_kind(
        EventKind::Dropped {
            reason: "no".into(),
        },
        "dropped",
        &["reason"],
    );

    // Unknown `type` values fail parsing with the line number (EVENT_CONTRACT.md rule 3).
    let unknown = r#"{"id":"e","seq":1,"ts_ms":1,"org_id":"o","project_id":"p","card_id":"c","kind":{"type":"not_a_real_event"}}"#;
    let err = parse_jsonl(unknown).unwrap_err();
    assert!(err.starts_with("line 1"), "{err}");
}

#[test]
fn ac_given_a_jsonl_file_with_one_malformed_line_on_line_2_when_parse_jsonl_runs_then_it_returns_an_error_starting_with_line_2(
) {
    let path: PathBuf = std::env::temp_dir().join(format!(
        "jarvis-us001-malformed-line-2-{}.jsonl",
        std::process::id()
    ));
    let contents = "\
{\"id\":\"e1\",\"seq\":1,\"ts_ms\":1,\"org_id\":\"o\",\"project_id\":\"p\",\"card_id\":\"c\",\"kind\":{\"type\":\"task_ready\"}}
{not json}
";
    std::fs::write(&path, contents).unwrap();
    let input = std::fs::read_to_string(&path).unwrap();
    let err = parse_jsonl(&input).unwrap_err();
    let _ = std::fs::remove_file(&path);
    assert!(err.starts_with("line 2"), "{err}");
}

#[test]
fn ac_a_json_schema_file_is_generated_to_schema_events_schema_json_from_the_rust_types_and_committed(
) {
    let generated = serde_json::to_string_pretty(&events_json_schema()).unwrap() + "\n";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../schema/events.schema.json");
    if std::env::var_os("JARVIS_WRITE_SCHEMA").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    assert_eq!(
        committed, generated,
        "schema/events.schema.json is not the schema generated from the Rust types"
    );

    let schema: Value = serde_json::from_str(&generated).unwrap();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["title"], "Envelope");
    for field in [
        "id",
        "seq",
        "ts_ms",
        "org_id",
        "project_id",
        "card_id",
        "kind",
    ] {
        assert!(
            schema["properties"].get(field).is_some(),
            "schema missing {field}"
        );
    }
    for type_name in [
        "idea_captured",
        "spec_approved",
        "task_ready",
        "agent_started",
        "agent_needs_input",
        "agent_resumed",
        "agent_finished",
        "gate_result",
        "review_verdict",
        "qa_result",
        "pr_opened",
        "ci_result",
        "merge_approved",
        "merged",
        "deployed",
        "lesson_captured",
        "blocked",
        "unblocked",
        "dropped",
    ] {
        assert!(
            generated.contains(type_name),
            "generated schema missing event type {type_name}"
        );
    }
}
