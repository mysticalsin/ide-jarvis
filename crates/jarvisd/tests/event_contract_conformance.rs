//! Conformance of `jarvisd` with `docs/pack/EVENT_CONTRACT.md`.
//!
//! Each test names a rule from that document and drives the real `jarvisd`
//! binary. The store is a temp SQLite file. A restart replays that file.
//! This file does not mark a story passed and does not record a review verdict.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_events::{
    AgentHandoff, Correlation, Envelope, EventKind, HunkAction, ModelFamily, TaskSize, Workspace,
};
use jarvis_store::EventStore;
use serde_json::{json, Value};

const CONTRACT: &str = include_str!("../../../docs/pack/EVENT_CONTRACT.md");
const SCHEMA: &str = include_str!("../../../schema/events.schema.json");
const ORG: &str = "amaris";
const PROJECT: &str = "jarvis";
const TOKEN: &str = "alpha";

/// Every `type` in the contract kinds table is in the committed schema, is
/// accepted by `POST /v1/events`, and is still the same envelope after restart.
#[test]
fn every_kind_listed_in_event_contract_md_is_accepted_stored_and_replayed_by_jarvisd() {
    let contract = contract_kind_names(CONTRACT);
    assert!(
        contract.contains("factory_observed") && contract.contains("idea_captured"),
        "kinds table did not parse: {contract:?}"
    );
    for name in &contract {
        assert!(
            SCHEMA.contains(&format!("\"const\": \"{name}\"")),
            "schema/events.schema.json has no const {name}"
        );
    }

    let events = catalog();
    let posted: BTreeSet<String> = events.iter().map(|event| kind_type(&event.kind)).collect();
    assert_eq!(
        posted, contract,
        "posted kinds drifted from EVENT_CONTRACT.md\nposted {posted:?}\ncontract {contract:?}"
    );

    let dir = TempDir::new("kinds");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    for event in &events {
        let (status, body) = daemon.post_event(event);
        assert_eq!(status, 201, "{}: {body}", event.id);
    }
    let (status, body) = daemon.post_event(&envelope(
        "factory-obs",
        3,
        EventKind::FactoryObserved {
            machine: "ROADMAP".into(),
            state: "not-a-state".into(),
        },
    ));
    assert_eq!(status, 409, "{body}");
    assert_eq!(json_body(&body)["rejection"], "IllegalTransition");
    assert_stored(dir.path(), &events);
    daemon.sigkill();
    drop(daemon);

    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    assert_stored(dir.path(), &events);
    let board = daemon.board(PROJECT);
    assert_eq!(card(&board, "all-kinds")["lane"], "learned");
    assert_eq!(card(&board, "all-kinds")["gate_failures"], 0);
    assert_eq!(card(&board, "all-kinds")["lessons"], json!(["L-contract"]));
    assert_eq!(card(&board, "drop-kind")["lane"], "dropped");
    assert_eq!(card(&board, "factory-obs")["lane"], "ideas");
    assert_eq!(card(&board, "factory-obs")["factory_machine"], "ROADMAP");
    assert_eq!(card(&board, "factory-obs")["factory_state"], "wanted");
    assert!(card(&board, "factory-obs")["ci_passed"].is_null());
    assert!(card(&board, "factory-obs")["merge_approved_by"].is_null());
    assert!(
        !board.to_string().contains("not-a-state"),
        "rejected factory state was stored: {board}"
    );
}

/// `id`, `seq`, `ts_ms`, `org_id`, `project_id`, `card_id`, and `kind` are required.
#[test]
fn envelope_id_seq_ts_ms_org_id_project_id_card_id_and_kind_are_required() {
    let dir = TempDir::new("required");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let full = json!({
        "id": "req-1",
        "seq": 1,
        "ts_ms": 0,
        "org_id": ORG,
        "project_id": PROJECT,
        "card_id": "req",
        "kind": {"type": "idea_captured", "title": "req"}
    });
    for key in [
        "id",
        "seq",
        "ts_ms",
        "org_id",
        "project_id",
        "card_id",
        "kind",
    ] {
        let mut body = full.clone();
        body.as_object_mut().expect("object").remove(key);
        let (status, raw) = daemon.post_raw(&body.to_string());
        assert_eq!(status, 400, "missing {key}: {raw}");
    }
    let mut negative = full.clone();
    negative["seq"] = json!(-1);
    let (status, raw) = daemon.post_raw(&negative.to_string());
    assert_eq!(status, 400, "negative seq: {raw}");
    let (status, raw) = daemon.post_raw("{");
    assert_eq!(status, 400, "malformed json: {raw}");
    assert!(
        read_ids(dir.path()).is_empty(),
        "a rejected envelope was stored"
    );
}

