//! `GET /v1/cards/{id}/pr-review`
//!
//! Read-only review of a card's recorded pull request. The patch is the local
//! git diff of the card worktree against its base commit, through
//! `jarvis_workspace::diff_against_base`. This route does not call a forge
//! API, does not accept or reject hunks, and does not append events.
//! Review actions are a MOCK scaffold.

use axum::extract::{Path as UrlPath, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use axum::Router;
use jarvis_workspace::{diff_against_base, DiffFile};
use serde::Deserialize;
use serde::Serialize;

use crate::board_route;
use crate::inspector;

const MOCK_LABEL: &str = "MOCK";
const NO_WORKSPACE: &str = "no workspace yet";
const NO_PULL_REQUEST: &str = "no pull request";
const NO_CHANGES: &str = "no changes against the base commit";
const GIT_NOTE: &str = "Local git diff of the worktree against the base commit.";

#[derive(Deserialize)]
struct ProjectQuery {
    project_id: String,
}

pub fn router() -> Router {
    Router::new().route("/v1/cards/{id}/pr-review", get(pr_review))
}

#[derive(Serialize)]
struct PrReviewBody {
    card_id: String,
    read_only: bool,
    mock_actions: bool,
    label: &'static str,
    pr: Option<String>,
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_commit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    head_sha: Option<String>,
    files: Vec<DiffFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    empty: Option<String>,
}

async fn pr_review(
    UrlPath(card_id): UrlPath<String>,
    Query(query): Query<ProjectQuery>,
) -> Response {
    let view = match board_route::card_view(&query.project_id, &card_id) {
        Ok(view) => view,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let workspace = match inspector::workspace_for(&card_id) {
        Ok(workspace) => workspace,
        Err(fail) => return inspector::lookup_error(fail),
    };
    if view.is_none() && workspace.is_none() {
        return error(StatusCode::NOT_FOUND, "unknown card");
    }
    let pr = view.and_then(|card| card.pr);
    let Some(workspace) = workspace else {
        return json(scaffold(&card_id, pr, Some(NO_WORKSPACE.to_owned())));
    };
    let Some(pr) = pr else {
        return json(scaffold(&card_id, None, Some(NO_PULL_REQUEST.to_owned())));
    };
    let path = workspace.path.clone();
    let base = workspace.base_commit.clone();
    let diff = match tokio::task::spawn_blocking(move || diff_against_base(&path, &base)).await {
        Ok(Ok(diff)) => diff,
        Ok(Err(err)) => return error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    let empty = if diff.files.is_empty() {
        Some(NO_CHANGES.to_owned())
    } else {
        None
    };
    json(PrReviewBody {
        card_id,
        read_only: true,
        mock_actions: true,
        label: MOCK_LABEL,
        pr: Some(pr),
        source: "git",
        note: Some(GIT_NOTE),
        base_commit: Some(diff.base_commit),
        head_sha: Some(diff.head_sha),
        files: diff.files,
        empty,
    })
}

fn scaffold(card_id: &str, pr: Option<String>, empty: Option<String>) -> PrReviewBody {
    PrReviewBody {
        card_id: card_id.to_owned(),
        read_only: true,
        mock_actions: true,
        label: MOCK_LABEL,
        pr,
        source: "none",
        note: None,
        base_commit: None,
        head_sha: None,
        files: Vec::new(),
        empty,
    }
}

fn json(body: PrReviewBody) -> Response {
    (StatusCode::OK, Json(body)).into_response()
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({"error": message.into()}))).into_response()
}
