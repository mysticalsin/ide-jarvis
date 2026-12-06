//! Notification list: a projection of stored events.
//!
//! The daemon does not keep a second log and does not record "read".
//! [`NotificationFeed::read_state`] is `browser` so a client can count unread
//! ids locally. Passing gates, reviews, QA, and CI are progress on the board,
//! not pings. `blocked` with [`crate::NO_GATES_CONFIGURED`] is the gates note,
//! not a ping. This module never writes an event.

use jarvis_events::{Envelope, EventKind, ModelFamily};
use serde::Serialize;

use crate::NO_GATES_CONFIGURED;

/// How loudly a row should read. Derived from the event, not from a preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Action,
    Fail,
    Info,
}

/// One operator-facing row. `id` is the event id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notification {
    pub id: String,
    pub card_id: String,
    pub project_id: String,
    pub ts_ms: i64,
    pub seq: u64,
    pub event_type: String,
    pub title: String,
    pub detail: String,
    pub tone: Tone,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
}

/// `GET /v1/projects/{id}/notifications` body.
///
/// `source` is `event_log`. `read_state` is `browser`: the log has no read bit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotificationFeed {
    pub source: &'static str,
    pub read_state: &'static str,
    pub notifications: Vec<Notification>,
}

impl NotificationFeed {
    /// Project `events` into a feed. Callers pass one project's events.
    pub fn from_log(events: &[Envelope]) -> Self {
        Self {
            source: "event_log",
            read_state: "browser",
            notifications: project_notifications(events),
        }
    }
}

/// Notifying events, newest `ts_ms` first.
///
/// Ties break by `card_id`, then `seq`, then `id`, all descending, so two
/// processes print the same list.
pub fn project_notifications(events: &[Envelope]) -> Vec<Notification> {
    let mut notes: Vec<Notification> = events.iter().filter_map(from_event).collect();
    notes.sort_by(|left, right| {
        right
            .ts_ms
            .cmp(&left.ts_ms)
            .then_with(|| right.card_id.cmp(&left.card_id))
            .then_with(|| right.seq.cmp(&left.seq))
            .then_with(|| right.id.cmp(&left.id))
    });
    notes
}

fn from_event(event: &Envelope) -> Option<Notification> {
    let built = classify(&event.kind)?;
    Some(Notification {
        id: event.id.clone(),
        card_id: event.corr.card_id.clone(),
        project_id: event.corr.project_id.clone(),
        ts_ms: event.ts_ms,
        seq: event.seq,
        event_type: built.event_type.to_owned(),
        title: built.title.to_owned(),
        detail: built.detail,
        tone: built.tone,
        agent_id: event.corr.agent_id.clone(),
    })
}

struct Built {
    event_type: &'static str,
    title: &'static str,
    detail: String,
    tone: Tone,
}

fn classify(kind: &EventKind) -> Option<Built> {
    match kind {
        EventKind::AgentNeedsInput { reason } => Some(Built {
            event_type: "agent_needs_input",
            title: "Needs you",
            detail: reason.clone(),
            tone: Tone::Action,
        }),
        EventKind::GateResult {
            gate,
            passed,
            evidence,
            advisory,
        } => {
            if *passed {
                return None;
            }
            let (title, tone) = if *advisory {
                ("Advisory gate failed", Tone::Info)
            } else {
                ("Gate failed", Tone::Fail)
            };
            Some(Built {
                event_type: "gate_result",
                title,
                detail: format!("{gate}: {evidence}"),
                tone,
            })
        }
        EventKind::ReviewVerdict {
            family,
            passed,
            head_sha,
        } => {
            if *passed {
                return None;
            }
            Some(Built {
                event_type: "review_verdict",
                title: "Review failed",
                detail: format!("{} on {head_sha}", family_label(family)),
                tone: Tone::Fail,
            })
        }
        EventKind::QaResult { passed, evidence } => {
            if *passed {
                return None;
            }
            Some(Built {
                event_type: "qa_result",
                title: "QA failed",
                detail: evidence.clone(),
                tone: Tone::Fail,
            })
        }
        EventKind::CiResult { passed } => {
            if *passed {
                return None;
            }
            Some(Built {
                event_type: "ci_result",
                title: "CI failed",
                detail: "CI did not pass".to_owned(),
                tone: Tone::Fail,
            })
        }
        EventKind::Blocked { reason } => {
            if reason == NO_GATES_CONFIGURED {
                return None;
            }
            Some(Built {
                event_type: "blocked",
                title: "Blocked",
                detail: reason.clone(),
                tone: Tone::Fail,
            })
        }
        EventKind::PrOpened { number, url } => Some(Built {
            event_type: "pr_opened",
            title: "Pull request opened",
            detail: format!("#{number} {url}"),
            tone: Tone::Info,
        }),
        EventKind::Merged { sha } => Some(Built {
            event_type: "merged",
            title: "Merged",
            detail: sha.clone(),
            tone: Tone::Info,
        }),
        EventKind::Deployed { env } => Some(Built {
            event_type: "deployed",
            title: "Deployed",
            detail: env.clone(),
            tone: Tone::Info,
        }),
        EventKind::Dropped { reason } => Some(Built {
            event_type: "dropped",
            title: "Dropped",
            detail: reason.clone(),
            tone: Tone::Info,
        }),
        EventKind::IdeaCaptured { .. }
        | EventKind::SpecApproved { .. }
        | EventKind::TaskReady
        | EventKind::AgentStarted { .. }
        | EventKind::AgentResumed
        | EventKind::AgentFinished
        | EventKind::MergeApproved { .. }
        | EventKind::LessonCaptured { .. }
        | EventKind::Unblocked
        | EventKind::FactoryObserved { .. }
        | EventKind::HunkDecision { .. }
        | EventKind::QaStarted { .. }
        | EventKind::QaPassed { .. }
        | EventKind::QaReturnToBuild { .. } => None,
    }
}

