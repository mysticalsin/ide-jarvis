//! Voice channel stub: board hook, control hook, and palette mapping.
//!
//! Nothing here opens a socket or presents a live voice session as running.

use jarvis_voice::channel::{
    door_of, needs_you_sentence, palette, BoardHook, BoardSnapshot, Door, HearKind, StubControl,
    TranscriptRole, VoiceCard, VoiceChannel, MOCK_LABEL,
};
use jarvis_voice::{resolve_json, VoicePipeline, VoiceProvider, LOCAL_MODEL};

fn pty_pool() -> VoiceCard {
    VoiceCard {
        id: "pty-pool".into(),
        title: "PTY pool".into(),
        agent_id: Some("devon-2".into()),
        lane: "needs_you".into(),
        ask: "permission: run docker compose up".into(),
    }
}

fn working_card() -> VoiceCard {
    VoiceCard {
        id: "auth-fix".into(),
        title: "Auth fix".into(),
        agent_id: Some("devon".into()),
        lane: "working".into(),
        ask: String::new(),
    }
}

fn board_with(cards: Vec<VoiceCard>) -> BoardSnapshot {
    BoardSnapshot { cards }
}

fn needs_board() -> BoardSnapshot {
    board_with(vec![pty_pool(), working_card()])
}

/// FR-14.3: a Needs-you card is one sentence naming the card, the agent, and the ask.
#[test]
fn needs_you_announcement_names_card_agent_and_ask_in_one_sentence() {
    let card = pty_pool();
    let sentence = needs_you_sentence(&card);
    assert_eq!(
        sentence,
        "Card PTY pool, agent devon-2, is asking: permission: run docker compose up."
    );
    assert_eq!(sentence.matches('.').count(), 1, "{sentence}");
    assert!(sentence.contains("PTY pool"));
    assert!(sentence.contains("devon-2"));
    assert!(sentence.contains("permission: run docker compose up"));

    let mut channel = VoiceChannel::open();
    let board = needs_board();
    let spoken = channel.announce("voice", &board);
    assert_eq!(spoken, vec![sentence.clone()]);
    let again = channel.announce("voice", &board);
    assert!(again.is_empty(), "the same ask is not announced twice");

    let status = channel.status();
    assert_eq!(status.label, MOCK_LABEL);
    assert!(!status.live);
    assert!(status
        .transcript
        .iter()
        .all(|line| line.label == MOCK_LABEL));
    assert_eq!(status.transcript[0].text, sentence);
}

/// FR-14.3: voice notifications off does not speak a Needs-you card.
#[test]
fn voice_notifications_off_does_not_announce() {
    let mut channel = VoiceChannel::open();
    channel.set_notifications(false);
    let spoken = channel.announce("voice", &needs_board());
    assert!(spoken.is_empty());
    assert!(channel.status().transcript.is_empty());
}

/// "Jarvis, what needs me?" lists Needs-you cards through the board hook.
#[test]
fn what_needs_me_lists_needs_you_cards_and_leaves_the_control_log_empty() {
    let mut channel = VoiceChannel::open();
    let board = needs_board();
    let heard = channel.hear("Jarvis, what needs me?", &board);
    assert!(!heard.live());
    assert!(!heard.executed());
    assert_eq!(heard.label(), MOCK_LABEL);
    assert_eq!(heard.kind.hook(), "board");
    assert_eq!(heard.kind.command_id(), Some("board.needs_you"));
    let HearKind::Listed { sentences } = &heard.kind else {
        panic!("{:?}", heard.kind);
    };
    assert_eq!(sentences.len(), 1);
    assert!(sentences[0].contains("PTY pool"));
    assert!(sentences[0].contains("devon-2"));
    assert!(sentences[0].contains("docker compose up"));
    assert!(channel.control().requests().is_empty());

    let empty = BoardSnapshot::default();
    let none = channel.hear("what is waiting", &empty);
    let HearKind::Listed { sentences } = none.kind else {
        panic!("{:?}", none.kind);
    };
    assert_eq!(sentences, vec!["Nothing needs you.".to_owned()]);
}

