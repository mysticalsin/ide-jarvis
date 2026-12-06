//! In-app notification center (stub).
//!
//! Open items are a projection of accepted events on the board. Nothing is
//! listed without the event that opened it. Voice stays off: this module does
//! not speak, push, or remember a dismiss. FR-14.3 names the sentence a Needs
//! you card would say: which card, which agent, and what it is asking.

use crate::{Board, Lane, NO_GATES_CONFIGURED};
use jarvis_events::{Envelope, EventKind};
use serde::Serialize;

/// Projection document served by `GET /v1/projects/{id}/notifications`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotificationCenter {
    /// Always `stub` until voice, push, and dismiss persistence exist.
    pub status: &'static str,
    pub surface: &'static str,
    /// FR-14.3 speech is not wired. The sentence is on each item for the screen.
    pub voice: &'static str,
    pub spoken: bool,
    pub project_id: String,
    /// Stored events for this project, including rows the board rejected.
    pub event_count: usize,
    pub notifications: Vec<Notification>,
}

/// One open item. `event_id` is an accepted event in the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notification {
    pub id: String,
    pub event_id: String,
    pub card_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub kind: NotificationKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate: Option<String>,
    pub sentence: String,
    pub ts_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    NeedsYou,
    Blocked,
    GateFailed,
    CiFailed,
}

/// Project `events` for `project_id` into open notifications.
///
/// Events for other projects are ignored. A row the board rejects does not
/// open or clear an item. Dropped and Learned cards are omitted: the operator
/// already closed them, and a drop keeps `needs_input` on the card.
pub fn project(project_id: &str, events: &[Envelope]) -> NotificationCenter {
    let mut relevant: Vec<&Envelope> = events
        .iter()
        .filter(|event| event.corr.project_id == project_id)
        .collect();
    let event_count = relevant.len();
    relevant.sort_by(|left, right| {
        left.corr
            .card_id
            .cmp(&right.corr.card_id)
            .then(left.seq.cmp(&right.seq))
    });

    let mut board = Board::default();
    let mut accepted: Vec<&Envelope> = Vec::new();
    for event in &relevant {
        if board.apply(event).is_ok() {
            accepted.push(*event);
        }
    }

    let mut card_ids: Vec<&str> = board.cards.keys().map(String::as_str).collect();
    card_ids.sort_unstable();
    let mut notifications = Vec::new();
    for card_id in card_ids {
        let card = &board.cards[card_id];
        if matches!(card.lane, Lane::Dropped | Lane::Learned) {
            continue;
        }
        if let Some(reason) = card.needs_input.clone() {
            if let Some(event) = latest(
                &accepted,
                card_id,
                |kind| matches!(kind, EventKind::AgentNeedsInput { reason: asked } if asked == &reason),
            ) {
                let agent = agent_label(event.corr.agent_id.as_deref());
                let title = card.title.as_str();
                notifications.push(item(
                    card_id,
                    title,
                    event,
                    NotificationKind::NeedsYou,
                    None,
                    &format!("{title} needs you: {agent} asks {reason}"),
                ));
            }
        }
        if let Some(reason) = card
            .blocked
            .clone()
            .filter(|reason| reason != NO_GATES_CONFIGURED)
        {
            if let Some(event) = latest(
                &accepted,
                card_id,
                |kind| matches!(kind, EventKind::Blocked { reason: blocked } if blocked == &reason),
            ) {
                let title = card.title.as_str();
                notifications.push(item(
                    card_id,
                    title,
                    event,
                    NotificationKind::Blocked,
                    None,
                    &format!("{title} is blocked: {reason}"),
                ));
            }
        }
        if card.ci_passed == Some(false) {
            if let Some(event) = latest(&accepted, card_id, |kind| {
                matches!(kind, EventKind::CiResult { passed: false })
            }) {
                let title = card.title.as_str();
                notifications.push(item(
                    card_id,
                    title,
                    event,
                    NotificationKind::CiFailed,
                    None,
                    &format!("{title} failed CI"),
                ));
            }
        }
        let mut gates: Vec<&str> = card.gate_snaps.keys().map(String::as_str).collect();
        gates.sort_unstable();
        for gate in gates {
            let snap = &card.gate_snaps[gate];
            if snap.passed || snap.advisory {
                continue;
            }
            if let Some(event) = latest(&accepted, card_id, |kind| {
                matches!(
                    kind,
                    EventKind::GateResult {
                        gate: name,
                        passed: false,
                        advisory: false,
                        ..
                    } if name == gate
                )
            }) {
                let title = card.title.as_str();
                notifications.push(item(
                    card_id,
                    title,
                    event,
                    NotificationKind::GateFailed,
                    Some(gate.to_owned()),
                    &format!("{title} failed the {gate} gate"),
                ));
            }
        }
    }

    notifications.sort_by(|left, right| {
        left.ts_ms
            .cmp(&right.ts_ms)
            .then(left.card_id.cmp(&right.card_id))
            .then(left.kind.cmp(&right.kind))
            .then(left.gate.cmp(&right.gate))
            .then(left.event_id.cmp(&right.event_id))
    });

    NotificationCenter {
        status: "stub",
        surface: "notification_center",
        voice: "off",
        spoken: false,
        project_id: project_id.to_owned(),
        event_count,
        notifications,
    }
}

