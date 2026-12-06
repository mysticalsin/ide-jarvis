//! US-009 acceptance tests.
//!
//! Each test drives a real PTY through [`PtyManager`]. The reader thread feeds
//! the same detector the daemon uses; these tests only observe the flag and
//! the [`EventKind`] channel.

use std::ffi::OsString;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use jarvis_pty::{
    EventKind, PtyManager, SessionEvents, SessionId, SessionLabel, SessionOwner, Size, SpawnRequest,
};

/// Lines covering `(?i)(\[y/n\]|\(y/n\)|password:|continue\?|press enter)`.
/// Each one is mixed case.
const PROMPTS: [&str; 5] = [
    "Overwrite? [Y/n]",
    "Proceed (Y/n)",
    "Password:",
    "Continue?",
    "Press Enter",
];

/// Given output ending with a line matching the case-insensitive regex `(\[y/n\]|\(y/n\)|password:|continue\?|press enter)`, When 500 ms pass with no new output, Then the session emits `agent_needs_input` with that line as reason (agent-owned sessions only).
#[test]
fn given_output_ending_with_a_line_matching_yn_password_continue_or_press_enter_when_500_ms_pass_with_no_new_output_then_the_session_emits_agent_needs_input_with_that_line_as_reason(
) {
    let manager = PtyManager::new();
    // Spawn the ordinary session first so it has been quiet for the whole
    // prompt wait. It must not raise the flag or emit a board event.
    let plain_started = Instant::now();
    let plain = spawn_line(&manager, SessionOwner::Agent, "build finished", false);
    let plain_events = manager.events(&plain).expect("plain event channel");

    let mut prompts = Vec::new();
    for line in PROMPTS {
        let started = Instant::now();
        let id = spawn_line(&manager, SessionOwner::Agent, line, false);
        let events = manager.events(&id).expect("event channel");
        prompts.push(Opened {
            line,
            id,
            events,
            started,
        });
    }

    for opened in &prompts {
        let event = recv_event(&opened.events, opened.line);
        assert_eq!(
            event,
            EventKind::AgentNeedsInput {
                reason: opened.line.to_string(),
            },
            "reason must be the matching line"
        );
        assert!(
            manager.needs_input(&opened.id).expect("flag"),
            "{}: flag not set",
            opened.line
        );
        let quiet = manager
            .needs_input_quiet(&opened.id)
            .expect("quiet lookup")
            .unwrap_or_else(|| panic!("{}: quiet interval was not recorded", opened.line));
        assert!(
            quiet >= Duration::from_millis(500),
            "{}: flag raised after {quiet:?}, wanted at least 500ms of silence",
            opened.line
        );
        assert!(
            opened.started.elapsed() >= Duration::from_millis(500),
            "{}: event arrived in {:?}",
            opened.line,
            opened.started.elapsed()
        );
        assert_channel_empty(&opened.events, opened.line);
    }

    assert!(
        !manager.needs_input(&plain).expect("plain flag"),
        "ordinary output must not raise the flag"
    );
    assert!(manager
        .needs_input_quiet(&plain)
        .expect("plain quiet")
        .is_none());
    assert_channel_empty(&plain_events, "build finished");
    assert!(
        plain_started.elapsed() >= Duration::from_millis(500),
        "the non-matching session was checked before 500ms had passed"
    );
}

/// Given a human-owned session, When the same output appears, Then only a UI flag is set and no board event is emitted.
#[test]
fn given_a_human_owned_session_when_the_same_output_appears_then_only_a_ui_flag_is_set_and_no_board_event_is_emitted(
) {
    let manager = PtyManager::new();
    let mut opened = Vec::new();
    for line in PROMPTS {
        let started = Instant::now();
        let id = spawn_line(&manager, SessionOwner::Human, line, false);
        let events = manager.events(&id).expect("event channel");
        opened.push((line, id, events, started));
    }

    for (line, id, events, started) in &opened {
        wait_for_flag(&manager, id, line);
        assert!(manager.needs_input(id).expect("flag"), "{line}");
        let quiet = manager
            .needs_input_quiet(id)
            .expect("quiet lookup")
            .unwrap_or_else(|| panic!("{line}: quiet interval was not recorded"));
        assert!(
            quiet >= Duration::from_millis(500),
            "{line}: flag raised after {quiet:?}"
        );
        assert!(
            started.elapsed() >= Duration::from_millis(500),
            "{line}: flag appeared in {:?}",
            started.elapsed()
        );
        assert_channel_empty(events, line);
    }
}