/// FR-14.2: spoken requests use the same command ids as the palette.
#[test]
fn spoken_requests_use_palette_command_ids() {
    let ids: Vec<&str> = palette().iter().map(|command| command.id).collect();
    for id in [
        "idea",
        "spec",
        "ready",
        "drop",
        "board.needs_you",
        "board.answer",
        "merge",
        "deploy",
        "delete",
    ] {
        assert!(ids.contains(&id), "{id} missing from the palette");
    }
    assert_eq!(door_of("merge"), Some(Door::OneWay));
    assert_eq!(door_of("deploy"), Some(Door::OneWay));
    assert_eq!(door_of("delete"), Some(Door::OneWay));
    assert_eq!(door_of("board.answer"), Some(Door::Confirm));
    assert_eq!(door_of("idea"), Some(Door::Palette));

    let board = needs_board();
    let cases = [
        ("Jarvis, what needs me?", "board.needs_you"),
        ("approve the docker request on PTY pool", "board.answer"),
        ("merge pty-pool", "merge"),
        ("deploy pty-pool", "deploy"),
        ("delete pty-pool", "delete"),
        ("drop pty-pool", "drop"),
        ("mark pty-pool ready", "ready"),
        ("approve spec on pty-pool", "spec"),
        ("capture idea voice channel stub", "idea"),
    ];
    for (utterance, command_id) in cases {
        let mut channel = VoiceChannel::open();
        let heard = channel.hear(utterance, &board);
        assert_eq!(heard.kind.command_id(), Some(command_id), "{utterance}");
        assert!(
            palette().iter().any(|command| command.id == command_id),
            "{command_id}"
        );
        assert!(!heard.executed(), "{utterance}");
        assert!(!heard.live(), "{utterance}");
    }
}

/// "approve the docker request on PTY pool" reads the action back and does not run it.
#[test]
fn approve_docker_request_on_pty_pool_requires_confirmation_and_does_not_execute() {
    let mut channel = VoiceChannel::open();
    let board = needs_board();
    let heard = channel.hear("approve the docker request on PTY pool", &board);
    assert!(!heard.executed());
    assert_eq!(heard.kind.hook(), "control");
    let HearKind::ConfirmationRequired {
        command_id,
        card_id,
        readback,
    } = &heard.kind
    else {
        panic!("{:?}", heard.kind);
    };
    assert_eq!(command_id, "board.answer");
    assert_eq!(card_id.as_deref(), Some("pty-pool"));
    assert!(readback.starts_with("Approve "));
    assert!(readback.contains("permission: run docker compose up"));
    assert!(readback.contains("PTY pool"));
    assert!(readback.contains("pty-pool"));
    assert!(channel.control().requests().is_empty());

    let confirmed = channel.hear("yes", &board);
    assert!(!confirmed.executed());
    assert!(!confirmed.live());
    let HearKind::Recorded {
        command_id, detail, ..
    } = &confirmed.kind
    else {
        panic!("{:?}", confirmed.kind);
    };
    assert_eq!(command_id, "board.answer");
    assert!(detail.contains("MOCK"));
    assert!(detail.contains("The board was not changed."));
    let requests = channel.control().requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].confirmed);
    assert_eq!(requests[0].command_id, "board.answer");
    assert_eq!(requests[0].card_id.as_deref(), Some("pty-pool"));
    assert_eq!(requests[0].detail, "approve");
}

/// FR-14.4: merge, deploy, and delete are read back and are not executed.
#[test]
fn merge_deploy_and_delete_require_readback_and_do_not_execute() {
    for (utterance, command_id, readback_prefix) in [
        ("merge pty-pool", "merge", "Merge "),
        ("deploy the pty-pool card", "deploy", "Deploy "),
        ("delete pty-pool", "delete", "Delete "),
    ] {
        let mut channel = VoiceChannel::open();
        let board = needs_board();
        let heard = channel.hear(utterance, &board);
        let HearKind::ConfirmationRequired {
            command_id: got,
            readback,
            ..
        } = &heard.kind
        else {
            panic!("{utterance}: {:?}", heard.kind);
        };
        assert_eq!(got, command_id);
        assert!(readback.starts_with(readback_prefix), "{readback}");
        assert!(channel.control().requests().is_empty(), "{utterance}");
        assert!(!heard.executed());

        let confirmed = channel.hear("confirm", &board);
        assert!(!confirmed.executed());
        let HearKind::Recorded { detail, .. } = &confirmed.kind else {
            panic!("{utterance}: {:?}", confirmed.kind);
        };
        assert!(detail.contains("The board was not changed."));
        assert_eq!(channel.control().requests().len(), 1);
        assert!(!channel.control().requests()[0].detail.is_empty());
    }
}

/// A no after the readback records nothing.
#[test]
fn cancelling_a_readback_does_not_record_the_control_request() {
    let mut channel = VoiceChannel::open();
    let board = needs_board();
    let heard = channel.hear("deny pty-pool", &board);
    assert!(matches!(heard.kind, HearKind::ConfirmationRequired { .. }));
    let cancelled = channel.hear("no", &board);
    assert!(matches!(cancelled.kind, HearKind::Cancelled));
    assert!(channel.control().requests().is_empty());
    assert!(channel.status().pending.is_none());
    assert!(!cancelled.executed());
}

/// Yes with nothing pending does not invent a command.
#[test]
fn yes_without_a_pending_readback_records_nothing() {
    let mut channel = VoiceChannel::open();
    let heard = channel.hear("yes", &BoardSnapshot::default());
    assert!(matches!(heard.kind, HearKind::Unmapped { .. }));
    assert!(channel.control().requests().is_empty());
}