fn latest<'a>(
    accepted: &[&'a Envelope],
    card_id: &str,
    pred: impl Fn(&EventKind) -> bool,
) -> Option<&'a Envelope> {
    accepted
        .iter()
        .rev()
        .find(|event| event.corr.card_id == card_id && pred(&event.kind))
        .copied()
}

fn agent_label(agent_id: Option<&str>) -> &str {
    match agent_id.map(str::trim) {
        Some(agent) if !agent.is_empty() => agent,
        _ => "an agent",
    }
}

fn item(
    card_id: &str,
    title: &str,
    event: &Envelope,
    kind: NotificationKind,
    gate: Option<String>,
    body: &str,
) -> Notification {
    let agent_id = event
        .corr
        .agent_id
        .as_ref()
        .map(|agent| agent.trim().to_owned())
        .filter(|agent| !agent.is_empty());
    Notification {
        id: format!("{card_id}:{}:{}", kind_key(kind), event.id),
        event_id: event.id.clone(),
        card_id: card_id.to_owned(),
        title: title.to_owned(),
        agent_id,
        kind,
        gate,
        sentence: one_sentence(body),
        ts_ms: event.ts_ms,
    }
}

fn kind_key(kind: NotificationKind) -> &'static str {
    match kind {
        NotificationKind::NeedsYou => "needs_you",
        NotificationKind::Blocked => "blocked",
        NotificationKind::GateFailed => "gate_failed",
        NotificationKind::CiFailed => "ci_failed",
    }
}

