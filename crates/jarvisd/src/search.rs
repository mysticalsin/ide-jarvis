//! Global search across the board projection and the event log.
//!
//! `GET /v1/search?q=` covers every project. `GET /v1/projects/{id}/search?q=`
//! stays inside one project. Both read the boards rebuilt from the log and
//! the stored envelopes. Neither route appends an event.

use std::collections::BTreeMap;

use axum::extract::{Path, Query};
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use jarvis_board::{Board, Card, Lane};
use jarvis_events::{Envelope, EventKind, ModelFamily};
use serde::{Deserialize, Serialize};

use crate::board_route;

/// Most hits returned in one response. Further matches set `truncated`.
pub const HIT_LIMIT: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HitSource {
    Board,
    Event,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchHit {
    pub source: HitSource,
    pub project_id: String,
    pub card_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchBody {
    pub query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub hits: Vec<SearchHit>,
    pub truncated: bool,
}

#[derive(Debug, Deserialize)]
struct SearchParams {
    #[serde(default)]
    q: String,
    #[serde(default)]
    project: Option<String>,
}

pub fn router() -> Router {
    Router::new()
        .route("/v1/search", get(search_global))
        .route("/v1/projects/{id}/search", get(search_project))
}

async fn search_global(Query(params): Query<SearchParams>) -> Response {
    run(params.project.as_deref(), &params.q)
}

async fn search_project(
    Path(project_id): Path<String>,
    Query(params): Query<SearchParams>,
) -> Response {
    run(Some(project_id.as_str()), &params.q)
}

fn run(project: Option<&str>, query: &str) -> Response {
    let project = project.filter(|id| !id.is_empty());
    match board_route::with_log(|boards, store| {
        let events = match project {
            Some(id) => store.read_project_events(id)?,
            None => store.read_all()?,
        };
        Ok(collect(project, query, boards, &events))
    }) {
        Ok(body) => json_response(StatusCode::OK, &body),
        Err(err) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": err }),
        ),
    }
}

/// Case-insensitive substring search. Board hits come first, then events.
///
/// `events` should already be ordered by project, card, and `seq`. A blank
/// query matches nothing. `project` limits both the boards and the events.
pub fn collect(
    project: Option<&str>,
    query: &str,
    boards: &BTreeMap<String, Board>,
    events: &[Envelope],
) -> SearchBody {
    let shown = query.trim().to_owned();
    let needle = shown.to_lowercase();
    let project = project.filter(|id| !id.is_empty());
    if needle.is_empty() {
        return SearchBody {
            query: shown,
            project: project.map(str::to_owned),
            hits: Vec::new(),
            truncated: false,
        };
    }

    let mut hits = Vec::new();
    let mut total = 0usize;
    for (project_id, board) in boards {
        if project.is_some_and(|only| only != project_id.as_str()) {
            continue;
        }
        let mut cards: Vec<&Card> = board.cards.values().collect();
        cards.sort_by(|left, right| left.id.cmp(&right.id));
        for card in cards {
            let Some(snippet) = board_snippet(card, &needle) else {
                continue;
            };
            total += 1;
            if hits.len() < HIT_LIMIT {
                hits.push(SearchHit {
                    source: HitSource::Board,
                    project_id: project_id.clone(),
                    card_id: card.id.clone(),
                    lane: Some(lane_name(card.lane)),
                    title: Some(card.title.clone()),
                    event_id: None,
                    seq: None,
                    kind: None,
                    snippet,
                });
            }
        }
    }

    for event in events {
        if project.is_some_and(|only| only != event.corr.project_id.as_str()) {
            continue;
        }
        let Some(snippet) = event_snippet(event, &needle) else {
            continue;
        };
        total += 1;
        if hits.len() >= HIT_LIMIT {
            continue;
        }
        let card = boards
            .get(&event.corr.project_id)
            .and_then(|board| board.cards.get(&event.corr.card_id));
        hits.push(SearchHit {
            source: HitSource::Event,
            project_id: event.corr.project_id.clone(),
            card_id: event.corr.card_id.clone(),
            lane: card.map(|card| lane_name(card.lane)),
            title: card.map(|card| card.title.clone()),
            event_id: Some(event.id.clone()),
            seq: Some(event.seq),
            kind: Some(kind_name(&event.kind)),
            snippet,
        });
    }

    SearchBody {
        query: shown,
        project: project.map(str::to_owned),
        hits,
        truncated: total > HIT_LIMIT,
    }
}

fn board_snippet(card: &Card, needle: &str) -> Option<String> {
    let lane_snake = lane_name(card.lane);
    let family = card
        .author_family
        .as_ref()
        .map(family_text)
        .unwrap_or_default();
    let mut fields = vec![
        card.title.clone(),
        card.id.clone(),
        card.lane.label().to_owned(),
        lane_snake,
        card.agent_id.clone().unwrap_or_default(),
        card.branch.clone().unwrap_or_default(),
        card.needs_input.clone().unwrap_or_default(),
        card.blocked.clone().unwrap_or_default(),
        card.pr.clone().unwrap_or_default(),
        card.gates_note.clone().unwrap_or_default(),
        family,
    ];
    fields.extend(card.lessons.iter().cloned());
    fields.extend(card.touched_paths.iter().cloned());
    first_snippet(&fields, needle)
}

fn event_snippet(event: &Envelope, needle: &str) -> Option<String> {
    let kind_json = serde_json::to_string(&event.kind).unwrap_or_default();
    let fields = [
        kind_json,
        kind_name(&event.kind),
        event.id.clone(),
        event.corr.card_id.clone(),
        event.corr.agent_id.clone().unwrap_or_default(),
    ];
    first_snippet(&fields, needle)
}

fn first_snippet(fields: &[String], needle: &str) -> Option<String> {
    fields.iter().find_map(|field| {
        if field.to_lowercase().contains(needle) {
            Some(snippet(field, needle))
        } else {
            None
        }
    })
}

fn snippet(text: &str, needle: &str) -> String {
    let lower = text.to_lowercase();
    if lower.len() == text.len() {
        if let Some(index) = lower.find(needle) {
            return window(text, index, needle.len());
        }
    }
    clip(text, 160)
}

fn window(text: &str, index: usize, needle_len: usize) -> String {
    let start = char_floor(text, index.saturating_sub(40));
    let end = char_ceil(text, (index + needle_len + 80).min(text.len()));
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.push_str(&text[start..end]);
    if end < text.len() {
        out.push('…');
    }
    out
}

fn clip(text: &str, max_chars: usize) -> String {
    let clipped: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        format!("{clipped}…")
    } else {
        clipped
    }
}

