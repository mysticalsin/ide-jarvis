//! Point-in-time JSON of the board projection.
//!
//! The snapshot is a function of the event log and `now_ms`. It is not a second
//! store: adapters do not write it, and a restart rebuilds the same document
//! from the log. Internal fields (`last_seq`, visit history, worktree path)
//! stay out of the file. Visit history remains in the log.

use crate::bridge::GateRecord;
use crate::{Board, Card, Estimator, Eta, Lane, MergeIntel, Rejection};
use jarvis_events::{ModelFamily, TaskSize};
use serde::Serialize;

/// Schema name written on every snapshot this crate emits.
pub const SNAPSHOT_SCHEMA: &str = "jarvis.board.snapshot/v1";

/// The Rust export always comes from the event log. A fixture must not use this.
pub const SNAPSHOT_SOURCE: &str = "event-log";

/// Shown when Working, Review, or QA has fewer than five completed visits.
pub const NOT_ENOUGH_HISTORY: &str = "not enough history";

/// Stable board export. Field order is the JSON key order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardSnapshot {
    pub schema: &'static str,
    pub source: &'static str,
    pub project_id: String,
    pub now_ms: i64,
    pub lanes: Vec<SnapshotLane>,
    pub rejected: Vec<SnapshotRejection>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SnapshotLane {
    pub lane: Lane,
    pub label: &'static str,
    pub cards: Vec<SnapshotCard>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SnapshotCard {
    pub id: String,
    pub title: String,
    pub lane: Lane,
    pub size: Option<TaskSize>,
    pub agent_id: Option<String>,
    pub author_family: Option<ModelFamily>,
    pub branch: Option<String>,
    pub in_lane_ms: i64,
    pub needs_input: Option<String>,
    pub blocked: Option<String>,
    pub ci_passed: Option<bool>,
    pub pr: Option<String>,
    pub merge_approved_by: Option<String>,
    pub gate_failures: u32,
    pub gates_note: Option<String>,
    pub factory_machine: Option<String>,
    pub factory_state: Option<String>,
    pub gate_results: Vec<GateRecord>,
    pub touched_paths: Vec<String>,
    pub lessons: Vec<String>,
    pub eta: Option<Eta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eta_label: Option<&'static str>,
    pub merge_intel: MergeIntel,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SnapshotRejection {
    pub event_id: String,
    pub reason: Rejection,
}

impl Board {
    /// Export the projection at `now_ms` for `project_id`.
    ///
    /// Lanes follow [`Lane::ALL`] (FR-3.1). Needs you is longest wait first,
    /// then card id. The same log and the same `now_ms` produce the same JSON.
    pub fn export_snapshot(&self, project_id: &str, now_ms: i64) -> BoardSnapshot {
        let grouped = self.lanes(now_ms);
        let estimator = Estimator::from_board(self);
        let intel_map = self.intel();
        let mut lanes = Vec::with_capacity(Lane::ALL.len());
        for lane in Lane::ALL {
            let mut cards = grouped.get(&lane).cloned().unwrap_or_default();
            if lane == Lane::NeedsYou {
                cards.sort_by(|left, right| {
                    right
                        .in_lane_ms(now_ms)
                        .cmp(&left.in_lane_ms(now_ms))
                        .then_with(|| left.id.cmp(&right.id))
                });
            }
            let cards = cards
                .into_iter()
                .map(|card| {
                    let intel = intel_map
                        .get(&card.id)
                        .cloned()
                        .unwrap_or_else(MergeIntel::not_recorded);
                    snapshot_card(card, &estimator, intel, now_ms)
                })
                .collect();
            lanes.push(SnapshotLane {
                lane,
                label: lane.label(),
                cards,
            });
        }
        let rejected = self
            .rejected
            .iter()
            .map(|(event_id, reason)| SnapshotRejection {
                event_id: event_id.clone(),
                reason: reason.clone(),
            })
            .collect();
        BoardSnapshot {
            schema: SNAPSHOT_SCHEMA,
            source: SNAPSHOT_SOURCE,
            project_id: project_id.to_owned(),
            now_ms,
            lanes,
            rejected,
        }
    }
}

fn snapshot_card(
    card: &Card,
    estimator: &Estimator,
    intel: MergeIntel,
    now_ms: i64,
) -> SnapshotCard {
    let eta = estimator.eta(card);
    let eta_label = if eta.is_none() && matches!(card.lane, Lane::Working | Lane::Review | Lane::Qa)
    {
        Some(NOT_ENOUGH_HISTORY)
    } else {
        None
    };
    SnapshotCard {
        id: card.id.clone(),
        title: card.title.clone(),
        lane: card.lane,
        size: card.size,
        agent_id: card.agent_id.clone(),
        author_family: card.author_family.clone(),
        branch: card.branch.clone(),
        in_lane_ms: card.in_lane_ms(now_ms),
        needs_input: card.needs_input.clone(),
        blocked: card.blocked.clone(),
        ci_passed: card.ci_passed,
        pr: card.pr.clone(),
        merge_approved_by: card.merge_approved_by.clone(),
        gate_failures: card.gate_failures,
        gates_note: card.gates_note.clone(),
        factory_machine: card.factory_machine.clone(),
        factory_state: card.factory_state.clone(),
        gate_results: card.gate_results.clone(),
        touched_paths: card.touched_paths.clone(),
        lessons: card.lessons.clone(),
        eta,
        eta_label,
        merge_intel: intel,
    }
}

/// Pretty JSON plus a trailing newline. Two calls on the same snapshot match byte for byte.
pub fn snapshot_json(snapshot: &BoardSnapshot) -> String {
    let mut text = serde_json::to_string_pretty(snapshot).expect("board snapshot serialises");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_events::{Correlation, Envelope, EventKind, Workspace};
    use std::fs;
    use std::path::PathBuf;

    const FR_31: [&str; 12] = [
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

    fn sample_log() -> (Vec<Envelope>, i64) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/events.jsonl");
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
        let events = jarvis_events::parse_jsonl(&raw).expect("sample log parses");
        let now = events.iter().map(|event| event.ts_ms).max().unwrap_or(0);
        (events, now)
    }

    fn project(events: &[Envelope], project_id: &str, now_ms: i64) -> BoardSnapshot {
        let mut board = Board::default();
        board.apply_all(events);
        board.export_snapshot(project_id, now_ms)
    }

    #[test]
    fn export_snapshot_json_uses_schema_jarvis_board_snapshot_v1_and_twelve_lanes_in_fr_3_1_order()
    {
        let snap = Board::default().export_snapshot("jarvis", 0);
        let value = serde_json::to_value(&snap).expect("json");
        assert_eq!(value["schema"], SNAPSHOT_SCHEMA);
        assert_eq!(value["source"], SNAPSHOT_SOURCE);
        assert!(
            value.get("label").is_none(),
            "event-log export has no MOCK label"
        );
        let lanes = value["lanes"].as_array().expect("lanes");
        assert_eq!(lanes.len(), 12);
        let names: Vec<&str> = lanes
            .iter()
            .map(|lane| lane["lane"].as_str().expect("lane"))
            .collect();
        assert_eq!(names, FR_31);
    }

    #[test]
    fn given_the_sample_log_when_exported_then_pty_pool_is_in_needs_you_and_one_rejection_is_same_family_review(
    ) {
        let (events, now) = sample_log();
        let snap = project(&events, "jarvis", now);
        let value = serde_json::to_value(&snap).expect("json");
        let needs = value["lanes"]
            .as_array()
            .expect("lanes")
            .iter()
            .find(|lane| lane["lane"] == "needs_you")
            .expect("needs you");
        let ids: Vec<&str> = needs["cards"]
            .as_array()
            .expect("cards")
            .iter()
            .map(|card| card["id"].as_str().expect("id"))
            .collect();
        assert!(ids.contains(&"pty-pool"), "needs you ids: {ids:?}");
        let card = needs["cards"]
            .as_array()
            .expect("cards")
            .iter()
            .find(|card| card["id"] == "pty-pool")
            .expect("pty-pool");
        assert!(card.get("history").is_none());
        assert!(card.get("last_seq").is_none());
        assert!(card.get("workspace_path").is_none());
        let rejected = value["rejected"].as_array().expect("rejected");
        assert_eq!(rejected.len(), 1, "{rejected:?}");
        assert_eq!(rejected[0]["reason"], "SameFamilyReview");
        let text = snapshot_json(&snap);
        let banned = ["T3".to_owned() + " Code", "t3".to_owned() + "code"];
        assert!(banned.iter().all(|name| !text.contains(name)));
    }

    #[test]
    fn given_the_same_log_and_now_when_exported_twice_then_the_json_is_byte_identical() {
        let (events, now) = sample_log();
        let left = snapshot_json(&project(&events, "jarvis", now));
        let right = snapshot_json(&project(&events, "jarvis", now));
        assert_eq!(left, right);
        assert!(left.ends_with('\n'));
    }

    #[test]
    fn given_a_working_card_with_fewer_than_five_visits_when_exported_then_eta_is_null_and_the_label_is_not_enough_history(
    ) {
        let mut events = Vec::new();
        push(
            &mut events,
            1,
            10,
            "solo",
            EventKind::IdeaCaptured {
                title: "solo".into(),
            },
        );
        push(
            &mut events,
            2,
            11,
            "solo",
            EventKind::SpecApproved {
                spec_ref: "openspec/changes/solo".into(),
                size: TaskSize::S,
                touched_paths: vec![],
            },
        );
        push(&mut events, 3, 12, "solo", EventKind::TaskReady);
        push(
            &mut events,
            4,
            13,
            "solo",
            EventKind::AgentStarted {
                family: ModelFamily::Anthropic,
                workspace: Workspace::Worktree {
                    path: "/tmp/solo".into(),
                },
                branch: "jarvis/solo".into(),
            },
        );
        let snap = project(&events, "jarvis", 100);
        let value = serde_json::to_value(&snap).expect("json");
        let working = value["lanes"]
            .as_array()
            .expect("lanes")
            .iter()
            .find(|lane| lane["lane"] == "working")
            .expect("working");
        let card = &working["cards"][0];
        assert!(card["eta"].is_null());
        assert_eq!(card["eta_label"], NOT_ENOUGH_HISTORY);
        let ideas = value["lanes"]
            .as_array()
            .expect("lanes")
            .iter()
            .find(|lane| lane["lane"] == "ideas")
            .expect("ideas");
        assert!(ideas["cards"].as_array().expect("cards").is_empty());
    }

    fn push(events: &mut Vec<Envelope>, seq: u64, ts_ms: i64, card: &str, kind: EventKind) {
        events.push(Envelope {
            id: format!("e{seq}"),
            seq,
            ts_ms,
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: "jarvis".into(),
                card_id: card.into(),
                agent_id: Some("devon".into()),
                ..Correlation::default()
            },
            kind,
        });
    }
}