/// An answer aimed at a card that is not in Needs you is not submitted.
#[test]
fn answering_a_card_outside_needs_you_is_not_submitted() {
    let mut channel = VoiceChannel::open();
    let heard = channel.hear("approve auth-fix", &needs_board());
    let HearKind::Unmapped { detail } = &heard.kind else {
        panic!("{:?}", heard.kind);
    };
    assert!(detail.contains("auth-fix"));
    assert!(detail.contains("Needs you"));
    assert!(channel.control().requests().is_empty());
}

/// Two cards that share the ask are not guessed.
#[test]
fn two_matching_cards_are_ambiguous() {
    let mut channel = VoiceChannel::open();
    let board = board_with(vec![
        pty_pool(),
        VoiceCard {
            id: "other-pool".into(),
            title: "Other pool".into(),
            agent_id: Some("vera".into()),
            lane: "needs_you".into(),
            ask: "permission: run docker compose up".into(),
        },
    ]);
    let heard = channel.hear("approve the docker request", &board);
    let HearKind::Ambiguous { card_ids } = &heard.kind else {
        panic!("{:?}", heard.kind);
    };
    assert_eq!(
        card_ids,
        &vec!["pty-pool".to_owned(), "other-pool".to_owned()]
    );
    assert!(channel.control().requests().is_empty());
}

/// Barge-in stops the stub playback flag and does not claim a measured audio cutoff.
#[test]
fn barge_in_stops_playback_without_a_live_session() {
    let mut channel = VoiceChannel::open();
    let _ = channel.hear("Jarvis, what needs me?", &needs_board());
    assert!(channel.status().playing);
    let heard = channel.hear("interrupt", &needs_board());
    assert!(matches!(heard.kind, HearKind::BargeIn));
    assert!(!heard.live());
    assert!(!channel.status().playing);
    let line = channel
        .status()
        .transcript
        .last()
        .expect("barge-in line")
        .clone();
    assert_eq!(line.label, MOCK_LABEL);
    assert_eq!(line.role, TranscriptRole::Jarvis);
    assert!(line.text.contains("No audio session was open"));
    assert!(!line.text.contains("300"));
}

/// Every transcript line is labeled MOCK. The channel stays not live after speech-to-speech config.
#[test]
fn transcript_is_mock_and_session_stays_closed_for_every_pipeline() {
    let mut channel = VoiceChannel::open();
    let _ = channel.hear("capture idea voice channel stub", &BoardSnapshot::default());
    let status = channel.status();
    assert!(!status.live);
    assert!(status
        .transcript
        .iter()
        .all(|line| line.label == MOCK_LABEL));
    assert!(status
        .transcript
        .iter()
        .any(|line| line.role == TranscriptRole::Control));

    for json in [
        r#"{"pipeline":"local"}"#,
        r#"{"pipeline":"cascade"}"#,
        r#"{"pipeline":"speech_to_speech","model":"gpt-realtime-2"}"#,
        r#"{"pipeline":"speech_to_speech","model":"gemini-3.8-live"}"#,
        r#"{"pipeline":"speech_to_speech","model":"elevenagents"}"#,
    ] {
        let opened = resolve_json(json).expect(json);
        assert!(!opened.model_id().is_empty(), "{json}");
        assert!(!channel.status().live);
    }
    let local = resolve_json(r#"{"pipeline":"local"}"#).unwrap();
    assert_eq!(local.pipeline(), VoicePipeline::Local);
    assert_eq!(local.model_id(), LOCAL_MODEL);
    assert!(!local.audio_leaves_machine());
    assert!(!channel.status().live);
}

/// The stub control hook refuses an unconfirmed one-way door.
#[test]
fn stub_control_refuses_an_unconfirmed_one_way_door() {
    let mut control = StubControl::default();
    let ack = jarvis_voice::channel::ControlHook::submit(
        &mut control,
        &jarvis_voice::channel::ControlRequest {
            command_id: "merge".into(),
            card_id: Some("pty-pool".into()),
            detail: "merge".into(),
            confirmed: false,
        },
    );
    assert_eq!(ack.label, MOCK_LABEL);
    assert!(!ack.accepted);
    assert!(!ack.executed);
    assert!(control.requests().is_empty());
}

/// Palette capture is recorded and still does not claim the board changed.
#[test]
fn capture_idea_is_recorded_on_the_control_hook_without_changing_a_board() {
    let mut channel = VoiceChannel::open();
    let before = needs_board();
    let heard = channel.hear("capture idea voice channel stub", &before);
    let HearKind::Recorded {
        command_id, detail, ..
    } = &heard.kind
    else {
        panic!("{:?}", heard.kind);
    };
    assert_eq!(command_id, "idea");
    assert!(detail.contains("The board was not changed."));
    assert_eq!(before.cards(), needs_board().cards());
    assert_eq!(channel.control().requests()[0].detail, "voice channel stub");
}