fn char_floor(text: &str, mut index: usize) -> usize {
    if index > text.len() {
        return text.len();
    }
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn char_ceil(text: &str, mut index: usize) -> usize {
    if index > text.len() {
        return text.len();
    }
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

fn lane_name(lane: Lane) -> String {
    serde_json::to_value(lane)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned())
}

fn kind_name(kind: &EventKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|value| {
            value
                .get("type")
                .and_then(|name| name.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "unknown".to_owned())
}

fn family_text(family: &ModelFamily) -> String {
    match family {
        ModelFamily::Other(name) => name.clone(),
        other => serde_json::to_value(other)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default(),
    }
}

fn json_response(status: StatusCode, body: &impl Serialize) -> Response {
    let bytes = serde_json::to_vec(body).expect("search response json");
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(bytes))
        .expect("search response")
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_events::{Correlation, ModelFamily, TaskSize, Workspace};

    fn envelope(id: &str, seq: u64, project: &str, card: &str, kind: EventKind) -> Envelope {
        Envelope {
            id: id.into(),
            seq,
            ts_ms: i64::from(u32::try_from(seq).unwrap_or(u32::MAX)),
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: project.into(),
                card_id: card.into(),
                agent_id: Some("devon".into()),
                ..Correlation::default()
            },
            kind,
        }
    }

    fn started() -> EventKind {
        EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace: Workspace::Worktree {
                path: "/tmp/wt".into(),
            },
            branch: "jarvis/login-card".into(),
        }
    }

    fn fixture() -> (BTreeMap<String, Board>, Vec<Envelope>) {
        let jarvis = vec![
            envelope(
                "s1",
                1,
                "jarvis",
                "login-card",
                EventKind::IdeaCaptured {
                    title: "Fix login form".into(),
                },
            ),
            envelope(
                "s2",
                2,
                "jarvis",
                "login-card",
                EventKind::SpecApproved {
                    spec_ref: "openspec/changes/login".into(),
                    size: TaskSize::S,
                    touched_paths: Vec::new(),
                },
            ),
            envelope("s3", 3, "jarvis", "login-card", EventKind::TaskReady),
            envelope("s4", 4, "jarvis", "login-card", started()),
            envelope(
                "s5",
                5,
                "jarvis",
                "login-card",
                EventKind::AgentNeedsInput {
                    reason: "token only on the prompt".into(),
                },
            ),
            envelope(
                "s6",
                6,
                "jarvis",
                "login-card",
                EventKind::GateResult {
                    gate: "hidden".into(),
                    passed: true,
                    evidence: "evidence-token-zz9".into(),
                    advisory: false,
                },
            ),
            envelope(
                "u1",
                1,
                "jarvis",
                "unrelated-card",
                EventKind::IdeaCaptured {
                    title: "Unrelated notes".into(),
                },
            ),
        ];
        let other = vec![envelope(
            "o1",
            1,
            "other",
            "foreign-card",
            EventKind::IdeaCaptured {
                title: "Foreign card zeta".into(),
            },
        )];
        let mut boards = BTreeMap::new();
        let mut jarvis_board = Board::default();
        jarvis_board.apply_all(&jarvis);
        let mut other_board = Board::default();
        other_board.apply_all(&other);
        boards.insert("jarvis".into(), jarvis_board);
        boards.insert("other".into(), other_board);
        let mut events = jarvis;
        events.extend(other);
        (boards, events)
    }

    /// One query returns board hits and event hits together.
    #[test]
    fn one_query_returns_board_hits_and_event_hits_together() {
        let (boards, events) = fixture();
        let body = collect(Some("jarvis"), "Fix login form", &boards, &events);
        assert!(body
            .hits
            .iter()
            .any(|hit| hit.source == HitSource::Board && hit.card_id == "login-card"));
        assert!(body
            .hits
            .iter()
            .any(|hit| hit.source == HitSource::Event && hit.event_id.as_deref() == Some("s1")));
        assert!(body.hits.iter().all(|hit| hit.project_id == "jarvis"));
    }

    /// A card title match is a board hit that names the card and its lane.
    #[test]
    fn given_a_card_title_when_search_runs_then_a_board_hit_names_the_card_and_lane() {
        let (boards, events) = fixture();
        let body = collect(Some("jarvis"), "Fix login form", &boards, &events);
        let hit = body
            .hits
            .iter()
            .find(|hit| hit.source == HitSource::Board)
            .expect("board hit");
        assert_eq!(hit.card_id, "login-card");
        assert_eq!(hit.lane.as_deref(), Some("needs_you"));
        assert_eq!(hit.title.as_deref(), Some("Fix login form"));
    }

    /// A lane label match is a board hit even when the event text does not contain that label.
    #[test]
    fn given_a_lane_label_when_search_runs_then_the_board_hit_is_returned_without_an_event_hit() {
        let (boards, events) = fixture();
        let body = collect(Some("jarvis"), "Needs you", &boards, &events);
        assert!(!body.hits.is_empty());
        assert!(body.hits.iter().all(|hit| hit.source == HitSource::Board));
        assert!(body
            .hits
            .iter()
            .any(|hit| hit.card_id == "login-card" && hit.lane.as_deref() == Some("needs_you")));
    }

    /// An event field that is not on the card is an event hit and not a board hit.
    #[test]
    fn given_an_event_field_absent_from_the_card_when_search_runs_then_the_hit_source_is_event() {
        let (boards, events) = fixture();
        let body = collect(Some("jarvis"), "evidence-token-zz9", &boards, &events);
        assert_eq!(body.hits.len(), 1);
        let hit = &body.hits[0];
        assert_eq!(hit.source, HitSource::Event);
        assert_eq!(hit.event_id.as_deref(), Some("s6"));
        assert_eq!(hit.kind.as_deref(), Some("gate_result"));
        assert_eq!(hit.card_id, "login-card");
        assert!(!body.hits.iter().any(|hit| hit.source == HitSource::Board));
    }

    /// A blank query returns no hits.
    #[test]
    fn given_a_blank_query_when_search_runs_then_there_are_no_hits() {
        let (boards, events) = fixture();
        let body = collect(None, "   ", &boards, &events);
        assert!(body.hits.is_empty());
        assert!(!body.truncated);
    }

    /// A query that matches nothing returns no hits.
    #[test]
    fn given_a_query_that_matches_nothing_when_search_runs_then_hits_are_empty() {
        let (boards, events) = fixture();
        let body = collect(None, "no-such-token", &boards, &events);
        assert!(body.hits.is_empty());
        assert!(!body.truncated);
    }

    /// A project filter omits other projects.
    #[test]
    fn given_a_project_filter_when_search_runs_then_other_projects_are_absent() {
        let (boards, events) = fixture();
        let body = collect(Some("jarvis"), "Foreign card zeta", &boards, &events);
        assert!(body.hits.is_empty(), "{body:?}");
    }

    /// No project filter includes every project.
    #[test]
    fn given_no_project_filter_when_search_runs_then_every_project_is_included() {
        let (boards, events) = fixture();
        let body = collect(None, "Foreign card zeta", &boards, &events);
        assert!(body
            .hits
            .iter()
            .any(|hit| hit.project_id == "other" && hit.card_id == "foreign-card"));
    }

    /// More than 50 matches sets truncated and returns 50 hits.
    #[test]
    fn when_more_than_50_matches_exist_then_the_response_is_truncated() {
        let mut events = Vec::new();
        for index in 0..51 {
            events.push(envelope(
                &format!("b{index:02}"),
                1,
                "jarvis",
                &format!("c{index:02}"),
                EventKind::IdeaCaptured {
                    title: format!("bulk-hit {index:02}"),
                },
            ));
        }
        let mut board = Board::default();
        board.apply_all(&events);
        let mut boards = BTreeMap::new();
        boards.insert("jarvis".into(), board);
        let body = collect(Some("jarvis"), "bulk-hit", &boards, &events);
        assert_eq!(body.hits.len(), HIT_LIMIT);
        assert!(body.truncated);
        assert!(body.hits.iter().all(|hit| hit.source == HitSource::Board));
        assert_eq!(body.hits[0].card_id, "c00");
        assert!(body.hits.iter().all(|hit| hit.card_id != "c50"));
    }
}
