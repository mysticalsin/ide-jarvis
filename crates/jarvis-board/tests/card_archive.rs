//! Card archive and restore. Each test names the criterion it checks.
//!
//! Archive is a flag on the card. It is not a thirteenth lane.

use jarvis_board::merge_intel::ConflictLevel;
use jarvis_board::{Board, Lane, Rejection};
use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};

fn envelope(card: &str, seq: u64, ts: i64, kind: EventKind) -> Envelope {
    Envelope {
        id: format!("{card}-{seq}"),
        seq,
        ts_ms: ts,
        corr: Correlation {
            org_id: "o".into(),
            project_id: "p".into(),
            card_id: card.into(),
            agent_id: Some("devon".into()),
            ..Default::default()
        },
        kind,
    }
}

fn apply(board: &mut Board, card: &str, seq: u64, kind: EventKind) -> Result<(), Rejection> {
    board.apply(&envelope(
        card,
        seq,
        i64::try_from(seq).unwrap_or(i64::MAX),
        kind,
    ))
}

fn idea(board: &mut Board, card: &str) {
    apply(
        board,
        card,
        1,
        EventKind::IdeaCaptured { title: card.into() },
    )
    .expect("idea");
}

fn spec(paths: &[&str]) -> EventKind {
    EventKind::SpecApproved {
        spec_ref: "openspec/changes/x".into(),
        size: TaskSize::S,
        touched_paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    }
}

fn started() -> EventKind {
    EventKind::AgentStarted {
        family: ModelFamily::Anthropic,
        workspace: Workspace::Worktree { path: "/w".into() },
        branch: "jarvis/x".into(),
    }
}

fn in_lane(board: &Board, lane: Lane, card: &str) -> bool {
    board
        .lanes(0)
        .get(&lane)
        .is_some_and(|cards| cards.iter().any(|item| item.id == card))
}

#[test]
fn card_archived_hides_the_card_from_its_lane_and_keeps_that_lane() {
    let mut board = Board::default();
    idea(&mut board, "keep");
    apply(
        &mut board,
        "keep",
        2,
        EventKind::CardArchived {
            reason: "clutter".into(),
        },
    )
    .expect("archive");

    assert!(!in_lane(&board, Lane::Ideas, "keep"));
    assert_eq!(Lane::ALL.len(), 12);
    let archived = board.archive();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].id, "keep");
    assert_eq!(archived[0].lane, Lane::Ideas);
    assert!(archived[0].archived);
    assert_eq!(archived[0].archive_reason.as_deref(), Some("clutter"));
    assert!(board.rejected.is_empty());
}

#[test]
fn card_restored_returns_the_card_to_the_same_lane() {
    let mut board = Board::default();
    idea(&mut board, "keep");
    apply(
        &mut board,
        "keep",
        2,
        EventKind::CardArchived {
            reason: "clutter".into(),
        },
    )
    .unwrap();
    apply(&mut board, "keep", 3, EventKind::CardRestored).expect("restore");

    assert!(in_lane(&board, Lane::Ideas, "keep"));
    assert!(board.archive().is_empty());
    let card = &board.cards["keep"];
    assert!(!card.archived);
    assert!(card.archive_reason.is_none());
    assert_eq!(card.lane, Lane::Ideas);
    assert_eq!(card.title, "keep");
}

