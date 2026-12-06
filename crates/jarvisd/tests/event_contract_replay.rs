//! Replay coverage for the board projection in `docs/pack/EVENT_CONTRACT.md`.
//!
//! Each test imports a JSONL log through the real `jarvisd` binary, reads
//! `GET /v1/projects/edges/board`, kills the process with SIGKILL, starts a
//! new process on the same log, and requires the replayed board to match.
//! Import stores rejected events and replays them. `POST /v1/events` does not
//! store a rejection, so a restart omits it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_board::{Board, NO_GATES_CONFIGURED};
use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};
use jarvis_store::EventStore;
use serde_json::{json, Value};

const PROJECT: &str = "edges";
const LANES: [&str; 12] = [
    "ideas",
    "specced",
    "ready",
    "working",
    "needs_you",
    "review",
    "qa",
    "ready_to_merge",
    "merged",
    "shipped",
    "learned",
    "dropped",
];

/// A seq gap is legal, replay follows seq rather than file order, an event
/// before `idea_captured` is `UnknownCard`, a second idea is `DuplicateIdea`,
/// and an illegal event does not block a later legal seq.
#[test]
fn replay_seq_gap_file_order_unknown_card_duplicate_idea_and_illegal_transition_match_after_restart(
) {
    with_replay(|board| {
        assert_lane(board, "seq-gap", "specced");
        assert_eq!(card(board, "seq-gap")["size"], "s");
        assert_history(board, "seq-gap", &["ideas", "specced"]);
        assert!(rejection(board, "seq-gap-1").is_none());
        assert!(rejection(board, "seq-gap-5").is_none());

        assert_lane(board, "file-order", "specced");
        assert_history(board, "file-order", &["ideas", "specced"]);
        assert!(
            rejection(board, "file-order-1").is_none()
                && rejection(board, "file-order-2").is_none(),
            "file order would reject the spec; seq order accepts it: {}",
            board["rejected"]
        );

        assert_lane(board, "before-idea", "ideas");
        assert!(card(board, "before-idea")["size"].is_null());
        assert_reason(board, "before-idea-1", unit("UnknownCard"));

        assert!(
            find_card(board, "ghost").is_none(),
            "unknown card must not be created"
        );
        assert_reason(board, "ghost-1", unit("UnknownCard"));

        assert_lane(board, "dup-idea", "ideas");
        assert_eq!(card(board, "dup-idea")["title"], "first");
        assert_reason(board, "dup-idea-2", unit("DuplicateIdea"));

        assert_lane(board, "illegal-then-legal", "specced");
        assert_eq!(card(board, "illegal-then-legal")["size"], "s");
        assert_history(board, "illegal-then-legal", &["ideas", "specced"]);
        assert_reason(
            board,
            "illegal-then-legal-2",
            illegal("ideas", "task_ready"),
        );
    });
}