/// Optional correlation fields round-trip. Omitted fields stay absent.
#[test]
fn optional_correlation_fields_round_trip_through_jarvisd_and_omitted_fields_stay_absent() {
    let mut full = envelope("corr", 1, idea("corr"));
    full.corr.repo_id = Some("repo-1".into());
    full.corr.mission_id = Some("mission-1".into());
    full.corr.agent_id = Some("devon-2".into());
    full.corr.session_id = Some("session-1".into());
    full.corr.run_id = Some("run-1".into());
    full.corr.parent_run_id = Some("run-0".into());
    full.corr.harness_version = Some("h1".into());
    let bare = envelope("bare", 1, idea("bare"));

    let dir = TempDir::new("corr");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    for event in [&full, &bare] {
        let (status, body) = daemon.post_event(event);
        assert_eq!(status, 201, "{body}");
    }
    assert_eq!(read_card(dir.path(), "corr"), vec![full.clone()]);
    assert_eq!(read_card(dir.path(), "bare"), vec![bare]);
    let raw = raw_body(dir.path(), "bare-1");
    for field in [
        "repo_id",
        "mission_id",
        "agent_id",
        "session_id",
        "run_id",
        "parent_run_id",
        "harness_version",
    ] {
        assert!(!raw.contains(field), "omitted {field} was stored in {raw}");
    }
    let kept = raw_body(dir.path(), "corr-1");
    for field in [
        "repo-1",
        "mission-1",
        "devon-2",
        "session-1",
        "run-1",
        "run-0",
        "h1",
    ] {
        assert!(kept.contains(field), "{field} missing from {kept}");
    }
}

/// Unknown `type` values fail with the line number and are never skipped.
#[test]
fn unknown_type_fails_parsing_with_the_line_number_and_is_never_skipped() {
    let dir = TempDir::new("unknown");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();

    let (status, body) = daemon.import(
        PROJECT,
        "\n{\"id\":\"bad\",\"seq\":1,\"ts_ms\":0,\"org_id\":\"amaris\",\"project_id\":\"jarvis\",\"card_id\":\"ghost\",\"kind\":{\"type\":\"model_reasoning\",\"text\":\"secret-reasoning-line\"}}\n",
    );
    assert_eq!(status, 400, "{body}");
    assert!(
        json_body(&body)["error"]
            .as_str()
            .unwrap_or("")
            .starts_with("line 2"),
        "{body}"
    );
    assert!(read_ids(dir.path()).is_empty());
    assert!(!sqlite_text(dir.path()).contains("secret-reasoning-line"));

    let skipped = format!(
        "{}\n{}\n",
        event_line(&envelope("skip", 1, idea("should-not-land"))),
        "{\"id\":\"bad-2\",\"seq\":2,\"ts_ms\":2,\"org_id\":\"amaris\",\"project_id\":\"jarvis\",\"card_id\":\"skip\",\"kind\":{\"type\":\"not_a_kind\"}}"
    );
    let (status, body) = daemon.import(PROJECT, &skipped);
    assert_eq!(status, 400, "{body}");
    assert!(
        json_body(&body)["error"]
            .as_str()
            .unwrap_or("")
            .starts_with("line 2"),
        "{body}"
    );
    assert!(
        read_card(dir.path(), "skip").is_empty(),
        "the valid line before an unknown type was stored"
    );

    let (status, body) = daemon.post_raw(
        &json!({
            "id": "post-unknown",
            "seq": 1,
            "ts_ms": 0,
            "org_id": ORG,
            "project_id": PROJECT,
            "card_id": "post-unknown",
            "kind": {"type": "model_reasoning", "text": "secret-reasoning-post"}
        })
        .to_string(),
    );
    assert_eq!(status, 400, "{body}");
    assert!(!sqlite_text(dir.path()).contains("secret-reasoning-post"));
    assert!(read_ids(dir.path()).is_empty());
}

/// Events are never updated or deleted. A later write leaves the stored row as it was.
#[test]
fn events_are_never_updated_or_deleted() {
    let dir = TempDir::new("immutable");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let original = envelope("fixed", 1, idea("original-title"));
    let (status, body) = daemon.post_event(&original);
    assert_eq!(status, 201, "{body}");
    let stored = raw_body(dir.path(), "fixed-1");

    for (method, path) in [
        ("PUT", "/v1/events"),
        ("PATCH", "/v1/events"),
        ("DELETE", "/v1/events"),
        ("PUT", "/v1/events/fixed-1"),
        ("DELETE", "/v1/events/fixed-1"),
    ] {
        let (status, body) = daemon.request(method, path, Some(b"{\"title\":\"changed\"}"));
        assert!(
            status != 200 && status != 201,
            "{method} {path} changed the log ({status} {body})"
        );
        assert_eq!(raw_body(dir.path(), "fixed-1"), stored);
    }

    let mut changed = original.clone();
    changed.kind = idea("changed-title");
    let (status, body) = daemon.post_event(&changed);
    assert_eq!(status, 409, "{body}");
    assert_eq!(raw_body(dir.path(), "fixed-1"), stored);

    let mut same_id = envelope("fixed", 2, spec("fixed", TaskSize::S, vec![]));
    same_id.id = "fixed-1".into();
    let (status, body) = daemon.post_event(&same_id);
    assert!(
        status != 200 && status != 201,
        "reused id was accepted: {status} {body}"
    );
    assert_eq!(read_card(dir.path(), "fixed"), vec![original.clone()]);

    let replacement = envelope("fixed", 1, idea("imported-title"));
    let (status, body) = daemon.import(PROJECT, &event_line(&replacement));
    assert_eq!(status, 409, "{body}");
    assert_eq!(raw_body(dir.path(), "fixed-1"), stored);

    daemon.sigkill();
    drop(daemon);
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    assert_eq!(read_card(dir.path(), "fixed"), vec![original]);
    assert_eq!(
        card(&daemon.board(PROJECT), "fixed")["title"],
        "original-title"
    );
    assert_eq!(card(&daemon.board(PROJECT), "fixed")["lane"], "ideas");
}