/// Given new output after the flag, Then the flag clears and `agent_resumed` is emitted for agent-owned sessions.
/// Human-owned sessions clear the flag and emit no event.
#[test]
fn given_new_output_after_the_flag_then_the_flag_clears_and_agent_resumed_is_emitted_for_agent_owned_sessions(
) {
    let manager = PtyManager::new();
    let line = "Continue?";

    let agent_started = Instant::now();
    let agent = spawn_line(&manager, SessionOwner::Agent, line, true);
    let agent_events = manager.events(&agent).expect("agent events");
    let event = recv_event(&agent_events, line);
    assert_eq!(
        event,
        EventKind::AgentNeedsInput {
            reason: line.to_string(),
        }
    );
    assert!(manager.needs_input(&agent).expect("agent flag"));
    assert!(agent_started.elapsed() >= Duration::from_millis(500));
    let quiet = manager
        .needs_input_quiet(&agent)
        .expect("agent quiet")
        .expect("agent quiet recorded");
    assert!(quiet >= Duration::from_millis(500), "{quiet:?}");

    manager
        .write(&agent, b"proceeding\n")
        .expect("write to agent session");
    let resumed = agent_events
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|err| panic!("agent_resumed: {err}"));
    assert_eq!(resumed, EventKind::AgentResumed);
    assert!(
        !manager.needs_input(&agent).expect("agent flag cleared"),
        "agent flag still set"
    );
    assert!(manager
        .needs_input_quiet(&agent)
        .expect("agent quiet cleared")
        .is_none());
    assert_channel_empty(&agent_events, "agent after resume");

    let human = spawn_line(&manager, SessionOwner::Human, line, true);
    let human_events = manager.events(&human).expect("human events");
    wait_for_flag(&manager, &human, line);
    assert!(manager.needs_input(&human).expect("human flag"));
    assert_channel_empty(&human_events, "human flagged");

    manager
        .write(&human, b"proceeding\n")
        .expect("write to human session");
    wait_until_clear(&manager, &human, line);
    assert!(!manager.needs_input(&human).expect("human flag cleared"));
    assert_channel_empty(&human_events, "human cleared");
}

struct Opened {
    line: &'static str,
    id: SessionId,
    events: SessionEvents,
    started: Instant,
}

fn spawn_line(manager: &PtyManager, owner: SessionOwner, line: &str, reply: bool) -> SessionId {
    assert!(
        !line.contains('\''),
        "test line must stay literal inside single quotes"
    );
    let script = if reply {
        format!("printf '%s\\n' '{line}'; IFS= read -r reply; printf '%s\\n' \"$reply\"; sleep 60")
    } else {
        format!("printf '%s\\n' '{line}'; sleep 60")
    };
    manager
        .spawn(SpawnRequest {
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            program: OsString::from("sh"),
            args: vec![OsString::from("-c"), OsString::from(script)],
            size: Size { cols: 80, rows: 24 },
            owner,
            label: SessionLabel::blank(),
        })
        .unwrap_or_else(|err| panic!("spawn {line}: {err}"))
}

fn recv_event(events: &SessionEvents, line: &str) -> EventKind {
    events
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|err| panic!("{line}: {err}"))
}

fn wait_for_flag(manager: &PtyManager, id: &SessionId, line: &str) {
    let start = Instant::now();
    while !manager
        .needs_input(id)
        .unwrap_or_else(|err| panic!("{line}: {err}"))
    {
        if start.elapsed() > Duration::from_secs(2) {
            panic!("{line}: UI flag was not set within 2s");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_until_clear(manager: &PtyManager, id: &SessionId, line: &str) {
    let start = Instant::now();
    while manager
        .needs_input(id)
        .unwrap_or_else(|err| panic!("{line}: {err}"))
    {
        if start.elapsed() > Duration::from_secs(2) {
            panic!("{line}: UI flag stayed set after new output");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn assert_channel_empty(events: &SessionEvents, line: &str) {
    match events.try_recv() {
        Err(TryRecvError::Empty) => {}
        other => panic!("{line}: expected an empty event channel, got {other:?}"),
    }
}