/// Learned and Dropped reject later events. Dropped is reachable from Ideas,
/// Needs you, and Shipped. A second idea on a terminal card is `DuplicateIdea`.
/// Dropping Needs you leaves `needs_input` set.
#[test]
fn replay_learned_and_dropped_are_terminal_and_drop_from_shipped_needs_you_and_ideas_survives_restart(
) {
    with_replay(|board| {
        assert_lane(board, "learned-terminal", "learned");
        assert_eq!(card(board, "learned-terminal")["lessons"], json!(["L-1"]));
        assert_history(
            board,
            "learned-terminal",
            &[
                "ideas",
                "specced",
                "ready",
                "working",
                "review",
                "qa",
                "ready_to_merge",
                "merged",
                "shipped",
                "learned",
            ],
        );
        assert_reason(board, "learned-terminal-13", illegal("learned", "deployed"));
        assert_reason(board, "learned-terminal-14", illegal("learned", "dropped"));

        assert_lane(board, "dropped-terminal", "dropped");
        assert_eq!(card(board, "dropped-terminal")["title"], "dropped-terminal");
        assert_reason(board, "dropped-terminal-5", illegal("dropped", "unblocked"));
        assert_reason(board, "dropped-terminal-6", unit("DuplicateIdea"));

        assert_lane(board, "drop-ideas", "dropped");
        assert_reason(board, "drop-ideas-3", illegal("dropped", "task_ready"));

        assert_lane(board, "drop-needs", "dropped");
        assert_eq!(card(board, "drop-needs")["needs_input"], "permission: rm");

        assert_lane(board, "drop-shipped", "dropped");
        assert_eq!(
            card(board, "drop-shipped")["lessons"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        assert_reason(
            board,
            "drop-shipped-13",
            illegal("dropped", "lesson_captured"),
        );
    });
}

/// Same-family review (including `other` with the same string) stays In review.
/// A different `other` string, a failing review, and a failing QA move to Working.
/// Advisory and passing gates stay. A failing gate counts and returns to Working,
/// including a failure that is already there. Needs you returns to the lane it
/// left. Needs input, resume, and finish outside their lanes are illegal.
#[test]
fn replay_review_family_gates_and_needs_you_resume_match_after_restart() {
    with_replay(|board| {
        assert_lane(board, "same-family", "review");
        assert_eq!(card(board, "same-family")["author_family"], "anthropic");
        assert_reason(board, "same-family-6", unit("SameFamilyReview"));

        assert_lane(board, "other-same", "review");
        assert_eq!(
            card(board, "other-same")["author_family"],
            json!({"other": "local"})
        );
        assert_reason(board, "other-same-6", unit("SameFamilyReview"));

        assert_lane(board, "other-diff", "qa");
        assert_eq!(
            card(board, "other-diff")["author_family"],
            json!({"other": "local"})
        );
        assert!(rejection(board, "other-diff-6").is_none());

        assert_lane(board, "review-fail", "working");
        assert_lane(board, "qa-fail", "working");

        assert_lane(board, "advisory-gate", "review");
        assert_eq!(card(board, "advisory-gate")["gate_failures"], 0);
        assert_lane(board, "passing-gate", "review");
        assert_eq!(card(board, "passing-gate")["gate_failures"], 0);

        assert_lane(board, "failing-gate", "working");
        assert_eq!(card(board, "failing-gate")["gate_failures"], 1);
        assert_history(
            board,
            "failing-gate",
            &["ideas", "specced", "ready", "working", "review", "working"],
        );

        assert_lane(board, "gate-while-working", "working");
        assert_eq!(card(board, "gate-while-working")["gate_failures"], 1);
        assert_history(
            board,
            "gate-while-working",
            &["ideas", "specced", "ready", "working"],
        );

        assert_lane(board, "resume-review", "review");
        assert!(card(board, "resume-review")["needs_input"].is_null());
        assert_history(
            board,
            "resume-review",
            &[
                "ideas",
                "specced",
                "ready",
                "working",
                "review",
                "needs_you",
                "review",
            ],
        );
        let resume = card(board, "resume-review");
        let needs = resume["history"]
            .as_array()
            .unwrap()
            .iter()
            .find(|visit| visit["lane"] == "needs_you")
            .unwrap();
        assert_eq!(needs["entered_ms"], 6);
        assert_eq!(needs["left_ms"], 7);

        assert_lane(board, "resume-qa", "qa");
        assert!(card(board, "resume-qa")["needs_input"].is_null());
        assert_history(
            board,
            "resume-qa",
            &[
                "ideas",
                "specced",
                "ready",
                "working",
                "review",
                "qa",
                "needs_you",
                "qa",
            ],
        );

        assert_lane(board, "needs-too-early", "ready");
        assert!(card(board, "needs-too-early")["needs_input"].is_null());
        assert_reason(
            board,
            "needs-too-early-4",
            illegal("ready", "agent_needs_input"),
        );

        assert_lane(board, "resume-too-early", "working");
        assert_reason(
            board,
            "resume-too-early-5",
            illegal("working", "agent_resumed"),
        );

        assert_lane(board, "finish-from-review", "review");
        assert_reason(
            board,
            "finish-from-review-6",
            illegal("review", "agent_finished"),
        );
    });
}

/// Merge needs green CI and a recorded approval. Red CI from Ready to merge
/// clears that approval and returns to Working. PR, CI, lessons, and blocked
/// are flags. `no gates configured` is a note, not the blocked flag.
/// `agent_finished` clears CI. A lesson moves the card only from Shipped.
#[test]
fn replay_merge_ci_lessons_blocked_and_pr_flags_match_after_restart() {
    with_replay(|board| {
        assert_lane(board, "ci-missing", "ready_to_merge");
        assert!(card(board, "ci-missing")["ci_passed"].is_null());
        assert!(card(board, "ci-missing")["merge_approved_by"].is_null());
        assert_reason(board, "ci-missing-8", unit("CiNotGreen"));

        assert_lane(board, "ci-red", "ready_to_merge");
        assert_eq!(card(board, "ci-red")["ci_passed"], false);
        assert!(card(board, "ci-red")["merge_approved_by"].is_null());
        assert_reason(board, "ci-red-9", unit("CiNotGreen"));

        assert_lane(board, "merge-unapproved", "ready_to_merge");
        assert_eq!(card(board, "merge-unapproved")["ci_passed"], true);
        assert!(card(board, "merge-unapproved")["merge_approved_by"].is_null());
        assert_reason(board, "merge-unapproved-9", unit("MergeWithoutApproval"));

        assert_lane(board, "ci-bounce", "working");
        assert_eq!(card(board, "ci-bounce")["ci_passed"], false);
        assert!(card(board, "ci-bounce")["merge_approved_by"].is_null());
        assert!(rejection(board, "ci-bounce-9").is_none());
        assert_reason(board, "ci-bounce-11", illegal("working", "merged"));
        let bounce = card(board, "ci-bounce");
        let ready = bounce["history"]
            .as_array()
            .unwrap()
            .iter()
            .find(|visit| visit["lane"] == "ready_to_merge")
            .unwrap();
        assert_eq!(ready["left_ms"], 10);
        let last = bounce["history"].as_array().unwrap().last().unwrap();
        assert_eq!(last["lane"], "working");
        assert_eq!(last["entered_ms"], 10);

        assert_lane(board, "deploy-too-early", "ready_to_merge");
        assert_reason(
            board,
            "deploy-too-early-8",
            illegal("ready_to_merge", "deployed"),
        );

        assert_lane(board, "gate-from-merge", "working");
        assert_eq!(card(board, "gate-from-merge")["gate_failures"], 1);

        assert_lane(board, "pr-stays", "review");
        assert_eq!(
            card(board, "pr-stays")["pr"],
            "https://example.test/pr-stays"
        );

        assert_lane(board, "ci-in-review", "review");
        assert_eq!(card(board, "ci-in-review")["ci_passed"], false);

        assert_lane(board, "pr-while-waiting", "needs_you");
        assert_eq!(card(board, "pr-while-waiting")["needs_input"], "hold");
        assert_eq!(card(board, "pr-while-waiting")["ci_passed"], false);
        assert_eq!(
            card(board, "pr-while-waiting")["pr"],
            "https://example.test/pr-while-waiting"
        );

        assert_lane(board, "finish-clears-ci", "review");
        assert!(card(board, "finish-clears-ci")["ci_passed"].is_null());

        assert_lane(board, "lesson-then-ship", "learned");
        assert_eq!(
            card(board, "lesson-then-ship")["lessons"],
            json!(["L-a", "L-b"])
        );

        assert_lane(board, "blocked-idea", "ideas");
        assert_eq!(card(board, "blocked-idea")["blocked"], "needs a spec");

        assert_lane(board, "blocked-flag", "working");
        assert!(card(board, "blocked-flag")["blocked"].is_null());

        assert_lane(board, "gates-note", "working");
        assert!(card(board, "gates-note")["blocked"].is_null());
        assert_eq!(card(board, "gates-note")["gates_note"], NO_GATES_CONFIGURED);

        assert_lane(board, "gates-cleared", "working");
        assert!(card(board, "gates-cleared")["gates_note"].is_null());
        assert_eq!(
            card(board, "gates-cleared")["branch"],
            "jarvis/gates-cleared-2"
        );
        assert_eq!(card(board, "gates-cleared")["author_family"], "open_ai");
        assert_history(
            board,
            "gates-cleared",
            &["ideas", "specced", "ready", "working"],
        );

        assert_lane(board, "agent-restart", "working");
        assert_eq!(
            card(board, "agent-restart")["branch"],
            "jarvis/agent-restart-2"
        );
        assert_eq!(card(board, "agent-restart")["author_family"], "open_ai");
        assert_history(
            board,
            "agent-restart",
            &["ideas", "specced", "ready", "working"],
        );
    });
}

/// The rejection list is the contract set, and it matches `Board::apply` in
/// ascending seq per card. Restart does not drop or add one.
#[test]
fn replay_rejections_are_exactly_the_event_contract_set_and_match_board_apply_after_restart() {
    with_replay(|board| {
        assert_eq!(rejection_pairs(board), expected_rejections());
    });
}

/// A batch that repeats `(card_id, seq)` is not stored in part. Replay stays
/// on the events that committed before that batch.
#[test]
fn import_batch_with_a_duplicate_card_seq_rolls_back_and_replay_omits_it() {
    let dir = TempDir::new("dup-batch");
    let mut first = Log::default();
    first.ev("batch", 1, idea("batch"));
    let spec_and_dup = {
        let mut batch = Log::default();
        batch.ev("batch", 2, spec("batch"));
        batch.ev("batch", 1, idea("again"));
        batch
    };

    let before = {
        let mut daemon = Daemon::spawn(dir.path(), false);
        daemon.ready();
        let imported = daemon.import_ok(PROJECT, &first.jsonl());
        assert_eq!(imported["stored"], 1);
        assert_eq!(imported["rejections"], 0);
        let (status, body) = daemon.import(PROJECT, &spec_and_dup.jsonl());
        assert_eq!(status, 409, "{body}");
        assert!(
            body.contains("duplicate event for card_id batch seq 1"),
            "{body}"
        );
        let board = daemon.board(PROJECT);
        assert_lane(&board, "batch", "ideas");
        assert!(card(&board, "batch")["size"].is_null());
        assert_eq!(
            card(&board, "batch")["history"].as_array().unwrap().len(),
            1
        );
        assert!(board["rejected"].as_array().unwrap().is_empty());
        daemon.sigkill();
        board
    };

    let mut daemon = Daemon::spawn(dir.path(), false);
    daemon.ready();
    let after = daemon.board(PROJECT);
    assert_eq!(after, before, "replay stored part of the rolled-back batch");
    let seqs = read_seqs(dir.path(), "batch");
    assert_eq!(seqs, vec![1]);
}

/// `POST /v1/events` does not store `OutOfOrder`, `IllegalTransition`, or
/// `DuplicateIdea`. Restart replays the accepted seqs only, gap included.
#[test]
fn post_v1_events_out_of_order_illegal_transition_and_duplicate_idea_are_absent_after_restart_replay(
) {
    let dir = TempDir::new("post");
    let mut daemon = Daemon::spawn(dir.path(), true);
    daemon.ready();

    let accepted = post_ok(&mut daemon, &post_env("post-ooo", 1, idea("keep")));
    assert_eq!(accepted["id"], "post-ooo-1");
    post_ok(&mut daemon, &post_env("post-ooo", 2, spec("post-ooo")));

    let (status, body) = daemon.post_event(&post_env("post-ooo", 2, EventKind::TaskReady));
    assert_eq!(status, 409, "{body}");
    assert_eq!(json_body(&body)["rejection"], "OutOfOrder");

    let (status, body) = daemon.post_event(&post_env("post-ooo", 1, EventKind::TaskReady));
    assert_eq!(status, 409, "{body}");
    assert_eq!(json_body(&body)["rejection"], "OutOfOrder");

    let (status, body) = daemon.post_event(&post_env("post-ooo", 3, EventKind::AgentFinished));
    assert_eq!(status, 409, "{body}");
    assert_eq!(json_body(&body)["rejection"], "IllegalTransition");

    let (status, body) = daemon.post_event(&post_env("post-ooo", 4, idea("nope")));
    assert_eq!(status, 409, "{body}");
    assert_eq!(json_body(&body)["rejection"], "DuplicateIdea");

    post_ok(&mut daemon, &post_env("post-ooo", 5, EventKind::TaskReady));
    assert_eq!(read_seqs(dir.path(), "post-ooo"), vec![1, 2, 5]);
    daemon.sigkill();

    let mut daemon = Daemon::spawn(dir.path(), true);
    daemon.ready();
    assert_eq!(read_seqs(dir.path(), "post-ooo"), vec![1, 2, 5]);
    let board = daemon.board(PROJECT);
    assert_lane(&board, "post-ooo", "ready");
    assert_eq!(card(&board, "post-ooo")["title"], "keep");
    assert_eq!(card(&board, "post-ooo")["size"], "s");
    assert_history(&board, "post-ooo", &["ideas", "specced", "ready"]);
    assert!(
        board["rejected"].as_array().unwrap().is_empty(),
        "unstored rejections must not reappear: {}",
        board["rejected"]
    );
}

fn with_replay(check: impl Fn(&Value)) {
    let log = contract_log();
    let oracle = seq_replay(&log);
    let dir = TempDir::new("replay");
    let mut daemon = Daemon::spawn(dir.path(), false);
    daemon.ready();
    let imported = daemon.import_ok(PROJECT, &log.jsonl());
    assert_eq!(imported["stored"], log.events.len());
    assert_eq!(imported["rejections"], oracle.rejected.len());
    let before = daemon.board(PROJECT);
    assert_contract(&log, &before);
    check(&before);
    daemon.sigkill();

    let mut daemon = Daemon::spawn(dir.path(), false);
    daemon.ready();
    let after = daemon.board(PROJECT);
    assert_eq!(
        after, before,
        "board after SIGKILL must equal the board served before the kill"
    );
    assert_contract(&log, &after);
    check(&after);
}

fn assert_contract(log: &Log, board: &Value) {
    assert_eq!(board["project_id"], PROJECT);
    let names: Vec<&str> = board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|lane| lane["lane"].as_str().unwrap())
        .collect();
    assert_eq!(names, LANES);
    assert_library_replay(log, board);
    assert_eq!(rejection_pairs(board), expected_rejections());
}

fn assert_library_replay(log: &Log, board: &Value) {
    let oracle = seq_replay(log);
    let mut seen = BTreeSet::new();
    for lane in board["lanes"].as_array().unwrap() {
        for got in lane["cards"].as_array().unwrap() {
            let id = got["id"].as_str().unwrap();
            seen.insert(id.to_owned());
            let card = oracle
                .cards
                .get(id)
                .unwrap_or_else(|| panic!("board has {id}, replay does not"));
            assert_eq!(
                got["lane"],
                serde_json::to_value(card.lane).unwrap(),
                "{id}"
            );
            assert_eq!(lane["lane"], got["lane"], "{id} column");
            assert_eq!(got["title"], card.title, "{id}");
            assert_eq!(
                got["size"],
                serde_json::to_value(card.size).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["agent_id"],
                serde_json::to_value(&card.agent_id).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["branch"],
                serde_json::to_value(&card.branch).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["author_family"],
                serde_json::to_value(&card.author_family).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["needs_input"],
                serde_json::to_value(&card.needs_input).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["blocked"],
                serde_json::to_value(&card.blocked).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["ci_passed"],
                serde_json::to_value(card.ci_passed).unwrap(),
                "{id}"
            );
            assert_eq!(got["pr"], serde_json::to_value(&card.pr).unwrap(), "{id}");
            assert_eq!(
                got["merge_approved_by"],
                serde_json::to_value(&card.merge_approved_by).unwrap(),
                "{id}"
            );
            assert_eq!(got["gate_failures"], card.gate_failures, "{id}");
            assert_eq!(
                got["lessons"],
                serde_json::to_value(&card.lessons).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["history"],
                serde_json::to_value(&card.history).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["gates_note"],
                serde_json::to_value(&card.gates_note).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["archived"],
                serde_json::to_value(card.archived).unwrap(),
                "{id}"
            );
            assert_eq!(
                got["archive_reason"],
                serde_json::to_value(&card.archive_reason).unwrap(),
                "{id}"
            );
            assert!(!card.archived, "{id} is archived and still in a lane");
        }
    }
    for got in board["archive"].as_array().expect("archive") {
        let id = got["id"].as_str().unwrap();
        assert!(
            seen.insert(id.to_owned()),
            "{id} is both on a lane and in the archive"
        );
        let card = oracle
            .cards
            .get(id)
            .unwrap_or_else(|| panic!("archive has {id}, replay does not"));
        assert!(card.archived, "{id}");
        assert_eq!(got["archived"], true, "{id}");
        assert_eq!(
            got["lane"],
            serde_json::to_value(card.lane).unwrap(),
            "{id}"
        );
        assert_eq!(
            got["archive_reason"],
            serde_json::to_value(&card.archive_reason).unwrap(),
            "{id}"
        );
    }
    assert_eq!(seen.len(), oracle.cards.len(), "replay card set drifted");
    let mut from_library: Vec<(String, Value)> = oracle
        .rejected
        .iter()
        .map(|(id, reason)| (id.clone(), serde_json::to_value(reason).unwrap()))
        .collect();
    from_library.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(rejection_pairs(board), from_library);
}

fn contract_log() -> Log {
    let mut log = Log::default();
    push_sequence(&mut log);
    push_terminal(&mut log);
    push_review(&mut log);
    push_merge(&mut log);
    log
}

fn push_sequence(log: &mut Log) {
    log.ev("seq-gap", 1, idea("seq-gap"));
    log.ev("seq-gap", 5, spec("seq-gap"));

    // File order is spec then idea. Replay sorts seq, so the idea lands first.
    log.ev("file-order", 2, spec("file-order"));
    log.ev("file-order", 1, idea("file-order"));

    log.ev("before-idea", 1, spec("before-idea"));
    log.ev("before-idea", 2, idea("before-idea"));

    log.ev("ghost", 1, EventKind::TaskReady);

    log.ev("dup-idea", 1, idea("first"));
    log.ev("dup-idea", 2, idea("second"));

    log.ev("illegal-then-legal", 1, idea("illegal-then-legal"));
    log.ev("illegal-then-legal", 2, EventKind::TaskReady);
    log.ev("illegal-then-legal", 3, spec("illegal-then-legal"));
}

fn push_terminal(log: &mut Log) {
    let next = through_shipped(
        log,
        "learned-terminal",
        ModelFamily::Anthropic,
        ModelFamily::OpenAi,
    );
    log.ev(
        "learned-terminal",
        next,
        EventKind::LessonCaptured {
            lesson_id: "L-1".into(),
        },
    );
    log.ev(
        "learned-terminal",
        next + 1,
        EventKind::Deployed { env: "prod".into() },
    );
    log.ev(
        "learned-terminal",
        next + 2,
        EventKind::Dropped {
            reason: "too late".into(),
        },
    );

    let next = through_ready(log, "dropped-terminal");
    log.ev(
        "dropped-terminal",
        next,
        EventKind::Dropped {
            reason: "not now".into(),
        },
    );
    log.ev("dropped-terminal", next + 1, EventKind::Unblocked);
    log.ev("dropped-terminal", next + 2, idea("again"));

    log.ev("drop-ideas", 1, idea("drop-ideas"));
    log.ev(
        "drop-ideas",
        2,
        EventKind::Dropped {
            reason: "no".into(),
        },
    );
    log.ev("drop-ideas", 3, EventKind::TaskReady);

    let next = through_working(log, "drop-needs", ModelFamily::Google);
    log.ev(
        "drop-needs",
        next,
        EventKind::AgentNeedsInput {
            reason: "permission: rm".into(),
        },
    );
    log.ev(
        "drop-needs",
        next + 1,
        EventKind::Dropped {
            reason: "stop".into(),
        },
    );

    let next = through_shipped(
        log,
        "drop-shipped",
        ModelFamily::OpenAi,
        ModelFamily::Anthropic,
    );
    log.ev(
        "drop-shipped",
        next,
        EventKind::Dropped {
            reason: "rollback".into(),
        },
    );
    log.ev(
        "drop-shipped",
        next + 1,
        EventKind::LessonCaptured {
            lesson_id: "L-late".into(),
        },
    );
}

fn push_review(log: &mut Log) {
    let next = through_review(log, "same-family", ModelFamily::Anthropic);
    log.ev("same-family", next, verdict(ModelFamily::Anthropic, true));

    let local = ModelFamily::Other("local".into());
    let next = through_review(log, "other-same", local.clone());
    log.ev("other-same", next, verdict(local.clone(), true));

    let next = through_review(log, "other-diff", local.clone());
    log.ev(
        "other-diff",
        next,
        verdict(ModelFamily::Other("remote".into()), true),
    );

    let next = through_review(log, "review-fail", ModelFamily::Anthropic);
    log.ev("review-fail", next, verdict(ModelFamily::Google, false));

    let next = through_qa(log, "qa-fail", ModelFamily::Anthropic, ModelFamily::OpenAi);
    log.ev(
        "qa-fail",
        next,
        EventKind::QaResult {
            passed: false,
            evidence: "qa/qa-fail".into(),
        },
    );

    let next = through_review(log, "advisory-gate", ModelFamily::OpenWeights);
    log.ev("advisory-gate", next, gate("lint", false, true));

    let next = through_review(log, "passing-gate", ModelFamily::Google);
    log.ev("passing-gate", next, gate("lint", true, false));

    let next = through_review(log, "failing-gate", ModelFamily::OpenAi);
    log.ev("failing-gate", next, gate("tests", false, false));

    let next = through_working(log, "gate-while-working", ModelFamily::Anthropic);
    log.ev("gate-while-working", next, gate("tests", false, false));

    let next = through_review(log, "resume-review", ModelFamily::Anthropic);
    log.ev(
        "resume-review",
        next,
        EventKind::AgentNeedsInput {
            reason: "question".into(),
        },
    );
    log.ev("resume-review", next + 1, EventKind::AgentResumed);

    let next = through_qa(
        log,
        "resume-qa",
        ModelFamily::Google,
        ModelFamily::Anthropic,
    );
    log.ev(
        "resume-qa",
        next,
        EventKind::AgentNeedsInput {
            reason: "screenshot".into(),
        },
    );
    log.ev("resume-qa", next + 1, EventKind::AgentResumed);

    let next = through_ready(log, "needs-too-early");
    log.ev(
        "needs-too-early",
        next,
        EventKind::AgentNeedsInput {
            reason: "too early".into(),
        },
    );

    let next = through_working(log, "resume-too-early", ModelFamily::OpenAi);
    log.ev("resume-too-early", next, EventKind::AgentResumed);

    let next = through_review(log, "finish-from-review", ModelFamily::Google);
    log.ev("finish-from-review", next, EventKind::AgentFinished);
}

fn push_merge(log: &mut Log) {
    let next = through_rtm(
        log,
        "ci-missing",
        ModelFamily::Anthropic,
        ModelFamily::OpenAi,
    );
    log.ev(
        "ci-missing",
        next,
        EventKind::MergeApproved { by: "tony".into() },
    );

    // Red CI while In review sticks. Approval after QA is CiNotGreen, not a bounce.
    let next = through_review(log, "ci-red", ModelFamily::OpenAi);
    log.ev("ci-red", next, EventKind::CiResult { passed: false });
    log.ev("ci-red", next + 1, verdict(ModelFamily::Google, true));
    log.ev(
        "ci-red",
        next + 2,
        EventKind::QaResult {
            passed: true,
            evidence: "qa/ci-red".into(),
        },
    );
    log.ev(
        "ci-red",
        next + 3,
        EventKind::MergeApproved { by: "tony".into() },
    );

    let next = through_rtm(
        log,
        "merge-unapproved",
        ModelFamily::Google,
        ModelFamily::Anthropic,
    );
    log.ev(
        "merge-unapproved",
        next,
        EventKind::CiResult { passed: true },
    );
    log.ev(
        "merge-unapproved",
        next + 1,
        EventKind::Merged { sha: "abc".into() },
    );

    let next = through_rtm(
        log,
        "ci-bounce",
        ModelFamily::Anthropic,
        ModelFamily::Google,
    );
    log.ev("ci-bounce", next, EventKind::CiResult { passed: true });
    log.ev(
        "ci-bounce",
        next + 1,
        EventKind::MergeApproved { by: "tony".into() },
    );
    log.ev("ci-bounce", next + 2, EventKind::CiResult { passed: false });
    log.ev(
        "ci-bounce",
        next + 3,
        EventKind::Merged { sha: "def".into() },
    );

    let next = through_rtm(
        log,
        "deploy-too-early",
        ModelFamily::OpenWeights,
        ModelFamily::OpenAi,
    );
    log.ev(
        "deploy-too-early",
        next,
        EventKind::Deployed { env: "prod".into() },
    );

    let next = through_rtm(
        log,
        "gate-from-merge",
        ModelFamily::OpenAi,
        ModelFamily::Anthropic,
    );
    log.ev("gate-from-merge", next, gate("tests", false, false));

    let next = through_review(log, "pr-stays", ModelFamily::Anthropic);
    log.ev("pr-stays", next, pr("pr-stays"));

    let next = through_review(log, "ci-in-review", ModelFamily::Google);
    log.ev("ci-in-review", next, EventKind::CiResult { passed: false });

    let next = through_working(log, "pr-while-waiting", ModelFamily::Anthropic);
    log.ev(
        "pr-while-waiting",
        next,
        EventKind::AgentNeedsInput {
            reason: "hold".into(),
        },
    );
    log.ev(
        "pr-while-waiting",
        next + 1,
        EventKind::CiResult { passed: false },
    );
    log.ev("pr-while-waiting", next + 2, pr("pr-while-waiting"));

    let next = through_working(log, "finish-clears-ci", ModelFamily::OpenAi);
    log.ev(
        "finish-clears-ci",
        next,
        EventKind::CiResult { passed: true },
    );
    log.ev("finish-clears-ci", next + 1, EventKind::AgentFinished);

    let next = through_merged(
        log,
        "lesson-then-ship",
        ModelFamily::Anthropic,
        ModelFamily::OpenAi,
    );
    log.ev(
        "lesson-then-ship",
        next,
        EventKind::LessonCaptured {
            lesson_id: "L-a".into(),
        },
    );
    log.ev(
        "lesson-then-ship",
        next + 1,
        EventKind::Deployed { env: "prod".into() },
    );
    log.ev(
        "lesson-then-ship",
        next + 2,
        EventKind::LessonCaptured {
            lesson_id: "L-b".into(),
        },
    );

    log.ev("blocked-idea", 1, idea("blocked-idea"));
    log.ev(
        "blocked-idea",
        2,
        EventKind::Blocked {
            reason: "needs a spec".into(),
        },
    );

    let next = through_working(log, "blocked-flag", ModelFamily::Google);
    log.ev(
        "blocked-flag",
        next,
        EventKind::Blocked {
            reason: "waiting on design".into(),
        },
    );
    log.ev("blocked-flag", next + 1, EventKind::Unblocked);

    let next = through_working(log, "gates-note", ModelFamily::Anthropic);
    log.ev(
        "gates-note",
        next,
        EventKind::Blocked {
            reason: NO_GATES_CONFIGURED.into(),
        },
    );
    log.ev("gates-note", next + 1, EventKind::Unblocked);

    let next = through_working(log, "gates-cleared", ModelFamily::Anthropic);
    log.ev(
        "gates-cleared",
        next,
        EventKind::Blocked {
            reason: NO_GATES_CONFIGURED.into(),
        },
    );
    log.ev(
        "gates-cleared",
        next + 1,
        started(
            ModelFamily::OpenAi,
            "jarvis/gates-cleared-2",
            Workspace::Container { id: "box".into() },
        ),
    );

    let next = through_working(log, "agent-restart", ModelFamily::Anthropic);
    log.ev(
        "agent-restart",
        next,
        started(
            ModelFamily::OpenAi,
            "jarvis/agent-restart-2",
            Workspace::Remote {
                host: "build".into(),
            },
        ),
    );
}

fn through_ready(log: &mut Log, card: &str) -> u64 {
    log.ev(card, 1, idea(card));
    log.ev(card, 2, spec(card));
    log.ev(card, 3, EventKind::TaskReady);
    4
}

fn through_working(log: &mut Log, card: &str, family: ModelFamily) -> u64 {
    let seq = through_ready(log, card);
    log.ev(
        card,
        seq,
        started(
            family,
            &format!("jarvis/{card}"),
            Workspace::Worktree {
                path: format!("/wt/{card}"),
            },
        ),
    );
    seq + 1
}

fn through_review(log: &mut Log, card: &str, family: ModelFamily) -> u64 {
    let seq = through_working(log, card, family);
    log.ev(card, seq, EventKind::AgentFinished);
    seq + 1
}

fn through_qa(log: &mut Log, card: &str, author: ModelFamily, reviewer: ModelFamily) -> u64 {
    let seq = through_review(log, card, author);
    log.ev(card, seq, verdict(reviewer, true));
    seq + 1
}

fn through_rtm(log: &mut Log, card: &str, author: ModelFamily, reviewer: ModelFamily) -> u64 {
    let seq = through_qa(log, card, author, reviewer);
    log.ev(
        card,
        seq,
        EventKind::QaResult {
            passed: true,
            evidence: format!("qa/{card}"),
        },
    );
    seq + 1
}

fn through_merged(log: &mut Log, card: &str, author: ModelFamily, reviewer: ModelFamily) -> u64 {
    let seq = through_rtm(log, card, author, reviewer);
    log.ev(card, seq, EventKind::CiResult { passed: true });
    log.ev(
        card,
        seq + 1,
        EventKind::MergeApproved { by: "tony".into() },
    );
    log.ev(card, seq + 2, EventKind::Merged { sha: "abc".into() });
    seq + 3
}

fn through_shipped(log: &mut Log, card: &str, author: ModelFamily, reviewer: ModelFamily) -> u64 {
    let seq = through_merged(log, card, author, reviewer);
    log.ev(card, seq, EventKind::Deployed { env: "prod".into() });
    seq + 1
}

fn idea(title: &str) -> EventKind {
    EventKind::IdeaCaptured {
        title: title.into(),
    }
}

fn spec(card: &str) -> EventKind {
    EventKind::SpecApproved {
        spec_ref: format!("openspec/{card}"),
        size: TaskSize::S,
        touched_paths: vec![],
    }
}

fn started(family: ModelFamily, branch: &str, workspace: Workspace) -> EventKind {
    EventKind::AgentStarted {
        family,
        workspace,
        branch: branch.into(),
    }
}

fn verdict(family: ModelFamily, passed: bool) -> EventKind {
    EventKind::ReviewVerdict {
        family,
        passed,
        head_sha: "abc".into(),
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

fn pr(card: &str) -> EventKind {
    EventKind::PrOpened {
        number: 7,
        url: format!("https://example.test/{card}"),
    }
}

fn expected_rejections() -> Vec<(String, Value)> {
    let mut rows = vec![
        ("before-idea-1", unit("UnknownCard")),
        ("ghost-1", unit("UnknownCard")),
        ("dup-idea-2", unit("DuplicateIdea")),
        ("illegal-then-legal-2", illegal("ideas", "task_ready")),
        ("learned-terminal-13", illegal("learned", "deployed")),
        ("learned-terminal-14", illegal("learned", "dropped")),
        ("dropped-terminal-5", illegal("dropped", "unblocked")),
        ("dropped-terminal-6", unit("DuplicateIdea")),
        ("drop-ideas-3", illegal("dropped", "task_ready")),
        ("drop-shipped-13", illegal("dropped", "lesson_captured")),
        ("same-family-6", unit("SameFamilyReview")),
        ("other-same-6", unit("SameFamilyReview")),
        ("needs-too-early-4", illegal("ready", "agent_needs_input")),
        ("resume-too-early-5", illegal("working", "agent_resumed")),
        ("finish-from-review-6", illegal("review", "agent_finished")),
        ("ci-missing-8", unit("CiNotGreen")),
        ("ci-red-9", unit("CiNotGreen")),
        ("merge-unapproved-9", unit("MergeWithoutApproval")),
        ("ci-bounce-11", illegal("working", "merged")),
        ("deploy-too-early-8", illegal("ready_to_merge", "deployed")),
    ];
    rows.sort_by(|left, right| left.0.cmp(right.0));
    rows.into_iter()
        .map(|(id, reason)| (id.to_owned(), reason))
        .collect()
}

fn seq_replay(log: &Log) -> Board {
    let mut by_card: BTreeMap<String, Vec<Envelope>> = BTreeMap::new();
    for event in &log.events {
        by_card
            .entry(event.corr.card_id.clone())
            .or_default()
            .push(event.clone());
    }
    let mut board = Board::default();
    for events in by_card.values_mut() {
        events.sort_by_key(|event| event.seq);
        board.apply_all(events);
    }
    board
}

fn unit(name: &str) -> Value {
    Value::String(name.to_owned())
}

fn illegal(from: &str, event: &str) -> Value {
    json!({"IllegalTransition": {"from": from, "event": event}})
}

fn assert_lane(board: &Value, id: &str, lane: &str) {
    let card = card(board, id);
    assert_eq!(card["lane"], lane, "{id}");
    assert_eq!(column_of(board, id), lane, "{id} column");
}

fn assert_history(board: &Value, id: &str, lanes: &[&str]) {
    let got = history(card(board, id));
    assert_eq!(got, lanes, "{id}");
}

fn assert_reason(board: &Value, id: &str, reason: Value) {
    assert_eq!(
        rejection(board, id),
        Some(reason),
        "{id} in {}",
        board["rejected"]
    );
}

fn history(card: &Value) -> Vec<&str> {
    card["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|visit| visit["lane"].as_str().unwrap())
        .collect()
}

fn card<'a>(board: &'a Value, id: &str) -> &'a Value {
    find_card(board, id).unwrap_or_else(|| panic!("{id} missing from {board}"))
}

fn find_card<'a>(board: &'a Value, id: &str) -> Option<&'a Value> {
    board["lanes"].as_array().unwrap().iter().find_map(|lane| {
        lane["cards"]
            .as_array()
            .unwrap()
            .iter()
            .find(|card| card["id"] == id)
    })
}