/// Model reasoning is not stored. The decision recorded on the event is.
#[test]
fn model_reasoning_is_never_stored() {
    let dir = TempDir::new("reasoning");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let secret = "chain-of-thought-SECRET-7f3a";
    let (status, body) = daemon.post_raw(
        &json!({
            "id": "reason-1",
            "seq": 1,
            "ts_ms": 1,
            "org_id": ORG,
            "project_id": PROJECT,
            "card_id": "reason",
            "reasoning": secret,
            "thinking": secret,
            "chain_of_thought": secret,
            "kind": {
                "type": "idea_captured",
                "title": "visible-decision",
                "thinking": secret,
                "reasoning": secret
            }
        })
        .to_string(),
    );
    assert_eq!(status, 201, "{body}");
    let stored = read_card(dir.path(), "reason");
    assert_eq!(stored.len(), 1);
    match &stored[0].kind {
        EventKind::IdeaCaptured { title } => assert_eq!(title, "visible-decision"),
        other => panic!("expected idea_captured, got {other:?}"),
    }
    let raw = raw_body(dir.path(), "reason-1");
    assert!(!raw.contains(secret), "reasoning was stored: {raw}");
    assert!(!raw.contains("chain_of_thought"), "{raw}");
    assert!(raw.contains("visible-decision"), "{raw}");
    assert!(!sqlite_text(dir.path()).contains(secret));
}

/// The example in EVENT_CONTRACT.md is accepted and stored unchanged.
#[test]
fn the_event_contract_example_is_accepted_and_stored_by_jarvisd() {
    let example = contract_example(CONTRACT);
    let parsed: Envelope = serde_json::from_str(&example).expect("contract example parses");
    assert!(matches!(parsed.kind, EventKind::AgentNeedsInput { .. }));
    assert_eq!(parsed.corr.card_id, "pty-pool");
    assert_eq!(parsed.seq, 57);

    let setup = vec![
        envelope("pty-pool", 1, idea("pty-pool")),
        envelope("pty-pool", 2, spec("pty-pool", TaskSize::S, vec![])),
        envelope("pty-pool", 3, EventKind::TaskReady),
        envelope(
            "pty-pool",
            4,
            started(
                ModelFamily::Anthropic,
                "jarvis/pty-pool",
                Workspace::Worktree {
                    path: "/wt/pty-pool".into(),
                },
            ),
        ),
    ];
    let dir = TempDir::new("example");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    for event in &setup {
        let (status, body) = daemon.post_event(event);
        assert_eq!(status, 201, "{body}");
    }
    let (status, body) = daemon.post_raw(&example);
    assert_eq!(status, 201, "{body}");
    let stored = read_card(dir.path(), "pty-pool");
    assert_eq!(stored.last().expect("example"), &parsed);
    daemon.sigkill();
    drop(daemon);

    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let stored = read_card(dir.path(), "pty-pool");
    assert_eq!(stored.last().expect("example"), &parsed);
    assert_eq!(
        card(&daemon.board(PROJECT), "pty-pool")["lane"],
        "needs_you"
    );
    assert_eq!(
        card(&daemon.board(PROJECT), "pty-pool")["needs_input"],
        "permission: run docker compose up"
    );
}

