//! Fold envelopes in the same order `jarvisd` uses on startup.

use std::collections::{BTreeMap, BTreeSet};

use jarvis_board::{canvas, Board, Estimator, Lane};
use jarvis_events::{Envelope, ModelFamily, TaskSize};
use serde::Serialize;

use crate::ReplayError;

/// One replay of a log. Field order is the JSON order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReplayDocument {
    pub source: &'static str,
    pub order: &'static str,
    pub now_ms: i64,
    pub projects: Vec<ProjectProjection>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectProjection {
    pub project_id: String,
    pub event_count: usize,
    pub lanes: Vec<LaneProjection>,
    pub rejected: Vec<RejectedProjection>,
    pub merge_intel: BTreeMap<String, jarvis_board::MergeIntel>,
    pub canvas: canvas::FactoryCanvas,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LaneProjection {
    pub lane: Lane,
    pub label: &'static str,
    pub cards: Vec<CardProjection>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CardProjection {
    pub id: String,
    pub title: String,
    pub agent_id: Option<String>,
    pub branch: Option<String>,
    pub author_family: Option<ModelFamily>,
    pub size: Option<TaskSize>,
    pub in_lane_ms: i64,
    pub needs_input: Option<String>,
    pub blocked: Option<String>,
    pub gate_failures: u32,
    pub gates_note: Option<String>,
    pub eta: Option<jarvis_board::Eta>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RejectedProjection {
    pub event_id: String,
    pub card_id: String,
    pub seq: u64,
    pub ts_ms: i64,
    pub reason: jarvis_board::Rejection,
}

/// Project `events`. `project` keeps one project; a missing id is an empty board.
///
/// A repeated `(card_id, seq)` or event id is an error. Nothing is projected
/// from a log the store would refuse.
pub fn project_events(
    events: &[Envelope],
    now_ms: i64,
    project: Option<&str>,
) -> Result<ReplayDocument, ReplayError> {
    let ordered = order_by_card_then_seq(events)?;
    let mut boards: BTreeMap<String, (Board, Vec<Envelope>)> = BTreeMap::new();
    for (project_id, project_events) in ordered {
        let mut board = Board::default();
        board.apply_all(&project_events);
        boards.insert(project_id, (board, project_events));
    }
    let selected = match project {
        Some(id) => {
            let (board, project_events) = boards
                .remove(id)
                .unwrap_or_else(|| (Board::default(), Vec::new()));
            vec![(id.to_owned(), board, project_events)]
        }
        None => boards
            .into_iter()
            .map(|(id, (board, project_events))| (id, board, project_events))
            .collect(),
    };
    let projects = selected
        .into_iter()
        .map(|(project_id, board, project_events)| {
            project_projection(project_id, &board, &project_events, now_ms)
        })
        .collect();
    Ok(ReplayDocument {
        source: "event_log",
        order: "card_id_then_seq",
        now_ms,
        projects,
    })
}

fn order_by_card_then_seq(
    events: &[Envelope],
) -> Result<BTreeMap<String, Vec<Envelope>>, ReplayError> {
    let mut seen_id = BTreeSet::new();
    let mut seen_seq = BTreeSet::new();
    for event in events {
        if !seen_id.insert(event.id.as_str()) {
            return Err(ReplayError::DuplicateId(event.id.clone()));
        }
        if !seen_seq.insert((event.corr.card_id.as_str(), event.seq)) {
            return Err(ReplayError::DuplicateSeq {
                card_id: event.corr.card_id.clone(),
                seq: event.seq,
            });
        }
    }

    let mut by_card: BTreeMap<String, Vec<&Envelope>> = BTreeMap::new();
    for event in events {
        by_card
            .entry(event.corr.card_id.clone())
            .or_default()
            .push(event);
    }
    for card_events in by_card.values_mut() {
        card_events.sort_by_key(|event| event.seq);
    }

    let mut by_project: BTreeMap<String, Vec<Envelope>> = BTreeMap::new();
    for card_events in by_card.into_values() {
        let mut split: BTreeMap<String, Vec<Envelope>> = BTreeMap::new();
        for event in card_events {
            split
                .entry(event.corr.project_id.clone())
                .or_default()
                .push(event.clone());
        }
        for (project_id, project_events) in split {
            by_project
                .entry(project_id)
                .or_default()
                .extend(project_events);
        }
    }
    Ok(by_project)
}

fn project_projection(
    project_id: String,
    board: &Board,
    events: &[Envelope],
    now_ms: i64,
) -> ProjectProjection {
    let estimator = Estimator::from_board(board);
    let grouped = board.lanes(now_ms);
    let lanes = Lane::ALL
        .into_iter()
        .map(|lane| {
            let cards = grouped.get(&lane).map(Vec::as_slice).unwrap_or(&[]);
            LaneProjection {
                lane,
                label: lane.label(),
                cards: cards
                    .iter()
                    .map(|card| CardProjection {
                        id: card.id.clone(),
                        title: card.title.clone(),
                        agent_id: card.agent_id.clone(),
                        branch: card.branch.clone(),
                        author_family: card.author_family.clone(),
                        size: card.size,
                        in_lane_ms: card.in_lane_ms(now_ms),
                        needs_input: card.needs_input.clone(),
                        blocked: card.blocked.clone(),
                        gate_failures: card.gate_failures,
                        gates_note: card.gates_note.clone(),
                        eta: estimator.eta(card),
                    })
                    .collect(),
            }
        })
        .collect();
    let by_id: BTreeMap<&str, &Envelope> = events
        .iter()
        .map(|event| (event.id.as_str(), event))
        .collect();
    let rejected = board
        .rejected
        .iter()
        .map(|(event_id, reason)| {
            let source = by_id.get(event_id.as_str()).copied();
            RejectedProjection {
                event_id: event_id.clone(),
                card_id: source
                    .map(|event| event.corr.card_id.clone())
                    .unwrap_or_default(),
                seq: source.map(|event| event.seq).unwrap_or(0),
                ts_ms: source.map(|event| event.ts_ms).unwrap_or(0),
                reason: reason.clone(),
            }
        })
        .collect();
    ProjectProjection {
        project_id,
        event_count: events.len(),
        lanes,
        rejected,
        merge_intel: board.intel(),
        canvas: canvas::project(board, now_ms),
    }
}
