//! Acceptance tests for event-log projection replay through `jarvisctl`.
//!
//! Each test names one rule from `docs/pack/EVENT_CONTRACT.md` or the scaffold
//! transcript. The binary under test is the real `jarvisctl`.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_board::{Board, Lane, Rejection};
use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};
use jarvis_store::EventStore;
use jarvisctl::{load_events, project_events, render_board, render_json, ReplayError, RunError};

const SCAFFOLD_BOARD: &str = include_str!("fixtures/scaffold-board.txt");

fn bin(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jarvisctl"))
        .args(args)
        .output()
        .expect("spawn jarvisctl")
}

fn sample_log() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/events.jsonl")
}

fn temp_dir(label: &str) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "jarvisctl-{label}-{}-{}-{}",
        std::process::id(),
        nanos,
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn envelope(id: &str, card: &str, project: &str, seq: u64, ts: i64, kind: EventKind) -> Envelope {
    Envelope {
        id: id.into(),
        seq,
        ts_ms: ts,
        corr: Correlation {
            org_id: "amaris".into(),
            project_id: project.into(),
            card_id: card.into(),
            agent_id: Some("devon".into()),
            ..Correlation::default()
        },
        kind,
    }
}

fn idea(id: &str, card: &str, seq: u64, ts: i64) -> Envelope {
    envelope(
        id,
        card,
        "jarvis",
        seq,
        ts,
        EventKind::IdeaCaptured { title: card.into() },
    )
}

fn spec(id: &str, card: &str, seq: u64, ts: i64) -> Envelope {
    envelope(
        id,
        card,
        "jarvis",
        seq,
        ts,
        EventKind::SpecApproved {
            spec_ref: format!("openspec/changes/{card}"),
            size: TaskSize::S,
            touched_paths: vec![],
        },
    )
}

fn lane_ids(doc: &jarvisctl::ReplayDocument, lane: Lane) -> Vec<String> {
    doc.projects[0]
        .lanes
        .iter()
        .find(|item| item.lane == lane)
        .expect("lane")
        .cards
        .iter()
        .map(|card| card.id.clone())
        .collect()
}

/// Given a JSONL log whose file order is not seq order, When jarvisctl replays it,
/// Then events apply in card id then seq order.
#[test]
fn given_a_jsonl_log_when_jarvisctl_replays_it_then_events_apply_in_card_id_then_seq_order_not_file_order(
) {
    let spec_first = spec("file-spec", "file-order", 2, 2);
    let idea_second = idea("file-idea", "file-order", 1, 1);
    let events = vec![spec_first, idea_second];

    let mut file_order = Board::default();
    file_order.apply_all(&events);
    assert_eq!(file_order.cards["file-order"].lane, Lane::Ideas);
    assert!(file_order
        .rejected
        .iter()
        .any(|(_, reason)| *reason == Rejection::UnknownCard));

    let doc = project_events(&events, 10, None).expect("replay");
    assert_eq!(doc.order, "card_id_then_seq");
    assert_eq!(doc.source, "event_log");
    assert!(
        doc.projects[0].rejected.is_empty(),
        "{:?}",
        doc.projects[0].rejected
    );
    assert_eq!(lane_ids(&doc, Lane::Specced), vec!["file-order".to_owned()]);
    assert!(lane_ids(&doc, Lane::Ideas).is_empty());
}

/// Given an event whose seq is lower than idea_captured, When replayed,
/// Then it is UnknownCard and is not applied again after the idea.
#[test]
fn given_an_event_whose_seq_is_before_idea_captured_when_replayed_then_it_is_unknown_card_and_is_not_applied_again(
) {
    let idea = idea("late-idea", "before-idea", 5, 5);
    let early = envelope(
        "early-ready",
        "before-idea",
        "jarvis",
        1,
        1,
        EventKind::TaskReady,
    );
    let events = vec![idea, early];

    let mut file_order = Board::default();
    file_order.apply_all(&events);
    assert!(file_order
        .rejected
        .iter()
        .any(|(_, reason)| matches!(reason, Rejection::OutOfOrder { .. })));

    let doc = project_events(&events, 10, None).expect("replay");
    assert_eq!(doc.projects[0].rejected.len(), 1);
    assert_eq!(doc.projects[0].rejected[0].event_id, "early-ready");
    assert_eq!(doc.projects[0].rejected[0].reason, Rejection::UnknownCard);
    assert_eq!(lane_ids(&doc, Lane::Ideas), vec!["before-idea".to_owned()]);
    assert_eq!(
        doc.projects[0]
            .lanes
            .iter()
            .flat_map(|lane| &lane.cards)
            .count(),
        1
    );
    let card = &doc.projects[0]
        .lanes
        .iter()
        .find(|lane| lane.lane == Lane::Ideas)
        .unwrap()
        .cards[0];
    assert_eq!(card.title, "before-idea");
    assert!(card.size.is_none());
}