/// `spec_approved` size is `s`, `m`, or `l`. Omitted `touched_paths` are empty.
#[test]
fn spec_approved_size_is_s_m_or_l_and_omitted_touched_paths_are_empty() {
    let mut events = Vec::new();
    for (card, size, paths) in [
        (
            "size-s",
            TaskSize::S,
            vec!["crates/jarvisd/src/events.rs".to_owned()],
        ),
        ("size-m", TaskSize::M, vec![]),
        (
            "size-l",
            TaskSize::L,
            vec!["apps/web/src/App.tsx".to_owned()],
        ),
    ] {
        events.push(envelope(card, 1, idea(card)));
        events.push(envelope(card, 2, spec(card, size, paths)));
    }
    let dir = TempDir::new("sizes");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    for event in &events {
        let (status, body) = daemon.post_event(event);
        assert_eq!(status, 201, "{body}");
    }
    let omitted = raw_body(dir.path(), "size-m-2");
    assert!(!omitted.contains("touched_paths"), "{omitted}");
    let read = read_card(dir.path(), "size-m");
    match &read[1].kind {
        EventKind::SpecApproved {
            size,
            touched_paths,
            ..
        } => {
            assert_eq!(*size, TaskSize::M);
            assert!(touched_paths.is_empty());
        }
        other => panic!("expected spec_approved, got {other:?}"),
    }
    match &read_card(dir.path(), "size-s")[1].kind {
        EventKind::SpecApproved {
            size,
            touched_paths,
            ..
        } => {
            assert_eq!(*size, TaskSize::S);
            assert_eq!(
                touched_paths,
                &vec!["crates/jarvisd/src/events.rs".to_owned()]
            );
        }
        other => panic!("expected spec_approved, got {other:?}"),
    }
    match &read_card(dir.path(), "size-l")[1].kind {
        EventKind::SpecApproved { size, .. } => assert_eq!(*size, TaskSize::L),
        other => panic!("expected spec_approved, got {other:?}"),
    }

    let mut value =
        serde_json::to_value(envelope("size-s", 3, spec("size-s", TaskSize::S, vec![])))
            .expect("spec json");
    value["id"] = json!("size-xl");
    value["kind"]["size"] = json!("xl");
    let (status, body) = daemon.post_raw(&value.to_string());
    assert_eq!(status, 400, "{body}");
    assert_eq!(read_card(dir.path(), "size-s").len(), 2);
    assert!(!sqlite_text(dir.path()).contains("size-xl"));
}

/// Omitted `advisory` means false and is not written into the stored event.
#[test]
fn gate_result_advisory_defaults_to_false_when_omitted() {
    let events = vec![
        envelope("gate", 1, idea("gate")),
        envelope("gate", 2, spec("gate", TaskSize::S, vec![])),
        envelope("gate", 3, EventKind::TaskReady),
        envelope(
            "gate",
            4,
            started(
                ModelFamily::Google,
                "jarvis/gate",
                Workspace::Worktree {
                    path: "/wt/gate".into(),
                },
            ),
        ),
        envelope("gate", 5, gate("fmt", true, false)),
        envelope("gate", 6, gate("clippy", false, true)),
    ];
    let dir = TempDir::new("advisory");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    for event in &events {
        let (status, body) = daemon.post_event(event);
        assert_eq!(status, 201, "{body}");
    }
    let passed = raw_body(dir.path(), "gate-5");
    assert!(
        !passed.contains("advisory"),
        "default advisory was stored: {passed}"
    );
    match &read_card(dir.path(), "gate")[4].kind {
        EventKind::GateResult {
            advisory, passed, ..
        } => {
            assert!(!*advisory);
            assert!(*passed);
        }
        other => panic!("expected gate_result, got {other:?}"),
    }
    assert!(raw_body(dir.path(), "gate-6").contains("\"advisory\":true"));
    daemon.sigkill();
    drop(daemon);
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let board = daemon.board(PROJECT);
    assert_eq!(card(&board, "gate")["lane"], "working");
    assert_eq!(card(&board, "gate")["gate_failures"], 0);
}

/// `agent_started` accepts worktree, container, micro_vm, and remote.
#[test]
fn agent_started_accepts_worktree_container_micro_vm_and_remote() {
    let cases = [
        (
            "ws-tree",
            ModelFamily::Anthropic,
            Workspace::Worktree {
                path: "/wt/ws-tree".into(),
            },
        ),
        (
            "ws-box",
            ModelFamily::OpenAi,
            Workspace::Container { id: "box".into() },
        ),
        (
            "ws-vm",
            ModelFamily::Google,
            Workspace::MicroVm { id: "vm".into() },
        ),
        (
            "ws-remote",
            ModelFamily::OpenWeights,
            Workspace::Remote {
                host: "build".into(),
            },
        ),
        (
            "ws-other",
            ModelFamily::Other("local".into()),
            Workspace::Worktree {
                path: "/wt/ws-other".into(),
            },
        ),
    ];
    let mut events = Vec::new();
    for (card, family, workspace) in cases {
        events.push(envelope(card, 1, idea(card)));
        events.push(envelope(card, 2, spec(card, TaskSize::S, vec![])));
        events.push(envelope(card, 3, EventKind::TaskReady));
        events.push(envelope(
            card,
            4,
            started(family, &format!("jarvis/{card}"), workspace),
        ));
    }
    let dir = TempDir::new("workspace");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    for event in &events {
        let (status, body) = daemon.post_event(event);
        assert_eq!(status, 201, "{body}");
    }
    assert_stored(dir.path(), &events);
    let remote = raw_body(dir.path(), "ws-remote-4");
    assert!(remote.contains("\"kind\":\"remote\""), "{remote}");
    assert!(remote.contains("\"host\":\"build\""), "{remote}");
    let other = raw_body(dir.path(), "ws-other-4");
    assert!(other.contains("\"other\":\"local\""), "{other}");
}