#[test]
fn card_archived_is_accepted_on_learned_and_dropped() {
    let mut learned = Board::default();
    drive_to_learned(&mut learned, "done");
    assert_eq!(learned.cards["done"].lane, Lane::Learned);
    apply(
        &mut learned,
        "done",
        13,
        EventKind::CardArchived {
            reason: "filed".into(),
        },
    )
    .expect("archive learned");
    assert_eq!(learned.cards["done"].lane, Lane::Learned);
    assert!(!in_lane(&learned, Lane::Learned, "done"));
    assert_eq!(learned.archive()[0].id, "done");

    let dropped = apply(
        &mut learned,
        "done",
        14,
        EventKind::Dropped {
            reason: "no".into(),
        },
    );
    assert_eq!(
        dropped,
        Err(Rejection::IllegalTransition {
            from: Lane::Learned,
            event: "dropped".into(),
        })
    );
    apply(&mut learned, "done", 14, EventKind::CardRestored).expect("restore learned");
    assert_eq!(learned.cards["done"].lane, Lane::Learned);
    assert!(in_lane(&learned, Lane::Learned, "done"));
    let still_terminal = apply(
        &mut learned,
        "done",
        15,
        EventKind::Dropped {
            reason: "no".into(),
        },
    );
    assert!(matches!(
        still_terminal,
        Err(Rejection::IllegalTransition { .. })
    ));

    let mut dropped_board = Board::default();
    idea(&mut dropped_board, "gone");
    apply(
        &mut dropped_board,
        "gone",
        2,
        EventKind::Dropped {
            reason: "no".into(),
        },
    )
    .unwrap();
    apply(
        &mut dropped_board,
        "gone",
        3,
        EventKind::CardArchived {
            reason: "clutter".into(),
        },
    )
    .expect("archive dropped");
    assert_eq!(dropped_board.cards["gone"].lane, Lane::Dropped);
    assert!(!in_lane(&dropped_board, Lane::Dropped, "gone"));
    let unblocked = apply(&mut dropped_board, "gone", 4, EventKind::Unblocked);
    assert!(matches!(
        unblocked,
        Err(Rejection::IllegalTransition { .. })
    ));
    apply(&mut dropped_board, "gone", 4, EventKind::CardRestored).unwrap();
    assert!(in_lane(&dropped_board, Lane::Dropped, "gone"));
    let still = apply(&mut dropped_board, "gone", 5, EventKind::Unblocked);
    assert!(matches!(still, Err(Rejection::IllegalTransition { .. })));
}

#[test]
fn a_second_archive_and_a_restore_of_an_active_card_are_illegal_transitions() {
    let mut board = Board::default();
    idea(&mut board, "keep");
    let early = apply(&mut board, "keep", 2, EventKind::CardRestored);
    assert_eq!(
        early,
        Err(Rejection::IllegalTransition {
            from: Lane::Ideas,
            event: "card_restored".into(),
        })
    );
    assert!(in_lane(&board, Lane::Ideas, "keep"));

    apply(
        &mut board,
        "keep",
        2,
        EventKind::CardArchived {
            reason: "clutter".into(),
        },
    )
    .unwrap();
    let again = apply(
        &mut board,
        "keep",
        3,
        EventKind::CardArchived {
            reason: "again".into(),
        },
    );
    assert_eq!(
        again,
        Err(Rejection::IllegalTransition {
            from: Lane::Ideas,
            event: "card_archived".into(),
        })
    );
    assert_eq!(
        board.cards["keep"].archive_reason.as_deref(),
        Some("clutter")
    );
    assert_eq!(board.archive().len(), 1);

    let duplicate = apply(
        &mut board,
        "keep",
        3,
        EventKind::IdeaCaptured {
            title: "other".into(),
        },
    );
    assert_eq!(duplicate, Err(Rejection::DuplicateIdea));
    assert_eq!(board.cards["keep"].title, "keep");
    assert!(board.cards["keep"].archived);

    let missing = apply(
        &mut board,
        "nope",
        1,
        EventKind::CardArchived {
            reason: "missing".into(),
        },
    );
    assert_eq!(missing, Err(Rejection::UnknownCard));

    let mut stale = Board::default();
    apply(
        &mut stale,
        "keep",
        5,
        EventKind::IdeaCaptured {
            title: "keep".into(),
        },
    )
    .unwrap();
    let old = apply(
        &mut stale,
        "keep",
        4,
        EventKind::CardArchived {
            reason: "late".into(),
        },
    );
    assert_eq!(old, Err(Rejection::OutOfOrder { got: 4, last: 5 }));
    assert!(!stale.cards["keep"].archived);
}

#[test]
fn events_while_a_card_is_archived_are_illegal_until_restore() {
    let mut board = Board::default();
    idea(&mut board, "work");
    apply(&mut board, "work", 2, spec(&[])).unwrap();
    apply(&mut board, "work", 3, EventKind::TaskReady).unwrap();
    apply(&mut board, "work", 4, started()).unwrap();
    assert_eq!(board.cards["work"].lane, Lane::Working);
    apply(
        &mut board,
        "work",
        5,
        EventKind::CardArchived {
            reason: "pause".into(),
        },
    )
    .unwrap();

    let finished = apply(&mut board, "work", 6, EventKind::AgentFinished);
    assert_eq!(
        finished,
        Err(Rejection::IllegalTransition {
            from: Lane::Working,
            event: "agent_finished".into(),
        })
    );
    assert_eq!(board.cards["work"].lane, Lane::Working);
    assert!(board.cards["work"].archived);

    apply(&mut board, "work", 6, EventKind::CardRestored).unwrap();
    apply(&mut board, "work", 7, EventKind::AgentFinished).expect("finish after restore");
    assert_eq!(board.cards["work"].lane, Lane::Review);
    assert!(!board.cards["work"].archived);
}

