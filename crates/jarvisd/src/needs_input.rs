//! Map a PTY waiting-for-input heuristic onto the append-only event log.
//!
//! The PTY session never writes events. After an agent terminal is spawned,
//! this task reads [`jarvis_pty::SessionEvents`] and asks the board route to
//! append `agent_needs_input` or `agent_resumed`.
//!
//! A matching line that arrives while the card is still Ready is held in this
//! process until `agent_started` moves the card to Working. It is not stored
//! early, and it is not recorded as a rejected event. A prompt that clears
//! before that append is dropped: the board never shows a question that
//! already went away.
//!
//! This path does not start Claude Code. A missing `claude` binary still
//! returns 424 from card start. A stand-in process used in tests is not a
//! pass of US-011, US-014, or US-023.

use std::time::Duration;

use jarvis_events::EventKind;
use jarvis_pty::{SessionEvents, SessionId};

use crate::board_route::{self, PtyAppend};
use crate::start::pty_manager;

/// One agent terminal whose heuristic events belong on a card.
pub(crate) struct Watch {
    pub session: SessionId,
    pub org_id: String,
    pub project_id: String,
    pub card_id: String,
    pub agent_id: String,
}

/// Take the session's event channel and append legal kinds on a background thread.
pub(crate) fn watch(watch: Watch) {
    let events = match pty_manager().events(&watch.session) {
        Ok(events) => events,
        Err(err) => {
            eprintln!("pty needs-input channel: {err}");
            return;
        }
    };
    let name = format!("jarvis-pty-log-{}", watch.session.as_str());
    if let Err(err) = std::thread::Builder::new()
        .name(name)
        .spawn(move || pump(events, watch))
    {
        eprintln!("pty needs-input thread: {err}");
    }
}

fn pump(events: SessionEvents, watch: Watch) {
    let mut pending: Option<String> = None;
    let mut logged = false;
    loop {
        let wait = if pending.is_some() {
            Duration::from_millis(50)
        } else {
            Duration::from_secs(3600)
        };
        match events.recv_timeout(wait) {
            Ok(EventKind::AgentNeedsInput { reason }) => pending = Some(reason),
            Ok(EventKind::AgentResumed) => {
                if pending.take().is_none() {
                    record_resumed(&watch);
                }
            }
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                flush(&mut pending, &watch, &mut logged);
                break;
            }
        }
        flush(&mut pending, &watch, &mut logged);
    }
}

fn flush(pending: &mut Option<String>, watch: &Watch, logged: &mut bool) {
    let Some(reason) = pending.clone() else {
        return;
    };
    match board_route::append_pty_heuristic(
        &watch.org_id,
        &watch.project_id,
        &watch.card_id,
        &watch.agent_id,
        watch.session.as_str(),
        &EventKind::AgentNeedsInput { reason },
    ) {
        Ok(PtyAppend::Stored | PtyAppend::Dropped) => *pending = None,
        Ok(PtyAppend::Hold) => {}
        Err(err) => {
            if !*logged {
                eprintln!("pty agent_needs_input: {err}");
                *logged = true;
            }
        }
    }
}

fn record_resumed(watch: &Watch) {
    if let Err(err) = board_route::append_pty_heuristic(
        &watch.org_id,
        &watch.project_id,
        &watch.card_id,
        &watch.agent_id,
        watch.session.as_str(),
        &EventKind::AgentResumed,
    ) {
        eprintln!("pty agent_resumed: {err}");
    }
}