/// Adapters do not write the event log. `jarvisd` maps their output onto events.
#[test]
fn adapters_never_write_events_jarvisd_maps_adapter_output() {
    for name in ["jarvis-agents", "jarvis-pty", "jarvis-workspace"] {
        assert_adapter_does_not_write(name);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sidecar = fs::read_to_string(root.join("src/sidecar.rs")).expect("sidecar");
    assert!(sidecar.contains("BridgeEvent"));
    assert!(sidecar.contains("append_assigned"));
    assert!(sidecar.contains("fn envelope_from"));
    let agents = fs::read_to_string(root.join("../jarvis-agents/src/map.rs")).expect("map");
    assert!(agents.contains("BridgeEvent"));
    assert!(!agents.contains("EventStore"));
}

fn catalog() -> Vec<Envelope> {
    let mut events = Vec::new();
    let mut first = envelope("all-kinds", 1, idea("all-kinds"));
    first.corr.repo_id = Some("repo-1".into());
    first.corr.mission_id = Some("mission-1".into());
    first.corr.agent_id = Some("devon".into());
    first.corr.session_id = Some("session-1".into());
    first.corr.run_id = Some("run-1".into());
    first.corr.parent_run_id = Some("run-0".into());
    first.corr.harness_version = Some("h1".into());
    events.push(first);
    events.push(envelope(
        "all-kinds",
        2,
        spec(
            "all-kinds",
            TaskSize::S,
            vec!["crates/jarvisd/src/events.rs".into()],
        ),
    ));
    events.push(envelope(
        "all-kinds",
        3,
        EventKind::Blocked {
            reason: "waiting on design".into(),
        },
    ));
    events.push(envelope("all-kinds", 4, EventKind::Unblocked));
    events.push(envelope("all-kinds", 5, EventKind::TaskReady));
    events.push(envelope(
        "all-kinds",
        6,
        started(
            ModelFamily::Anthropic,
            "jarvis/all-kinds",
            Workspace::Worktree {
                path: "/wt/all-kinds".into(),
            },
        ),
    ));
    events.push(envelope("all-kinds", 7, gate("fmt", true, false)));
    events.push(envelope("all-kinds", 8, gate("clippy", false, true)));
    events.push(envelope(
        "all-kinds",
        9,
        EventKind::PrOpened {
            number: 7,
            url: "https://example.test/all-kinds".into(),
        },
    ));
    events.push(envelope(
        "all-kinds",
        10,
        EventKind::CiResult { passed: true },
    ));
    events.push(envelope(
        "all-kinds",
        11,
        EventKind::AgentNeedsInput {
            reason: "permission: run cargo test".into(),
        },
    ));
    events.push(envelope("all-kinds", 12, EventKind::AgentResumed));
    events.push(envelope("all-kinds", 13, EventKind::AgentFinished));
    events.push(envelope(
        "all-kinds",
        14,
        EventKind::ReviewVerdict {
            family: ModelFamily::OpenAi,
            passed: true,
            head_sha: "abc".into(),
        },
    ));
    events.push(envelope(
        "all-kinds",
        15,
        EventKind::QaResult {
            passed: true,
            evidence: "qa/all-kinds".into(),
        },
    ));
    events.push(envelope(
        "all-kinds",
        16,
        EventKind::CiResult { passed: true },
    ));
    events.push(envelope(
        "all-kinds",
        17,
        EventKind::MergeApproved { by: "tony".into() },
    ));
    events.push(envelope(
        "all-kinds",
        18,
        EventKind::Merged { sha: "f00".into() },
    ));
    events.push(envelope(
        "all-kinds",
        19,
        EventKind::Deployed { env: "prod".into() },
    ));
    events.push(envelope(
        "all-kinds",
        20,
        EventKind::LessonCaptured {
            lesson_id: "L-contract".into(),
        },
    ));

    events.push(envelope("drop-kind", 1, idea("drop-kind")));
    events.push(envelope(
        "drop-kind",
        2,
        EventKind::Dropped {
            reason: "not now".into(),
        },
    ));

    events.push(envelope("factory-obs", 1, idea("factory-obs")));
    events.push(envelope(
        "factory-obs",
        2,
        EventKind::FactoryObserved {
            machine: "ROADMAP".into(),
            state: "wanted".into(),
        },
    ));
    events.push(envelope("hunk-note", 1, idea("hunk-note")));
    events.push(envelope(
        "hunk-note",
        2,
        EventKind::HunkDecision {
            path: "crates/jarvisd/src/events.rs".into(),
            hunk_id: "h1".into(),
            action: HunkAction::Comment,
            comment: Some("stored".into()),
            agent_handoff: Some(AgentHandoff::Mock),
        },
    ));
    for (card, after_qa) in [
        (
            "qa-pass",
            EventKind::QaPassed {
                run_id: "run-pass".into(),
                evidence: "qa/pass.log".into(),
            },
        ),
        (
            "qa-return",
            EventKind::QaReturnToBuild {
                run_id: "run-return".into(),
                evidence: "qa/return.log".into(),
                reason: "fails the route".into(),
            },
        ),
    ] {
        events.push(envelope(card, 1, idea(card)));
        events.push(envelope(card, 2, spec(card, TaskSize::S, vec![])));
        events.push(envelope(card, 3, EventKind::TaskReady));
        events.push(envelope(
            card,
            4,
            started(
                ModelFamily::Anthropic,
                &format!("jarvis/{card}"),
                Workspace::Worktree {
                    path: format!("/wt/{card}"),
                },
            ),
        ));
        events.push(envelope(card, 5, EventKind::AgentFinished));
        events.push(envelope(
            card,
            6,
            EventKind::ReviewVerdict {
                family: ModelFamily::OpenAi,
                passed: true,
                head_sha: "abc".into(),
            },
        ));
        events.push(envelope(
            card,
            7,
            EventKind::QaStarted {
                run_id: format!("run-{card}"),
            },
        ));
        events.push(envelope(card, 8, after_qa));
    }

    for (card, size) in [("size-m", TaskSize::M), ("size-l", TaskSize::L)] {
        events.push(envelope(card, 1, idea(card)));
        events.push(envelope(card, 2, spec(card, size, vec![])));
    }

    let workspaces = [
        (
            "ws-box",
            ModelFamily::OpenAi,
            Workspace::Container { id: "box".into() },
        ),
        (
            "ws-vm",
            ModelFamily::Google,
            Workspace::MicroVm { id: "vm".into() },
        ),
        (
            "ws-remote",
            ModelFamily::OpenWeights,
            Workspace::Remote {
                host: "build".into(),
            },
        ),
        (
            "ws-other",
            ModelFamily::Other("local".into()),
            Workspace::Worktree {
                path: "/wt/ws-other".into(),
            },
        ),
    ];
    for (card, family, workspace) in workspaces {
        events.push(envelope(card, 1, idea(card)));
        events.push(envelope(card, 2, spec(card, TaskSize::S, vec![])));
        events.push(envelope(card, 3, EventKind::TaskReady));
        events.push(envelope(
            card,
            4,
            started(family, &format!("jarvis/{card}"), workspace),
        ));
    }
    events
}

fn contract_kind_names(markdown: &str) -> BTreeSet<String> {
    let kinds = markdown
        .split("## Kinds")
        .nth(1)
        .expect("## Kinds")
        .split("## Example")
        .next()
        .expect("## Example");
    let mut names = BTreeSet::new();
    for line in kinds.lines() {
        let Some(rest) = line.strip_prefix("| `") else {
            continue;
        };
        let cell = rest.split('|').next().unwrap_or("");
        if cell.starts_with("type`") {
            continue;
        }
        for token in cell.split('`') {
            let token = token.trim().trim_matches('/').trim();
            if token.is_empty() || token == "type" {
                continue;
            }
            if token.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                names.insert(token.to_owned());
            }
        }
    }
    names
}

