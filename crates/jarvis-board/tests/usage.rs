//! Acceptance tests for the cost and token telemetry projection.
//!
//! Each test name is a criterion. Samples labeled `MOCK` fold onto the card
//! and into per-call, per-agent, per-project, and per-day totals. The lane
//! does not move. A sample with any other label adds nothing.

use jarvis_board::{fold_usage, utc_day, Board, Lane, Rejection, UsageTotals};
use jarvis_events::{Correlation, Envelope, EventKind, MOCK_LABEL};

fn envelope(
    id: &str,
    seq: u64,
    ts_ms: i64,
    card_id: &str,
    agent_id: Option<&str>,
    project_id: &str,
    kind: EventKind,
) -> Envelope {
    Envelope {
        id: id.into(),
        seq,
        ts_ms,
        corr: Correlation {
            org_id: "local".into(),
            project_id: project_id.into(),
            card_id: card_id.into(),
            agent_id: agent_id.map(str::to_owned),
            ..Correlation::default()
        },
        kind,
    }
}

fn idea(id: &str, seq: u64, card_id: &str) -> Envelope {
    envelope(
        id,
        seq,
        1_700_000_000_000,
        card_id,
        None,
        "costlab",
        EventKind::IdeaCaptured {
            title: card_id.into(),
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn usage(
    id: &str,
    seq: u64,
    ts_ms: i64,
    card_id: &str,
    agent_id: Option<&str>,
    project_id: &str,
    label: &str,
    call_id: &str,
    input_tokens: u64,
    output_tokens: u64,
    cost_micro_usd: u64,
) -> Envelope {
    envelope(
        id,
        seq,
        ts_ms,
        card_id,
        agent_id,
        project_id,
        EventKind::UsageRecorded {
            label: label.into(),
            call_id: call_id.into(),
            model: "mock-model".into(),
            input_tokens,
            output_tokens,
            cost_micro_usd,
        },
    )
}

/// usage_recorded does not change the lane.
#[test]
fn usage_recorded_does_not_change_the_lane() {
    let mut board = Board::default();
    board.apply(&idea("i", 1, "card-a")).unwrap();
    board
        .apply(&usage(
            "u",
            2,
            1_700_000_000_000,
            "card-a",
            Some("devon"),
            "costlab",
            MOCK_LABEL,
            "call-1",
            100,
            40,
            250_000,
        ))
        .unwrap();
    let card = &board.cards["card-a"];
    assert_eq!(card.lane, Lane::Ideas);
    assert_eq!(card.history.len(), 1);
    assert_eq!(card.usage.calls, 1);
    assert_eq!(card.usage.label, MOCK_LABEL);
}

/// usage_recorded for an unknown card is rejected and creates nothing.
#[test]
fn usage_recorded_for_an_unknown_card_is_rejected() {
    let mut board = Board::default();
    let err = board
        .apply(&usage(
            "u",
            1,
            1_700_000_000_000,
            "missing",
            None,
            "costlab",
            MOCK_LABEL,
            "call-1",
            1,
            1,
            1,
        ))
        .unwrap_err();
    assert_eq!(err, Rejection::UnknownCard);
    assert!(board.cards.is_empty());
}

/// Repeated usage_recorded events sum tokens, cost, and call count on the card.
#[test]
fn usage_recorded_events_sum_tokens_cost_and_calls_on_the_card() {
    let mut board = Board::default();
    board.apply(&idea("i", 1, "card-a")).unwrap();
    board
        .apply(&usage(
            "u1",
            2,
            1_700_000_000_000,
            "card-a",
            Some("devon"),
            "costlab",
            MOCK_LABEL,
            "call-1",
            100,
            40,
            250_000,
        ))
        .unwrap();
    board
        .apply(&usage(
            "u2",
            3,
            1_700_086_400_000,
            "card-a",
            Some("devon"),
            "costlab",
            MOCK_LABEL,
            "call-1",
            10,
            0,
            10_000,
        ))
        .unwrap();
    let card = &board.cards["card-a"];
    assert_eq!(card.lane, Lane::Ideas);
    assert_eq!(card.usage.calls, 2);
    assert_eq!(card.usage.input_tokens, 110);
    assert_eq!(card.usage.output_tokens, 40);
    assert_eq!(card.usage.cost_micro_usd, 260_000);
    assert_eq!(card.usage.label, MOCK_LABEL);

    let stale = usage(
        "stale",
        3,
        1_700_086_400_000,
        "card-a",
        Some("devon"),
        "costlab",
        MOCK_LABEL,
        "call-again",
        5,
        5,
        5,
    );
    assert_eq!(
        board.apply(&stale).unwrap_err(),
        Rejection::OutOfOrder { got: 3, last: 3 }
    );
    assert_eq!(board.cards["card-a"].usage.calls, 2);

    let mut saturated = UsageTotals::default();
    saturated.add(u64::MAX, 0, 0);
    saturated.add(1, 1, 1);
    assert_eq!(saturated.input_tokens, u64::MAX);
    assert_eq!(saturated.output_tokens, 1);
    assert_eq!(saturated.calls, 2);
    assert_eq!(saturated.label, MOCK_LABEL);
}

/// A usage event that is not labeled MOCK does not add to the card.
#[test]
fn a_usage_event_that_is_not_labeled_mock_does_not_add_to_the_card() {
    let mut board = Board::default();
    board.apply(&idea("i", 1, "card-a")).unwrap();
    let err = board
        .apply(&usage(
            "live",
            2,
            1_700_000_000_000,
            "card-a",
            Some("devon"),
            "costlab",
            "live",
            "call-live",
            9,
            9,
            9,
        ))
        .unwrap_err();
    assert_eq!(
        err,
        Rejection::IllegalTransition {
            from: Lane::Ideas,
            event: "usage_recorded".into(),
        }
    );
    let card = &board.cards["card-a"];
    assert!(card.usage.is_empty());
    assert_eq!(card.lane, Lane::Ideas);
    board
        .apply(&usage(
            "ok",
            3,
            1_700_000_000_000,
            "card-a",
            Some("devon"),
            "costlab",
            MOCK_LABEL,
            "call-ok",
            2,
            1,
            4,
        ))
        .unwrap();
    assert_eq!(board.cards["card-a"].usage.calls, 1);
    assert_eq!(board.cards["card-a"].usage.input_tokens, 2);
}

/// usage_recorded on a dropped card is an illegal transition and adds nothing.
#[test]
fn usage_recorded_on_a_dropped_card_is_an_illegal_transition() {
    let mut board = Board::default();
    board.apply(&idea("i", 1, "card-a")).unwrap();
    board
        .apply(&envelope(
            "d",
            2,
            1_700_000_000_000,
            "card-a",
            None,
            "costlab",
            EventKind::Dropped {
                reason: "stop".into(),
            },
        ))
        .unwrap();
    let err = board
        .apply(&usage(
            "u",
            3,
            1_700_000_000_000,
            "card-a",
            None,
            "costlab",
            MOCK_LABEL,
            "call-1",
            1,
            1,
            1,
        ))
        .unwrap_err();
    assert_eq!(
        err,
        Rejection::IllegalTransition {
            from: Lane::Dropped,
            event: "usage_recorded".into(),
        }
    );
    assert!(board.cards["card-a"].usage.is_empty());
    assert_eq!(board.cards["card-a"].lane, Lane::Dropped);
}

/// The fold totals MOCK usage per call, card, agent, project, and UTC day.
#[test]
fn usage_fold_totals_per_call_card_agent_project_and_utc_day() {
    assert_eq!(utc_day(0), "1970-01-01");
    assert_eq!(utc_day(-1), "1969-12-31");
    assert_eq!(utc_day(86_400_000), "1970-01-02");
    assert_eq!(utc_day(1_700_000_000_000), "2023-11-14");
    assert_eq!(utc_day(1_700_086_400_000), "2023-11-15");

    let events = vec![
        idea("idea-a", 1, "card-a"),
        usage(
            "call-a",
            2,
            1_700_000_000_000,
            "card-a",
            Some("devon"),
            "costlab",
            MOCK_LABEL,
            "same-call",
            100,
            40,
            250_000,
        ),
        usage(
            "call-b",
            3,
            1_700_086_400_000,
            "card-a",
            Some("devon"),
            "costlab",
            MOCK_LABEL,
            "same-call",
            10,
            0,
            10_000,
        ),
        usage(
            "call-c",
            2,
            1_700_000_000_000,
            "card-b",
            Some("ada"),
            "costlab",
            MOCK_LABEL,
            "other",
            3,
            1,
            7,
        ),
        usage(
            "live",
            4,
            1_700_000_000_000,
            "card-a",
            Some("devon"),
            "costlab",
            "live",
            "not-counted",
            50,
            50,
            50,
        ),
        usage(
            "none-agent",
            5,
            1_700_000_000_000,
            "card-a",
            None,
            "other-project",
            MOCK_LABEL,
            "solo",
            1,
            1,
            1,
        ),
    ];
    let fold = fold_usage(&events);
    assert_eq!(
        fold.calls.len(),
        4,
        "live is excluded; repeated call_id still counts"
    );
    assert_eq!(fold.calls["call-a"].input_tokens, 100);
    assert_eq!(fold.calls["call-b"].input_tokens, 10);
    assert!(!fold.calls.contains_key("live"));

    assert_eq!(fold.cards["card-a"].calls, 3);
    assert_eq!(fold.cards["card-a"].input_tokens, 111);
    assert_eq!(fold.cards["card-a"].output_tokens, 41);
    assert_eq!(fold.cards["card-a"].cost_micro_usd, 260_001);
    assert_eq!(fold.cards["card-b"].calls, 1);

    assert_eq!(fold.agents["devon"].calls, 2);
    assert_eq!(fold.agents["devon"].cost_micro_usd, 260_000);
    assert_eq!(fold.agents["ada"].input_tokens, 3);
    assert_eq!(fold.agents[""].calls, 1);

    assert_eq!(fold.projects["costlab"].calls, 3);
    assert_eq!(fold.projects["costlab"].input_tokens, 113);
    assert_eq!(fold.projects["other-project"].calls, 1);

    assert_eq!(fold.days["2023-11-14"].calls, 3);
    assert_eq!(fold.days["2023-11-14"].output_tokens, 42);
    assert_eq!(fold.days["2023-11-15"].calls, 1);
    assert_eq!(fold.days["2023-11-15"].input_tokens, 10);
}