fn column_of(board: &Value, id: &str) -> String {
    for lane in board["lanes"].as_array().unwrap() {
        let present = lane["cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|card| card["id"] == id);
        if present {
            return lane["lane"].as_str().unwrap().to_owned();
        }
    }
    panic!("{id} missing from {board}");
}

fn rejection(board: &Value, id: &str) -> Option<Value> {
    board["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["event_id"] == id)
        .map(|row| row["reason"].clone())
}

fn rejection_pairs(board: &Value) -> Vec<(String, Value)> {
    let mut pairs: Vec<(String, Value)> = board["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["event_id"].as_str().unwrap().to_owned(),
                row["reason"].clone(),
            )
        })
        .collect();
    pairs.sort_by(|left, right| left.0.cmp(&right.0));
    pairs
}

fn post_env(card: &str, seq: u64, kind: EventKind) -> Envelope {
    Envelope {
        id: format!("{card}-{seq}"),
        seq,
        ts_ms: i64::try_from(seq).unwrap(),
        corr: Correlation {
            org_id: "org-a".into(),
            project_id: PROJECT.into(),
            card_id: card.into(),
            agent_id: Some("devon".into()),
            ..Correlation::default()
        },
        kind,
    }
}

fn post_ok(daemon: &mut Daemon, event: &Envelope) -> Value {
    let (status, body) = daemon.post_event(event);
    assert_eq!(status, 201, "{body}");
    json_body(&body)
}