fn contract_example(markdown: &str) -> String {
    let section = markdown.split("## Example").nth(1).expect("## Example");
    let start = section.find("```json").expect("json fence");
    let rest = section[start + "```json".len()..].trim_start_matches(['\n', '\r']);
    let end = rest.find("```").expect("end fence");
    rest[..end].trim().to_owned()
}

fn kind_type(kind: &EventKind) -> String {
    serde_json::to_value(kind)
        .expect("kind json")
        .get("type")
        .and_then(Value::as_str)
        .expect("type")
        .to_owned()
}

fn envelope(card: &str, seq: u64, kind: EventKind) -> Envelope {
    Envelope {
        id: format!("{card}-{seq}"),
        seq,
        ts_ms: i64::try_from(seq).expect("seq") * 1000,
        corr: Correlation {
            org_id: ORG.into(),
            project_id: PROJECT.into(),
            card_id: card.into(),
            ..Correlation::default()
        },
        kind,
    }
}

fn idea(title: &str) -> EventKind {
    EventKind::IdeaCaptured {
        title: title.into(),
    }
}

fn spec(card: &str, size: TaskSize, touched_paths: Vec<String>) -> EventKind {
    EventKind::SpecApproved {
        spec_ref: format!("openspec/{card}"),
        size,
        touched_paths,
    }
}

fn started(family: ModelFamily, branch: &str, workspace: Workspace) -> EventKind {
    EventKind::AgentStarted {
        family,
        workspace,
        branch: branch.into(),
    }
}

fn gate(name: &str, passed: bool, advisory: bool) -> EventKind {
    EventKind::GateResult {
        gate: name.into(),
        passed,
        evidence: format!("runs/{name}"),
        advisory,
    }
}