/// Given the same log, When it is replayed twice, Then the projection JSON is byte-identical.
#[test]
fn given_the_same_log_when_replayed_twice_then_the_projection_json_is_byte_identical() {
    let raw = fs::read_to_string(sample_log()).expect("sample");
    let events = jarvis_events::parse_jsonl(&raw).expect("parse");
    let first = render_json(&project_events(&events, 63_600_000, None).unwrap());
    let second = render_json(&project_events(&events, 63_600_000, None).unwrap());
    assert_eq!(first, second);
    assert!(first.contains("\"source\": \"event_log\""));
    assert!(first.contains("\"order\": \"card_id_then_seq\""));
    assert!(!first.contains("MOCK"));
    assert!(!first.contains("T3"));

    let path = sample_log();
    let path = path.to_str().expect("utf8 path");
    let left = bin(&["replay", path, "--now", "63600000"]);
    let right = bin(&["replay", path, "--now", "63600000"]);
    assert!(
        left.status.success(),
        "{}",
        String::from_utf8_lossy(&left.stderr)
    );
    assert_eq!(left.stdout, right.stdout);
    // The tip `replay` command prints the event trace. The JSON document is
    // the library projection checked above, not that trace.
}

/// Given the same events in JSONL and sqlite, When replayed, Then the projections match
/// and the sqlite file gains no rows.
#[test]
fn given_the_same_events_in_jsonl_and_sqlite_when_replayed_then_the_projections_match_and_the_store_is_not_written(
) {
    let spec_event = spec("s", "shuffled", 2, 2);
    let idea_event = idea("i", "shuffled", 1, 1);
    let events = vec![spec_event, idea_event];
    let dir = temp_dir("sqlite");
    let db = dir.join("events.sqlite");
    let jsonl = dir.join("events.jsonl");
    EventStore::open(&db)
        .expect("open")
        .append_all(&events)
        .expect("append");
    let lines = events
        .iter()
        .map(|event| serde_json::to_string(event).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&jsonl, format!("{lines}\n")).unwrap();

    let before = EventStore::open(&db).unwrap().read("shuffled").unwrap();
    let from_db = load_events(&db).expect("load sqlite");
    let after = EventStore::open(&db).unwrap().read("shuffled").unwrap();
    assert_eq!(before, after, "replay inserted a row");

    let json_db = render_json(&project_events(&from_db, 50, Some("jarvis")).unwrap());
    let json_file = render_json(&project_events(&events, 50, Some("jarvis")).unwrap());
    assert_eq!(json_db, json_file);

    let cli_db = bin(&[
        "replay",
        db.to_str().unwrap(),
        "--project",
        "jarvis",
        "--now",
        "50",
    ]);
    let cli_jsonl = bin(&[
        "replay",
        jsonl.to_str().unwrap(),
        "--project",
        "jarvis",
        "--now",
        "50",
    ]);
    assert!(
        cli_db.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_db.stderr)
    );
    assert_eq!(cli_db.stdout, cli_jsonl.stdout);
    assert_eq!(cli_db.stdout, json_db.as_bytes());
    let _ = fs::remove_dir_all(&dir);
}

