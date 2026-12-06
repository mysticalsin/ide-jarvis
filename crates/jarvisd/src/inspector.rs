//! Card inspector: workspace, terminal id, event timeline, and the worktree diff.
//!
//! `GET /v1/cards/{id}/diff` returns the git unified diff plus one entry per
//! file and hunk. `POST /v1/cards/{id}/hunks` records accept, reject, or
//! comment-to-agent. A comment is written into the card's terminal when one
//! is running; otherwise the event's `agent_handoff` is `mock`.

use std::path::Path;
use std::process::Command;

use axum::extract::{Path as UrlPath, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Json;
use axum::Router;
use jarvis_events::{AgentHandoff, Envelope, EventKind, HunkAction};
use jarvis_pty::SessionId;
use jarvis_workspace::{Workspace, WorkspaceError, WorktreeProvider};
use serde::Deserialize;
use serde::Serialize;

use crate::board_route;
use crate::hunks::{self, DiffFile};
use crate::sessions;
use crate::start;

#[derive(Deserialize)]
struct ProjectQuery {
    project_id: String,
}

pub fn router() -> Router {
    Router::new()
        .route("/v1/cards/{id}/inspector", get(inspector))
        .route("/v1/cards/{id}/diff", get(diff))
        .route("/v1/cards/{id}/hunks", post(decide_hunk))
}

#[derive(Serialize)]
struct InspectorBody {
    card_id: String,
    project_id: String,
    terminal_id: Option<String>,
    workspace: Option<WorkspaceBody>,
    events: Vec<Envelope>,
}

#[derive(Serialize)]
struct WorkspaceBody {
    path: String,
    branch: String,
    base_commit: String,
}

async fn inspector(
    UrlPath(card_id): UrlPath<String>,
    Query(query): Query<ProjectQuery>,
) -> Response {
    let events = match board_route::card_events(&card_id) {
        Ok(events) => events,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let workspace = match workspace_for(&card_id) {
        Ok(workspace) => workspace,
        Err(fail) => return lookup_error(fail),
    };
    let terminal_id = sessions::terminal(&card_id);
    json(
        StatusCode::OK,
        &InspectorBody {
            card_id,
            project_id: query.project_id,
            terminal_id,
            workspace: workspace.as_ref().map(workspace_body),
            events,
        },
    )
}

async fn diff(UrlPath(card_id): UrlPath<String>, Query(_query): Query<ProjectQuery>) -> Response {
    match diff_payload(&card_id) {
        Ok(body) => json(StatusCode::OK, &body),
        Err(DiffError::Missing) => error(StatusCode::NOT_FOUND, "no workspace yet"),
        Err(DiffError::Ambiguous(err)) => error(StatusCode::CONFLICT, err),
        Err(DiffError::Message(err)) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

#[derive(Deserialize)]
struct HunkBody {
    project_id: String,
    hunk_id: String,
    path: String,
    action: String,
    #[serde(default)]
    comment: Option<String>,
}

#[derive(Serialize)]
struct DecideBody {
    id: String,
    action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_handoff: Option<String>,
    lane: String,
}

async fn decide_hunk(UrlPath(card_id): UrlPath<String>, Json(body): Json<HunkBody>) -> Response {
    let events = match board_route::card_events(&card_id) {
        Ok(events) => events,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let Some(first) = events.first() else {
        return error(StatusCode::NOT_FOUND, "unknown card");
    };
    if first.corr.project_id != body.project_id {
        return error(StatusCode::NOT_FOUND, "unknown card");
    }
    let org_id = first.corr.org_id.clone();

    let payload = match diff_payload(&card_id) {
        Ok(payload) => payload,
        Err(DiffError::Missing) => return error(StatusCode::NOT_FOUND, "no workspace yet"),
        Err(DiffError::Ambiguous(err)) => return error(StatusCode::CONFLICT, err),
        Err(DiffError::Message(err)) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let Some(hunk_path) = payload.files.iter().find_map(|file| {
        file.hunks
            .iter()
            .any(|hunk| hunk.id == body.hunk_id)
            .then(|| file.path.clone())
    }) else {
        return error(StatusCode::NOT_FOUND, "hunk is not in the diff");
    };
    if hunk_path != body.path {
        return error(StatusCode::BAD_REQUEST, "hunk is not in that file");
    }

    let action = match body.action.as_str() {
        "accept" => HunkAction::Accept,
        "reject" => HunkAction::Reject,
        "comment" => HunkAction::Comment,
        _ => {
            return error(
                StatusCode::BAD_REQUEST,
                "action must be accept, reject, or comment",
            )
        }
    };
    let comment = if action == HunkAction::Comment {
        let text = body.comment.unwrap_or_default().trim().to_owned();
        if text.is_empty() {
            return error(StatusCode::BAD_REQUEST, "comment is empty");
        }
        Some(text)
    } else {
        None
    };
    let handoff = if action == HunkAction::Comment {
        let text = comment.clone().unwrap_or_default();
        Some(deliver_comment(&card_id, &body.path, &body.hunk_id, &text))
    } else {
        None
    };
    let action_name = match action {
        HunkAction::Accept => "accept",
        HunkAction::Reject => "reject",
        HunkAction::Comment => "comment",
    };
    let handoff_name = handoff.map(|value| match value {
        AgentHandoff::Sent => "sent",
        AgentHandoff::Mock => "mock",
    });
    let kind = EventKind::HunkDecision {
        path: body.path,
        hunk_id: body.hunk_id,
        action,
        comment,
        agent_handoff: handoff,
    };
    let event = match board_route::append_kind("hunk", &org_id, &body.project_id, &card_id, kind) {
        Ok(event) => event,
        Err(err) => {
            let status = if err.contains("UnknownCard") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::CONFLICT
            };
            return error(status, err);
        }
    };
    let lane = match board_route::card_lane(&body.project_id, &card_id) {
        Ok(Some(lane)) => lane_name(lane),
        Ok(None) => "unknown".to_owned(),
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    json(
        StatusCode::CREATED,
        &DecideBody {
            id: event.id,
            action: action_name.to_owned(),
            agent_handoff: handoff_name.map(str::to_owned),
            lane,
        },
    )
}

/// Write the comment into the card terminal when one is running.
/// `Mock` means the bytes were not delivered.
fn deliver_comment(card_id: &str, path: &str, hunk_id: &str, comment: &str) -> AgentHandoff {
    let Some(terminal) = sessions::terminal(card_id) else {
        return AgentHandoff::Mock;
    };
    let line = format!("\n[hunk comment] {path} {hunk_id}\n{comment}\n");
    match start::pty_manager().write(&SessionId::new(terminal), line.as_bytes()) {
        Ok(()) => AgentHandoff::Sent,
        Err(_) => AgentHandoff::Mock,
    }
}

fn lane_name(lane: jarvis_board::Lane) -> String {
    serde_json::to_value(lane)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned())
}

enum DiffError {
    Missing,
    Ambiguous(String),
    Message(String),
}

fn diff_payload(card_id: &str) -> Result<DiffBody, DiffError> {
    let workspace = match workspace_for(card_id) {
        Ok(workspace) => workspace,
        Err(LookupFail::Ambiguous(message)) => return Err(DiffError::Ambiguous(message)),
        Err(LookupFail::Unavailable(message)) => return Err(DiffError::Message(message)),
    };
    let Some(workspace) = workspace else {
        return Err(DiffError::Missing);
    };
    let text = worktree_diff(&workspace).map_err(DiffError::Message)?;
    let events = board_route::card_events(card_id).map_err(DiffError::Message)?;
    Ok(DiffBody {
        files: files_with_decisions(&hunks::parse_unified_diff(&text), &events),
        diff: text,
        source: "worktree",
    })
}

#[derive(Serialize)]
struct DiffBody {
    diff: String,
    source: &'static str,
    files: Vec<FileBody>,
}

#[derive(Serialize)]
struct FileBody {
    path: String,
    hunks: Vec<HunkBodyOut>,
}

#[derive(Serialize)]
struct HunkBodyOut {
    id: String,
    header: String,
    body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    decision: Option<DecisionBody>,
}

#[derive(Serialize)]
struct DecisionBody {
    action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_handoff: Option<String>,
    event_id: String,
}

fn files_with_decisions(files: &[DiffFile], events: &[Envelope]) -> Vec<FileBody> {
    files
        .iter()
        .map(|file| FileBody {
            path: file.path.clone(),
            hunks: file
                .hunks
                .iter()
                .map(|hunk| HunkBodyOut {
                    id: hunk.id.clone(),
                    header: hunk.header.clone(),
                    body: hunk.body.clone(),
                    decision: latest_decision(&hunk.id, events),
                })
                .collect(),
        })
        .collect()
}

fn latest_decision(hunk_id: &str, events: &[Envelope]) -> Option<DecisionBody> {
    events.iter().rev().find_map(|event| match &event.kind {
        EventKind::HunkDecision {
            hunk_id: id,
            action,
            comment,
            agent_handoff,
            ..
        } if id == hunk_id => Some(DecisionBody {
            action: match action {
                HunkAction::Accept => "accept",
                HunkAction::Reject => "reject",
                HunkAction::Comment => "comment",
            }
            .to_owned(),
            comment: comment.clone(),
            agent_handoff: agent_handoff.map(|value| {
                match value {
                    AgentHandoff::Sent => "sent",
                    AgentHandoff::Mock => "mock",
                }
                .to_owned()
            }),
            event_id: event.id.clone(),
        }),
        _ => None,
    })
}

pub(crate) enum LookupFail {
    Unavailable(String),
    Ambiguous(String),
}

pub(crate) fn workspace_for(card_id: &str) -> Result<Option<Workspace>, LookupFail> {
    let data = board_route::data_dir().map_err(LookupFail::Unavailable)?;
    let provider = WorktreeProvider::new(data);
    match provider.unique_for_card(card_id) {
        Ok(workspace) => Ok(workspace),
        Err(WorkspaceError::AmbiguousCard { card_id }) => Err(LookupFail::Ambiguous(format!(
            "card {card_id} is recorded for more than one repo"
        ))),
        Err(err) => Err(LookupFail::Unavailable(err.to_string())),
    }
}

pub(crate) fn lookup_error(fail: LookupFail) -> Response {
    match fail {
        LookupFail::Ambiguous(message) => error(StatusCode::CONFLICT, message),
        LookupFail::Unavailable(message) => error(StatusCode::INTERNAL_SERVER_ERROR, message),
    }
}

fn workspace_body(workspace: &Workspace) -> WorkspaceBody {
    WorkspaceBody {
        path: workspace.path.display().to_string(),
        branch: workspace.branch.clone(),
        base_commit: workspace.base_commit.clone(),
    }
}

fn worktree_diff(workspace: &Workspace) -> Result<String, String> {
    let tracked = git(
        &workspace.path,
        &["diff", "--no-ext-diff", &workspace.base_commit],
    )?;
    let untracked = git(
        &workspace.path,
        &["ls-files", "--others", "--exclude-standard"],
    )?;
    let mut text = tracked;
    for name in untracked.lines().filter(|line| !line.is_empty()) {
        let path = workspace.path.join(name);
        let body = std::fs::read_to_string(&path).unwrap_or_default();
        hunks::append_untracked(&mut text, name, &body);
    }
    Ok(text)
}

fn git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|err| err.to_string())?;
    if !output.status.success() && output.stdout.is_empty() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn json(status: StatusCode, body: &impl Serialize) -> Response {
    (status, Json(body)).into_response()
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({"error": message.into()}))).into_response()
}