fn family_label(family: &ModelFamily) -> String {
    match family {
        ModelFamily::Anthropic => "anthropic".to_owned(),
        ModelFamily::OpenAi => "open_ai".to_owned(),
        ModelFamily::Google => "google".to_owned(),
        ModelFamily::OpenWeights => "open_weights".to_owned(),
        ModelFamily::Other(name) => name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_events::{Correlation, TaskSize, Workspace};

    fn envelope(id: &str, card: &str, ts: i64, seq: u64, kind: EventKind) -> Envelope {
        Envelope {
            id: id.to_owned(),
            seq,
            ts_ms: ts,
            corr: Correlation {
                org_id: "amaris".to_owned(),
                project_id: "jarvis".to_owned(),
                card_id: card.to_owned(),
                ..Correlation::default()
            },
            kind,
        }
    }

    /// Given `agent_needs_input`, When projected, Then the row uses that event id, card, and reason.
    #[test]
    fn agent_needs_input_becomes_a_notification() {
        let events = [envelope(
            "e-need",
            "pty-pool",
            40,
            5,
            EventKind::AgentNeedsInput {
                reason: "permission: run docker compose up".to_owned(),
            },
        )];
        let feed = NotificationFeed::from_log(&events);
        assert_eq!(feed.source, "event_log");
        assert_eq!(feed.read_state, "browser");
        assert_eq!(feed.notifications.len(), 1);
        let row = &feed.notifications[0];
        assert_eq!(row.id, "e-need");
        assert_eq!(row.card_id, "pty-pool");
        assert_eq!(row.event_type, "agent_needs_input");
        assert_eq!(row.title, "Needs you");
        assert_eq!(row.detail, "permission: run docker compose up");
        assert_eq!(row.tone, Tone::Action);
    }

    /// Given idea, start, finish, a passing gate, and merge approval, When projected, Then none are notifications.
    #[test]
    fn routine_events_are_not_notifications() {
        let events = [
            envelope(
                "idea",
                "c",
                1,
                1,
                EventKind::IdeaCaptured {
                    title: "Quiet idea".to_owned(),
                },
            ),
            envelope(
                "spec",
                "c",
                2,
                2,
                EventKind::SpecApproved {
                    spec_ref: "openspec/changes/c".to_owned(),
                    size: TaskSize::S,
                    touched_paths: Vec::new(),
                },
            ),
            envelope("ready", "c", 3, 3, EventKind::TaskReady),
            envelope(
                "start",
                "c",
                4,
                4,
                EventKind::AgentStarted {
                    family: ModelFamily::Anthropic,
                    workspace: Workspace::Worktree {
                        path: "/wt/c".to_owned(),
                    },
                    branch: "jarvis/c".to_owned(),
                },
            ),
            envelope("resume", "c", 5, 5, EventKind::AgentResumed),
            envelope("done", "c", 6, 6, EventKind::AgentFinished),
            envelope(
                "gate-ok",
                "c",
                7,
                7,
                EventKind::GateResult {
                    gate: "fmt".to_owned(),
                    passed: true,
                    evidence: "ok".to_owned(),
                    advisory: false,
                },
            ),
            envelope(
                "merge",
                "c",
                8,
                8,
                EventKind::MergeApproved {
                    by: "tony".to_owned(),
                },
            ),
            envelope(
                "lesson",
                "c",
                9,
                9,
                EventKind::LessonCaptured {
                    lesson_id: "L-1".to_owned(),
                },
            ),
            envelope("open", "c", 10, 10, EventKind::Unblocked),
        ];
        assert!(project_notifications(&events).is_empty());
    }

    /// Given a failed gate and a failed CI result, When projected, Then both are listed, newest first.
    #[test]
    fn failures_are_newest_first_and_passing_results_are_absent() {
        let events = [
            envelope(
                "gate",
                "gate-card",
                50,
                5,
                EventKind::GateResult {
                    gate: "cargo test".to_owned(),
                    passed: false,
                    evidence: "exit 1".to_owned(),
                    advisory: false,
                },
            ),
            envelope(
                "ci-ok",
                "gate-card",
                80,
                6,
                EventKind::CiResult { passed: true },
            ),
            envelope(
                "ci-bad",
                "gate-card",
                90,
                7,
                EventKind::CiResult { passed: false },
            ),
            envelope(
                "review-ok",
                "gate-card",
                70,
                8,
                EventKind::ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".to_owned(),
                },
            ),
            envelope(
                "qa-bad",
                "qa-card",
                90,
                1,
                EventKind::QaResult {
                    passed: false,
                    evidence: "login broke".to_owned(),
                },
            ),
        ];
        let notes = project_notifications(&events);
        let ids: Vec<&str> = notes.iter().map(|note| note.id.as_str()).collect();
        assert_eq!(ids, ["qa-bad", "ci-bad", "gate"]);
        assert_eq!(notes[2].detail, "cargo test: exit 1");
        assert_eq!(notes[2].tone, Tone::Fail);
        assert!(notes
            .iter()
            .all(|note| note.id != "ci-ok" && note.id != "review-ok"));
    }

    /// Given `blocked` with reason `no gates configured`, When projected, Then it is not a notification.
    #[test]
    fn gates_note_blocked_is_not_a_notification() {
        let events = [
            envelope(
                "note",
                "c",
                1,
                1,
                EventKind::Blocked {
                    reason: NO_GATES_CONFIGURED.to_owned(),
                },
            ),
            envelope(
                "real",
                "c",
                2,
                2,
                EventKind::Blocked {
                    reason: "port in use".to_owned(),
                },
            ),
        ];
        let notes = project_notifications(&events);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, "real");
        assert_eq!(notes[0].title, "Blocked");
        assert_eq!(notes[0].detail, "port in use");
    }

    /// Given an advisory gate failure, When projected, Then the row is info, not a blocking failure.
    #[test]
    fn advisory_gate_failure_is_an_info_notification() {
        let events = [envelope(
            "adv",
            "c",
            1,
            1,
            EventKind::GateResult {
                gate: "lint".to_owned(),
                passed: false,
                evidence: "style".to_owned(),
                advisory: true,
            },
        )];
        let notes = project_notifications(&events);
        assert_eq!(notes[0].title, "Advisory gate failed");
        assert_eq!(notes[0].tone, Tone::Info);
        assert_eq!(notes[0].detail, "lint: style");
    }

    /// Given a pull request, a merge, a deploy, and a drop, When projected, Then each is a notification.
    #[test]
    fn milestones_are_notifications() {
        let events = [
            envelope(
                "pr",
                "c",
                1,
                1,
                EventKind::PrOpened {
                    number: 12,
                    url: "https://example.test/12".to_owned(),
                },
            ),
            envelope(
                "merged",
                "c",
                2,
                2,
                EventKind::Merged {
                    sha: "abc".to_owned(),
                },
            ),
            envelope(
                "ship",
                "c",
                3,
                3,
                EventKind::Deployed {
                    env: "prod".to_owned(),
                },
            ),
            envelope(
                "drop",
                "c",
                4,
                4,
                EventKind::Dropped {
                    reason: "duplicate".to_owned(),
                },
            ),
        ];
        let notes = project_notifications(&events);
        let titles: Vec<&str> = notes.iter().map(|note| note.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Dropped", "Deployed", "Merged", "Pull request opened"]
        );
        assert_eq!(notes[3].detail, "#12 https://example.test/12");
    }

    /// The feed tells the client that unread is not stored on the event.
    #[test]
    fn feed_says_unread_is_browser_local() {
        let feed = NotificationFeed::from_log(&[]);
        assert_eq!(feed.source, "event_log");
        assert_eq!(feed.read_state, "browser");
        assert!(feed.notifications.is_empty());
    }
}