/// One sentence. A body that already ends with punctuation is left as it is.
fn one_sentence(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.ends_with(['.', '!', '?']) {
        trimmed.to_owned()
    } else {
        format!("{trimmed}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_events::{Correlation, EventKind, ModelFamily, TaskSize, Workspace};

    fn envelope(
        id: &str,
        card: &str,
        seq: u64,
        ts_ms: i64,
        agent: Option<&str>,
        project: &str,
        kind: EventKind,
    ) -> Envelope {
        Envelope {
            id: id.into(),
            seq,
            ts_ms,
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: project.into(),
                card_id: card.into(),
                agent_id: agent.map(str::to_owned),
                ..Default::default()
            },
            kind,
        }
    }

    fn started() -> EventKind {
        EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace: Workspace::Worktree {
                path: "/wt/x".into(),
            },
            branch: "jarvis/x".into(),
        }
    }

    fn to_working(card: &str, agent: &str) -> Vec<Envelope> {
        vec![
            envelope(
                &format!("{card}-idea"),
                card,
                1,
                1,
                Some(agent),
                "jarvis",
                EventKind::IdeaCaptured {
                    title: card_title(card),
                },
            ),
            envelope(
                &format!("{card}-spec"),
                card,
                2,
                2,
                Some(agent),
                "jarvis",
                EventKind::SpecApproved {
                    spec_ref: format!("openspec/changes/{card}"),
                    size: TaskSize::M,
                    touched_paths: Vec::new(),
                },
            ),
            envelope(
                &format!("{card}-ready"),
                card,
                3,
                3,
                Some(agent),
                "jarvis",
                EventKind::TaskReady,
            ),
            envelope(
                &format!("{card}-start"),
                card,
                4,
                4,
                Some(agent),
                "jarvis",
                started(),
            ),
        ]
    }

    fn card_title(card: &str) -> String {
        match card {
            "pty-pool" => "PTY pool".into(),
            _ => card.into(),
        }
    }

    fn kinds(center: &NotificationCenter) -> Vec<NotificationKind> {
        center.notifications.iter().map(|item| item.kind).collect()
    }

    #[test]
    fn needs_you_sentence_names_card_agent_and_question() {
        let mut events = to_working("pty-pool", "devon-2");
        events.push(envelope(
            "e84",
            "pty-pool",
            5,
            60_600_000,
            Some("devon-2"),
            "jarvis",
            EventKind::AgentNeedsInput {
                reason: "permission: run docker compose up".into(),
            },
        ));
        let center = project("jarvis", &events);
        assert_eq!(center.notifications.len(), 1);
        let item = &center.notifications[0];
        assert_eq!(item.kind, NotificationKind::NeedsYou);
        assert_eq!(item.event_id, "e84");
        assert_eq!(item.card_id, "pty-pool");
        assert_eq!(item.agent_id.as_deref(), Some("devon-2"));
        assert_eq!(
            item.sentence,
            "PTY pool needs you: devon-2 asks permission: run docker compose up."
        );
        assert_eq!(center.voice, "off");
        assert!(!center.spoken);
        assert_eq!(center.status, "stub");
    }

    #[test]
    fn agent_resumed_clears_the_needs_you_notification() {
        let mut events = to_working("pty-pool", "devon-2");
        events.push(envelope(
            "ask",
            "pty-pool",
            5,
            10,
            Some("devon-2"),
            "jarvis",
            EventKind::AgentNeedsInput {
                reason: "permission: run docker compose up".into(),
            },
        ));
        events.push(envelope(
            "resume",
            "pty-pool",
            6,
            11,
            Some("tony"),
            "jarvis",
            EventKind::AgentResumed,
        ));
        let center = project("jarvis", &events);
        assert!(center.notifications.is_empty());
    }

    #[test]
    fn rejected_needs_input_does_not_replace_the_open_question() {
        let mut events = to_working("pty-pool", "devon-2");
        events.push(envelope(
            "ask-a",
            "pty-pool",
            5,
            10,
            Some("devon-2"),
            "jarvis",
            EventKind::AgentNeedsInput {
                reason: "permission: run docker compose up".into(),
            },
        ));
        events.push(envelope(
            "ask-b",
            "pty-pool",
            6,
            11,
            Some("other"),
            "jarvis",
            EventKind::AgentNeedsInput {
                reason: "a later prompt the board rejects".into(),
            },
        ));
        let center = project("jarvis", &events);
        assert_eq!(center.event_count, events.len());
        assert_eq!(center.notifications.len(), 1);
        assert_eq!(center.notifications[0].event_id, "ask-a");
        assert!(center.notifications[0]
            .sentence
            .contains("permission: run docker compose up"));
        assert!(!center.notifications[0].sentence.contains("a later prompt"));
    }

    #[test]
    fn missing_agent_id_says_an_agent() {
        let mut events = to_working("pty-pool", "devon-2");
        events.push(envelope(
            "ask",
            "pty-pool",
            5,
            10,
            None,
            "jarvis",
            EventKind::AgentNeedsInput {
                reason: "continue?".into(),
            },
        ));
        let center = project("jarvis", &events);
        let item = &center.notifications[0];
        assert!(item.agent_id.is_none());
        assert_eq!(item.sentence, "PTY pool needs you: an agent asks continue?");
    }

    #[test]
    fn failed_gate_opens_a_notification_and_a_later_pass_clears_it() {
        let mut events = to_working("auth-fix", "devon");
        events.push(envelope(
            "lint-fail",
            "auth-fix",
            5,
            20,
            Some("devon"),
            "jarvis",
            EventKind::GateResult {
                gate: "lint".into(),
                passed: false,
                evidence: "lint.log".into(),
                advisory: false,
            },
        ));
        let open = project("jarvis", &events);
        assert_eq!(kinds(&open), vec![NotificationKind::GateFailed]);
        assert_eq!(open.notifications[0].gate.as_deref(), Some("lint"));
        assert_eq!(open.notifications[0].event_id, "lint-fail");
        assert_eq!(
            open.notifications[0].sentence,
            "auth-fix failed the lint gate."
        );

        events.push(envelope(
            "lint-pass",
            "auth-fix",
            6,
            21,
            Some("devon"),
            "jarvis",
            EventKind::GateResult {
                gate: "lint".into(),
                passed: true,
                evidence: "lint.log".into(),
                advisory: false,
            },
        ));
        assert!(project("jarvis", &events).notifications.is_empty());
    }

    #[test]
    fn advisory_gate_failure_does_not_notify() {
        let mut events = to_working("auth-fix", "devon");
        events.push(envelope(
            "style",
            "auth-fix",
            5,
            20,
            Some("devon"),
            "jarvis",
            EventKind::GateResult {
                gate: "style".into(),
                passed: false,
                evidence: "style.log".into(),
                advisory: true,
            },
        ));
        assert!(project("jarvis", &events).notifications.is_empty());
    }

    #[test]
    fn blocked_opens_a_notification_and_unblocked_clears_it() {
        let mut events = vec![envelope(
            "idea",
            "disk",
            1,
            1,
            Some("devon"),
            "jarvis",
            EventKind::IdeaCaptured {
                title: "Disk card".into(),
            },
        )];
        events.push(envelope(
            "block",
            "disk",
            2,
            8,
            Some("devon"),
            "jarvis",
            EventKind::Blocked {
                reason: "disk full".into(),
            },
        ));
        let open = project("jarvis", &events);
        assert_eq!(open.notifications.len(), 1);
        assert_eq!(open.notifications[0].kind, NotificationKind::Blocked);
        assert_eq!(
            open.notifications[0].sentence,
            "Disk card is blocked: disk full."
        );
        events.push(envelope(
            "clear",
            "disk",
            3,
            9,
            Some("devon"),
            "jarvis",
            EventKind::Unblocked,
        ));
        assert!(project("jarvis", &events).notifications.is_empty());
    }

    #[test]
    fn no_gates_configured_does_not_notify() {
        let events = vec![
            envelope(
                "idea",
                "bare",
                1,
                1,
                Some("devon"),
                "jarvis",
                EventKind::IdeaCaptured {
                    title: "Bare repo".into(),
                },
            ),
            envelope(
                "note",
                "bare",
                2,
                2,
                Some("devon"),
                "jarvis",
                EventKind::Blocked {
                    reason: NO_GATES_CONFIGURED.into(),
                },
            ),
        ];
        assert!(project("jarvis", &events).notifications.is_empty());
    }

    #[test]
    fn ci_failure_opens_a_notification_and_a_later_pass_clears_it() {
        let mut events = to_working("merge-q", "devon-3");
        events.push(envelope(
            "ci-fail",
            "merge-q",
            5,
            30,
            Some("ci"),
            "jarvis",
            EventKind::CiResult { passed: false },
        ));
        let open = project("jarvis", &events);
        assert_eq!(kinds(&open), vec![NotificationKind::CiFailed]);
        assert_eq!(open.notifications[0].sentence, "merge-q failed CI.");
        events.push(envelope(
            "ci-pass",
            "merge-q",
            6,
            31,
            Some("ci"),
            "jarvis",
            EventKind::CiResult { passed: true },
        ));
        assert!(project("jarvis", &events).notifications.is_empty());
    }

    #[test]
    fn dropped_card_does_not_keep_a_notification() {
        let mut events = to_working("pty-pool", "devon-2");
        events.push(envelope(
            "ask",
            "pty-pool",
            5,
            10,
            Some("devon-2"),
            "jarvis",
            EventKind::AgentNeedsInput {
                reason: "permission: run docker compose up".into(),
            },
        ));
        events.push(envelope(
            "drop",
            "pty-pool",
            6,
            12,
            Some("tony"),
            "jarvis",
            EventKind::Dropped {
                reason: "not now".into(),
            },
        ));
        assert!(project("jarvis", &events).notifications.is_empty());
    }

    #[test]
    fn notifications_are_ordered_longest_open_first() {
        let mut events = to_working("later", "devon");
        events.extend(to_working("earlier", "vera"));
        events.push(envelope(
            "late-ask",
            "later",
            5,
            500,
            Some("devon"),
            "jarvis",
            EventKind::AgentNeedsInput {
                reason: "second".into(),
            },
        ));
        events.push(envelope(
            "early-ask",
            "earlier",
            5,
            100,
            Some("vera"),
            "jarvis",
            EventKind::AgentNeedsInput {
                reason: "first".into(),
            },
        ));
        let center = project("jarvis", &events);
        let ids: Vec<&str> = center
            .notifications
            .iter()
            .map(|item| item.event_id.as_str())
            .collect();
        assert_eq!(ids, vec!["early-ask", "late-ask"]);
    }

    #[test]
    fn every_notification_cites_an_accepted_event() {
        let mut events = to_working("auth-fix", "devon");
        events.push(envelope(
            "lint-fail",
            "auth-fix",
            5,
            20,
            Some("devon"),
            "jarvis",
            EventKind::GateResult {
                gate: "lint".into(),
                passed: false,
                evidence: "lint.log".into(),
                advisory: false,
            },
        ));
        events.push(envelope(
            "ci-fail",
            "auth-fix",
            6,
            10,
            Some("ci"),
            "jarvis",
            EventKind::CiResult { passed: false },
        ));
        let center = project("jarvis", &events);
        assert_eq!(center.notifications.len(), 2);
        let known: Vec<&str> = events.iter().map(|event| event.id.as_str()).collect();
        for item in &center.notifications {
            assert!(
                known.contains(&item.event_id.as_str()),
                "notification {} cites an event that is not in the log",
                item.id
            );
            assert!(!item.sentence.is_empty());
            assert!(item.sentence.ends_with(['.', '!', '?']));
        }
        assert_eq!(center.notifications[0].event_id, "ci-fail");
        assert_eq!(center.notifications[1].event_id, "lint-fail");
    }

    #[test]
    fn empty_log_is_a_stub_with_voice_off() {
        let center = project("jarvis", &[]);
        assert_eq!(center.status, "stub");
        assert_eq!(center.surface, "notification_center");
        assert_eq!(center.voice, "off");
        assert!(!center.spoken);
        assert_eq!(center.event_count, 0);
        assert!(center.notifications.is_empty());
        assert_eq!(center.project_id, "jarvis");
    }

    #[test]
    fn other_projects_are_ignored() {
        let events = vec![envelope(
            "ask",
            "pty-pool",
            5,
            10,
            Some("devon-2"),
            "other",
            EventKind::AgentNeedsInput {
                reason: "permission: run docker compose up".into(),
            },
        )];
        let center = project("jarvis", &events);
        assert_eq!(center.event_count, 0);
        assert!(center.notifications.is_empty());
    }
}