fn event_line(event: &Envelope) -> String {
    serde_json::to_string(event).expect("event json")
}

fn assert_stored(dir: &Path, events: &[Envelope]) {
    let mut by_card: BTreeMap<String, Vec<&Envelope>> = BTreeMap::new();
    for event in events {
        by_card
            .entry(event.corr.card_id.clone())
            .or_default()
            .push(event);
    }
    let store = open_store(dir);
    let ids = store.card_ids().expect("card ids");
    let expected: Vec<String> = by_card.keys().cloned().collect();
    assert_eq!(ids, expected);
    for (card, expected) in by_card {
        let got = store.read(&card).expect("read card");
        assert_eq!(got.len(), expected.len(), "{card}");
        for (got, expected) in got.iter().zip(expected) {
            assert_eq!(got, expected, "{}", expected.id);
        }
    }
}

fn read_card(dir: &Path, card: &str) -> Vec<Envelope> {
    let path = dir.join("events.sqlite");
    if !path.exists() {
        return Vec::new();
    }
    open_store(dir).read(card).expect("read card")
}

fn read_ids(dir: &Path) -> Vec<String> {
    let path = dir.join("events.sqlite");
    if !path.exists() {
        return Vec::new();
    }
    open_store(dir).card_ids().expect("card ids")
}

fn open_store(dir: &Path) -> EventStore {
    EventStore::open(dir.join("events.sqlite")).expect("open event log")
}

fn raw_body(dir: &Path, id: &str) -> String {
    let conn = rusqlite::Connection::open(dir.join("events.sqlite")).expect("open sqlite");
    conn.busy_timeout(Duration::from_secs(5)).expect("busy");
    conn.query_row("SELECT body FROM events WHERE id = ?1", [id], |row| {
        row.get(0)
    })
    .unwrap_or_else(|err| panic!("body {id}: {err}"))
}

fn sqlite_text(dir: &Path) -> String {
    let path = dir.join("events.sqlite");
    if !path.exists() {
        return String::new();
    }
    let conn = rusqlite::Connection::open(&path).expect("open sqlite");
    conn.busy_timeout(Duration::from_secs(5)).expect("busy");
    let mut stmt = conn.prepare("SELECT body FROM events").expect("prepare");
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query");
    rows.map(|row| row.expect("body"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_adapter_does_not_write(name: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name);
    let manifest = fs::read_to_string(root.join("Cargo.toml")).expect("manifest");
    assert!(
        !manifest.contains("jarvis-store"),
        "{name} depends on the event store"
    );
    let mut pending = vec![root];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())) {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if path.extension().is_some_and(|ext| ext == "rs") {
                let text = fs::read_to_string(&path).expect("read source");
                for needle in [
                    "EventStore",
                    "events.sqlite",
                    "INSERT INTO events",
                    "jarvis_store",
                ] {
                    assert!(
                        !text.contains(needle),
                        "{} contains {needle}",
                        path.display()
                    );
                }
            }
        }
    }
}

fn card<'a>(board: &'a Value, id: &str) -> &'a Value {
    board["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .find_map(|lane| {
            lane["cards"]
                .as_array()
                .expect("cards")
                .iter()
                .find(|card| card["id"] == id)
        })
        .unwrap_or_else(|| panic!("{id} missing from {board}"))
}

fn json_body(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|err| panic!("json ({err}): {body}"))
}