fn json_body(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|err| panic!("json ({err}): {body}"))
}

fn read_seqs(dir: &Path, card: &str) -> Vec<u64> {
    let store = EventStore::open(dir.join("events.sqlite"))
        .unwrap_or_else(|err| panic!("open {}: {err}", dir.join("events.sqlite").display()));
    store
        .read(card)
        .unwrap_or_else(|err| panic!("read {card}: {err}"))
        .into_iter()
        .map(|event| event.seq)
        .collect()
}

#[derive(Default)]
struct Log {
    events: Vec<Envelope>,
}

impl Log {
    fn ev(&mut self, card: &str, seq: u64, kind: EventKind) {
        self.events.push(Envelope {
            id: format!("{card}-{seq}"),
            seq,
            ts_ms: i64::try_from(seq).unwrap(),
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: PROJECT.into(),
                card_id: card.into(),
                agent_id: Some("devon".into()),
                ..Correlation::default()
            },
            kind,
        });
    }

    fn jsonl(&self) -> String {
        let mut raw = String::new();
        for event in &self.events {
            raw.push_str(&serde_json::to_string(event).unwrap());
            raw.push('\n');
        }
        raw
    }
}

struct Daemon {
    data_dir: PathBuf,
    post_gate: bool,
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data_dir: &Path, post_gate: bool) -> Self {
        let mut daemon = Self {
            data_dir: data_dir.to_path_buf(),
            post_gate,
            port: 0,
            child: None,
            stdout: None,
            stderr: None,
        };
        daemon.launch();
        daemon
    }

    /// Bind an ephemeral port and start `jarvisd`. Parallel tests can take the
    /// port between the probe and this bind; [`Self::ready`] starts again when
    /// that happens.
    fn launch(&mut self) {
        let port = free_port();
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(&self.data_dir)
            .current_dir(&self.data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if self.post_gate {
            command
                .env("JARVIS_DATA_DIR", &self.data_dir)
                .env("JARVIS_ORG_TOKENS", "alpha=org-a");
        }
        let mut child = command.spawn().expect("spawn jarvisd");
        self.stdout = Some(pipe_to_string(child.stdout.take().expect("stdout")));
        self.stderr = Some(pipe_to_string(child.stderr.take().expect("stderr")));
        self.child = Some(child);
        self.port = port;
    }

    fn ready(&mut self) {
        let mut last = String::from("not tried");
        for attempt in 1..=8 {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                if self.try_wait().is_some() {
                    let (stdout, stderr) = self.output();
                    if stderr.contains("in use") && attempt < 8 {
                        self.launch();
                        last = stderr;
                        break;
                    }
                    panic!("jarvisd exited before health\nstdout:\n{stdout}\nstderr:\n{stderr}");
                }
                match exchange(self.port, "GET", "/v1/health", None, "") {
                    Ok((200, _, _)) => return,
                    Ok((status, _, body)) => last = format!("{status} {body}"),
                    Err(err) => last = err,
                }
                thread::sleep(Duration::from_millis(20));
            }
            if self.try_wait().is_none() && !last.contains("in use") {
                break;
            }
        }
        self.kill_and_reap();
        let (stdout, stderr) = self.output();
        panic!("GET /v1/health failed ({last})\nstdout:\n{stdout}\nstderr:\n{stderr}");
    }

    fn import(&mut self, project: &str, body: &str) -> (u16, String) {
        let path = format!("/v1/projects/{project}/import");
        let (status, _, raw) = exchange(
            self.port,
            "POST",
            &path,
            Some(body.as_bytes()),
            "Content-Type: application/x-ndjson\r\n",
        )
        .unwrap_or_else(|err| self.fail("import", &err));
        (status, raw)
    }

    fn import_ok(&mut self, project: &str, body: &str) -> Value {
        let (status, raw) = self.import(project, body);
        assert_eq!(status, 200, "{raw}");
        json_body(&raw)
    }

    fn board(&mut self, project: &str) -> Value {
        let path = format!("/v1/projects/{project}/board");
        let (status, _, raw) = exchange(self.port, "GET", &path, None, "")
            .unwrap_or_else(|err| self.fail("board", &err));
        assert_eq!(status, 200, "{raw}");
        json_body(&raw)
    }

    fn post_event(&mut self, event: &Envelope) -> (u16, String) {
        let body = serde_json::to_string(event).unwrap();
        let (status, _, raw) = exchange(
            self.port,
            "POST",
            "/v1/events",
            Some(body.as_bytes()),
            "Content-Type: application/json\r\nAuthorization: Bearer alpha\r\n",
        )
        .unwrap_or_else(|err| self.fail("post event", &err));
        (status, raw)
    }

    fn fail(&mut self, what: &str, err: &str) -> (u16, String, String) {
        self.kill_and_reap();
        let (stdout, stderr) = self.output();
        panic!("{what} failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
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
        assert_eq!(
            exit.signal(),
            Some(9),
            "child was not killed with SIGKILL: {exit}"
        );
    }

    fn output(&mut self) -> (String, String) {
        let stdout = self
            .stdout
            .take()
            .map(|handle| handle.join().expect("stdout thread"))
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|handle| handle.join().expect("stderr thread"))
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

    fn kill_and_reap(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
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
) -> Result<(u16, String, String), String> {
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

fn parse_http(raw: &[u8]) -> Result<(u16, String, String), String> {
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
    Ok((code, head.to_owned(), body))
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
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
    listener.local_addr().expect("ephemeral addr").port()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-contract-{label}-{}-{n}-{nanos}",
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