#[test]
fn an_archived_card_does_not_count_as_an_open_overlap() {
    let mut board = Board::default();
    idea(&mut board, "a");
    apply(&mut board, "a", 2, spec(&["src/lib.rs"])).unwrap();
    apply(&mut board, "a", 3, EventKind::TaskReady).unwrap();
    idea(&mut board, "b");
    apply(&mut board, "b", 2, spec(&["src/lib.rs"])).unwrap();
    apply(&mut board, "b", 3, EventKind::TaskReady).unwrap();

    assert_eq!(
        board.intel()["a"].conflict.level,
        ConflictLevel::Risk,
        "two open cards that share a file"
    );
    apply(
        &mut board,
        "b",
        4,
        EventKind::CardArchived {
            reason: "pause".into(),
        },
    )
    .unwrap();
    assert_eq!(board.intel()["a"].conflict.level, ConflictLevel::Clear);
    assert!(board.intel()["a"].conflict.overlaps.is_empty());
    assert_eq!(board.intel()["b"].conflict.level, ConflictLevel::Clear);
    assert!(!in_lane(&board, Lane::Ready, "b"));
}

#[test]
fn replay_of_archive_then_restore_matches_the_lane_of_a_card_that_was_never_archived() {
    let mut once = Board::default();
    idea(&mut once, "keep");

    let mut replay = Board::default();
    replay.apply_all(&[
        envelope(
            "keep",
            1,
            1,
            EventKind::IdeaCaptured {
                title: "keep".into(),
            },
        ),
        envelope(
            "keep",
            2,
            2,
            EventKind::CardArchived {
                reason: "clutter".into(),
            },
        ),
        envelope("keep", 3, 3, EventKind::CardRestored),
    ]);

    assert!(replay.rejected.is_empty(), "{:?}", replay.rejected);
    assert_eq!(replay.cards["keep"].lane, once.cards["keep"].lane);
    assert_eq!(replay.cards["keep"].title, once.cards["keep"].title);
    assert_eq!(replay.cards["keep"].archived, once.cards["keep"].archived);
    assert_eq!(
        replay.cards["keep"].archive_reason,
        once.cards["keep"].archive_reason
    );
    assert!(replay.archive().is_empty());
    assert!(in_lane(&replay, Lane::Ideas, "keep"));
}

#[test]
fn archive_is_not_a_thirteenth_lane_and_the_canvas_uses_the_lane_projection() {
    let mut board = Board::default();
    idea(&mut board, "keep");
    apply(
        &mut board,
        "keep",
        2,
        EventKind::CardArchived {
            reason: "clutter".into(),
        },
    )
    .unwrap();
    assert_eq!(Lane::ALL.len(), 12);
    let canvas = jarvis_board::canvas::project(&board, 0);
    assert_eq!(canvas.stages.len(), 12);
    let ideas = canvas
        .stages
        .iter()
        .find(|stage| stage.id == Lane::Ideas)
        .expect("ideas stage");
    assert!(ideas.cards.is_empty());
}

fn drive_to_learned(board: &mut Board, card: &str) {
    let steps = [
        EventKind::IdeaCaptured { title: card.into() },
        spec(&[]),
        EventKind::TaskReady,
        started(),
        EventKind::AgentFinished,
        EventKind::ReviewVerdict {
            family: ModelFamily::OpenAi,
            passed: true,
            head_sha: "abc".into(),
        },
        EventKind::QaResult {
            passed: true,
            evidence: "qa/run".into(),
        },
        EventKind::CiResult { passed: true },
        EventKind::MergeApproved { by: "tony".into() },
        EventKind::Merged { sha: "def".into() },
        EventKind::Deployed { env: "prod".into() },
        EventKind::LessonCaptured {
            lesson_id: "L-1".into(),
        },
    ];
    for (index, kind) in steps.into_iter().enumerate() {
        let seq = u64::try_from(index + 1).unwrap();
        apply(board, card, seq, kind).unwrap_or_else(|err| panic!("step {seq}: {err:?}"));
    }
}