struct Daemon {
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data_dir: &Path) -> Self {
        let mut last = String::new();
        for attempt in 1..=8 {
            let port = free_port();
            let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
                .args(["--port", &port.to_string(), "--data-dir"])
                .arg(data_dir)
                .env("JARVIS_DATA_DIR", data_dir)
                .env("JARVIS_ORG_TOKENS", format!("{TOKEN}={ORG}"))
                .current_dir(data_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn jarvisd");
            let stdout = pipe_to_string(child.stdout.take().expect("stdout"));
            let stderr = pipe_to_string(child.stderr.take().expect("stderr"));
            let mut daemon = Self {
                port,
                child: Some(child),
                stdout: Some(stdout),
                stderr: Some(stderr),
            };
            match daemon.wait_ready() {
                Ok(()) => return daemon,
                Err(detail) if detail.contains("in use") && attempt < 8 => last = detail,
                Err(detail) => panic!("{detail}"),
            }
        }
        panic!("jarvisd could not bind a free port after 8 attempts\n{last}");
    }

    fn wait_ready(&mut self) -> Result<(), String> {
        let start = Instant::now();
        let mut last = String::from("not tried");
        while start.elapsed() < Duration::from_secs(5) {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                return Err(format!(
                    "jarvisd exited before health\nstdout:\n{stdout}\nstderr:\n{stderr}"
                ));
            }
            match exchange(self.port, "GET", "/v1/health", None, "") {
                Ok((200, _)) => {
                    if self.try_wait().is_some() {
                        let (stdout, stderr) = self.output();
                        return Err(format!(
                            "jarvisd exited right after health\nstdout:\n{stdout}\nstderr:\n{stderr}"
                        ));
                    }
                    return Ok(());
                }
                Ok((status, body)) => last = format!("{status} {body}"),
                Err(err) => last = err,
            }
            thread::sleep(Duration::from_millis(20));
        }
        let (stdout, stderr) = self.output();
        Err(format!(
            "GET /v1/health failed ({last})\nstdout:\n{stdout}\nstderr:\n{stderr}"
        ))
    }

    fn ready(&mut self) {
        if let Err(detail) = self.wait_ready() {
            panic!("{detail}");
        }
    }

    fn post_event(&mut self, event: &Envelope) -> (u16, String) {
        self.post_raw(&event_line(event))
    }

    fn post_raw(&mut self, body: &str) -> (u16, String) {
        self.request("POST", "/v1/events", Some(body.as_bytes()))
    }

    fn import(&mut self, project: &str, body: &str) -> (u16, String) {
        let path = format!("/v1/projects/{project}/import");
        self.request("POST", &path, Some(body.as_bytes()))
    }

    fn board(&mut self, project: &str) -> Value {
        let path = format!("/v1/projects/{project}/board");
        let (status, raw) = self.request("GET", &path, None);
        assert_eq!(status, 200, "{raw}");
        json_body(&raw)
    }

    fn request(&mut self, method: &str, path: &str, body: Option<&[u8]>) -> (u16, String) {
        let mut extra = String::new();
        if method == "POST" && path == "/v1/events" {
            extra.push_str("Content-Type: application/json\r\n");
            extra.push_str(&format!("Authorization: Bearer {TOKEN}\r\n"));
        } else if method == "POST" && path.contains("/import") {
            extra.push_str("Content-Type: application/x-ndjson\r\n");
        }
        match exchange(self.port, method, path, body, &extra) {
            Ok(response) => response,
            Err(err) => {
                let (stdout, stderr) = self.output();
                panic!("{method} {path} failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
        }
    }

    fn sigkill(&mut self) {
        let child = self.child.as_mut().expect("child");
        let pid = child.id();
        let status = Command::new("/bin/kill")
            .args(["-9", &pid.to_string()])
            .status()
            .expect("run /bin/kill -9");
        assert!(status.success(), "/bin/kill -9 failed: {status}");
        let exit = child.wait().expect("wait after SIGKILL");
        assert_eq!(exit.signal(), Some(9), "child was not SIGKILL: {exit}");
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let stdout = self
            .stdout
            .take()
            .map(|handle| handle.join().unwrap_or_default())
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|handle| handle.join().unwrap_or_default())
            .unwrap_or_default();
        (stdout, stderr)
    }

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child
            .as_mut()
            .expect("child")
            .try_wait()
            .expect("try_wait")
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Ok(Some(_)) => {}
                Err(_) => {}
            }
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn exchange(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    extra_headers: &str,
) -> Result<(u16, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|err| err.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|err| err.to_string())?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n{extra_headers}"
    );
    if let Some(body) = body {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    if let Some(body) = body {
        stream.write_all(body).map_err(|err| err.to_string())?;
    }
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if raw.is_empty() {
                    return Err(err.to_string());
                }
                break;
            }
            Err(err) => return Err(err.to_string()),
        }
        if response_complete(&raw) {
            break;
        }
    }
    parse_http(&raw)
}

fn response_complete(raw: &[u8]) -> bool {
    let Some(header_end) = find_subsequence(raw, b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let Some(len) = content_length(&head) else {
        return false;
    };
    raw.len() >= header_end + 4 + len
}

fn parse_http(raw: &[u8]) -> Result<(u16, String), String> {
    let text = String::from_utf8(raw.to_vec()).map_err(|err| err.to_string())?;
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("incomplete HTTP response: {text:?}"))?;
    let status_line = head.lines().next().ok_or("missing status line")?;
    let code = status_line
        .split_whitespace()
        .nth(1)
        .ok_or("missing status code")?
        .parse::<u16>()
        .map_err(|err| err.to_string())?;
    let body = if let Some(len) = content_length(head) {
        let bytes = rest.as_bytes();
        if bytes.len() < len {
            return Err(format!("short body: have {} want {len}", bytes.len()));
        }
        String::from_utf8(bytes[..len].to_vec()).map_err(|err| err.to_string())?
    } else {
        rest.to_owned()
    };
    Ok((code, body))
}

fn content_length(head: &str) -> Option<usize> {
    head.lines().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}

fn free_port() -> u16 {
    static USED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<u16>>> =
        std::sync::OnceLock::new();
    let used = USED.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
    loop {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
        let port = listener.local_addr().expect("ephemeral addr").port();
        drop(listener);
        if used
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .insert(port)
        {
            return port;
        }
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-conform-{label}-{}-{n}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap_or_else(|err| panic!("create {}: {err}", path.display()));
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