/// Given a duplicate (card_id, seq), When replayed, Then the log is rejected and no projection is printed.
#[test]
fn given_a_duplicate_card_seq_when_replayed_then_the_log_is_rejected_and_no_projection_is_printed()
{
    let first = idea("one", "dup", 1, 1);
    let second = idea("two", "dup", 1, 2);
    let err = project_events(&[first, second], 1, None).expect_err("duplicate seq");
    match err {
        ReplayError::DuplicateSeq { card_id, seq } => {
            assert_eq!(card_id, "dup");
            assert_eq!(seq, 1);
        }
        other => panic!("unexpected {other}"),
    }

    let same_id = vec![idea("same", "a", 1, 1), idea("same", "b", 2, 2)];
    let err = project_events(&same_id, 1, None).expect_err("duplicate id");
    match err {
        ReplayError::DuplicateId(id) => assert_eq!(id, "same"),
        other => panic!("unexpected {other}"),
    }

    let dir = temp_dir("dup");
    let path = dir.join("dup.jsonl");
    fs::write(
        &path,
        concat!(
            "{\"id\":\"one\",\"seq\":1,\"ts_ms\":1,\"org_id\":\"amaris\",\"project_id\":\"jarvis\",\"card_id\":\"dup\",\"kind\":{\"type\":\"idea_captured\",\"title\":\"dup\"}}\n",
            "{\"id\":\"two\",\"seq\":1,\"ts_ms\":2,\"org_id\":\"amaris\",\"project_id\":\"jarvis\",\"card_id\":\"dup\",\"kind\":{\"type\":\"idea_captured\",\"title\":\"dup\"}}\n",
        ),
    )
    .unwrap();
    let output = bin(&["replay", path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let err_text = String::from_utf8_lossy(&output.stderr);
    assert!(
        err_text.contains("duplicate event for card_id dup seq 1"),
        "{err_text}"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// Given examples/events.jsonl, When `jarvisctl board` prints it, Then the text matches the scaffold transcript.
#[test]
fn given_examples_events_jsonl_when_board_is_printed_then_it_matches_the_scaffold_transcript() {
    let raw = fs::read_to_string(sample_log()).unwrap();
    let events = jarvis_events::parse_jsonl(&raw).unwrap();
    let text = render_board(&project_events(&events, 63_600_000, None).unwrap());
    assert_eq!(text, SCAFFOLD_BOARD);

    let path = sample_log();
    let output = bin(&["board", path.to_str().unwrap(), "--now", "63600000"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, SCAFFOLD_BOARD.as_bytes());
    assert!(SCAFFOLD_BOARD.contains("Working (1)\n"));
    assert!(SCAFFOLD_BOARD.contains("auth-fix"));
    assert!(SCAFFOLD_BOARD.contains("ETA p50 49m p80 55m (n=7)"));
    assert!(SCAFFOLD_BOARD.contains("waiting on you: permission: run docker compose up"));
    assert!(SCAFFOLD_BOARD.contains("merge-q"));
    assert!(SCAFFOLD_BOARD.contains("ETA p50 20m p80 20m (n=7)"));
    assert!(SCAFFOLD_BOARD.contains("qa-route"));
    assert!(SCAFFOLD_BOARD.contains("e90: SameFamilyReview"));
}

/// Given a log, When the canvas is projected, Then every stage's cards are that lane of the replayed board.
#[test]
fn given_a_log_when_the_canvas_is_projected_then_every_stage_comes_from_the_replayed_board() {
    let raw = fs::read_to_string(sample_log()).unwrap();
    let events = jarvis_events::parse_jsonl(&raw).unwrap();
    let doc = project_events(&events, 63_600_000, Some("jarvis")).unwrap();
    let project = &doc.projects[0];
    assert_eq!(project.canvas.source, "event_log");
    assert_eq!(project.canvas.stages.len(), Lane::ALL.len());
    for stage in &project.canvas.stages {
        let lane = project
            .lanes
            .iter()
            .find(|lane| lane.lane == stage.id)
            .expect("lane");
        let board_ids: Vec<&str> = lane.cards.iter().map(|card| card.id.as_str()).collect();
        let canvas_ids: Vec<&str> = stage.cards.iter().map(|card| card.id.as_str()).collect();
        assert_eq!(board_ids, canvas_ids, "{}", stage.label);
    }
    assert!(project.canvas.stages.iter().any(|stage| {
        stage.id == Lane::Working && stage.cards.iter().any(|card| card.id == "auth-fix")
    }));

    let path = sample_log();
    let output = bin(&[
        "canvas",
        path.to_str().unwrap(),
        "--now",
        "63600000",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let body = String::from_utf8(output.stdout).unwrap();
    assert!(body.contains("\"source\": \"event_log\""));
    assert!(body.contains("auth-fix"));
    assert!(!body.contains("MOCK"));
}

/// Given a project id that is not in the log, When replayed, Then the projection is empty and still from the event log.
#[test]
fn given_a_missing_project_when_replayed_then_the_projection_is_empty() {
    let events = vec![idea("only", "one", 1, 1)];
    let doc = project_events(&events, 5, Some("other")).unwrap();
    assert_eq!(doc.projects.len(), 1);
    assert_eq!(doc.projects[0].project_id, "other");
    assert_eq!(doc.projects[0].event_count, 0);
    assert!(doc.projects[0]
        .lanes
        .iter()
        .all(|lane| lane.cards.is_empty()));
    assert!(doc.projects[0].rejected.is_empty());
    assert!(doc.projects[0].merge_intel.is_empty());
    assert_eq!(doc.projects[0].canvas.source, "event_log");
    assert!(doc.projects[0]
        .canvas
        .stages
        .iter()
        .all(|stage| stage.cards.is_empty()));

    let empty = project_events(&[], 0, None).unwrap();
    assert!(empty.projects.is_empty());
    assert_eq!(
        render_board(&empty),
        "source: event_log\norder: card_id_then_seq\n(no events)\n"
    );
}

/// Given two Needs-you cards with the same wait, When replayed, Then they order by card id.
#[test]
fn given_two_needs_you_cards_with_equal_wait_when_replayed_then_they_order_by_card_id() {
    let mut events = Vec::new();
    for (card, n) in [("m-card", 1u64), ("a-card", 2u64)] {
        let base = n * 10;
        events.push(idea(&format!("i{n}"), card, base, 0));
        events.push(spec(&format!("s{n}"), card, base + 1, 1));
        events.push(envelope(
            &format!("r{n}"),
            card,
            "jarvis",
            base + 2,
            2,
            EventKind::TaskReady,
        ));
        events.push(envelope(
            &format!("a{n}"),
            card,
            "jarvis",
            base + 3,
            3,
            EventKind::AgentStarted {
                family: ModelFamily::Google,
                workspace: Workspace::Worktree {
                    path: format!("/wt/{card}"),
                },
                branch: format!("jarvis/{card}"),
            },
        ));
        events.push(envelope(
            &format!("n{n}"),
            card,
            "jarvis",
            base + 4,
            10,
            EventKind::AgentNeedsInput {
                reason: "permission: wait".into(),
            },
        ));
    }
    events.reverse();
    let doc = project_events(&events, 100, None).unwrap();
    assert_eq!(
        lane_ids(&doc, Lane::NeedsYou),
        vec!["a-card".to_owned(), "m-card".to_owned()]
    );
}

/// Given no arguments, When jarvisctl starts, Then the tip CLI prints help and exits 0.
/// `jarvisctl::run` with an empty argv still reports usage. This does not pass a story.
#[test]
fn given_no_arguments_when_jarvisctl_starts_then_it_prints_help_and_exits_0() {
    let output = bin(&[]);
    assert_eq!(output.status.code(), Some(0));
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(out.contains("usage: jarvisctl"), "{out}");
    assert!(output.stderr.is_empty());
    match jarvisctl::run(Vec::<String>::new()) {
        Err(RunError::Usage(text)) => assert!(text.contains("usage: jarvisctl")),
        other => panic!("unexpected {other:?}"),
    }
}

/// `board --json` is the same document as `replay`.
#[test]
fn board_json_matches_replay_json() {
    let path = sample_log();
    let path = path.to_str().unwrap();
    let board = jarvisctl::run(["board", path, "--json", "--now", "63600000"]).expect("board json");
    let replay = jarvisctl::run(["replay", path, "--now", "63600000"]).expect("replay json");
    assert_eq!(board, replay);
}
