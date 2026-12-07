//! Create and clean up card git worktrees.
//!
//! `POST /v1/worktrees` runs `WorktreeProvider::ensure`.
//! `POST /v1/worktrees/archive` copies head, status, and diffstat and starts
//! the retention clock. `POST /v1/worktrees/reap` removes worktrees whose
//! deadline has arrived. `POST /v1/worktrees/cleanup` prunes missing
//! registrations and unrecorded worktrees under the data directory.
//!
//! These routes do not append board events. `mock` is false: the worktree is
//! created with git. `JARVIS_WORKTREE_RETENTION_MS` overrides the 24 hour
//! default so a test can reap without waiting.

use std::path::PathBuf;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use jarvis_workspace::{
    Workspace, WorkspaceError, WorkspaceProvider, WorkspaceSpec, WorktreeDisposition,
    WorktreeProvider, WORKTREE_RETENTION_MS,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::board_route;

pub fn router() -> Router {
    Router::new()
        .route("/v1/worktrees", post(create))
        .route("/v1/worktrees/archive", post(archive))
        .route("/v1/worktrees/reap", post(reap))
        .route("/v1/worktrees/cleanup", post(cleanup))
}

#[derive(Deserialize)]
struct CreateBody {
    card_id: String,
    slug: String,
    repo_id: String,
    repo_path: String,
    base_commit: String,
}

#[derive(Deserialize)]
struct ArchiveBody {
    repo_id: String,
    card_id: String,
    disposition: String,
    now_ms: u64,
}

#[derive(Deserialize)]
struct ReapBody {
    now_ms: u64,
}

#[derive(Deserialize)]
struct CleanupBody {
    repo_path: String,
}

async fn create(Json(body): Json<CreateBody>) -> Response {
    let data_dir = match data_dir() {
        Ok(dir) => dir,
        Err(response) => return response,
    };
    let spec = WorkspaceSpec {
        card_id: body.card_id,
        slug: body.slug,
        repo_id: body.repo_id,
        repo_path: PathBuf::from(body.repo_path),
        base_commit: body.base_commit,
    };
    let retention = retention_from_env();
    let result = tokio::task::spawn_blocking(move || {
        WorktreeProvider::new(data_dir)
            .with_retention(retention)
            .ensure(&spec)
    })
    .await;
    match result {
        Ok(Ok(workspace)) => json_status(StatusCode::CREATED, workspace_json(&workspace)),
        Ok(Err(err)) => error_response(err),
        Err(err) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": err.to_string()}),
        ),
    }
}

async fn archive(Json(body): Json<ArchiveBody>) -> Response {
    let Some(disposition) = parse_disposition(&body.disposition) else {
        return json_status(
            StatusCode::BAD_REQUEST,
            json!({"error": "disposition must be merged or dropped"}),
        );
    };
    let data_dir = match data_dir() {
        Ok(dir) => dir,
        Err(response) => return response,
    };
    let id = format!("{}/{}", body.repo_id, body.card_id);
    let now_ms = body.now_ms;
    let retention = retention_from_env();
    let result = tokio::task::spawn_blocking(move || {
        WorktreeProvider::new(data_dir)
            .with_retention(retention)
            .archive_for_disposal(&id, disposition, now_ms)
    })
    .await;
    match result {
        Ok(Ok(workspace)) => json_status(StatusCode::OK, workspace_json(&workspace)),
        Ok(Err(err)) => error_response(err),
        Err(err) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": err.to_string()}),
        ),
    }
}

async fn reap(Json(body): Json<ReapBody>) -> Response {
    let data_dir = match data_dir() {
        Ok(dir) => dir,
        Err(response) => return response,
    };
    let now_ms = body.now_ms;
    let retention = retention_from_env();
    let result = tokio::task::spawn_blocking(move || {
        WorktreeProvider::new(data_dir)
            .with_retention(retention)
            .reap(now_ms)
    })
    .await;
    match result {
        Ok(Ok(reaped)) => {
            let rows: Vec<Value> = reaped
                .into_iter()
                .map(|item| {
                    json!({
                        "id": item.id,
                        "archive_path": item.archive_path,
                    })
                })
                .collect();
            json_status(StatusCode::OK, json!({"reaped": rows, "mock": false}))
        }
        Ok(Err(err)) => error_response(err),
        Err(err) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": err.to_string()}),
        ),
    }
}

async fn cleanup(Json(body): Json<CleanupBody>) -> Response {
    let data_dir = match data_dir() {
        Ok(dir) => dir,
        Err(response) => return response,
    };
    let repo_path = PathBuf::from(body.repo_path);
    let retention = retention_from_env();
    let result = tokio::task::spawn_blocking(move || {
        WorktreeProvider::new(data_dir)
            .with_retention(retention)
            .cleanup(&repo_path)
    })
    .await;
    match result {
        Ok(Ok(report)) => json_status(
            StatusCode::OK,
            json!({
                "pruned_records": report.pruned_records,
                "removed_unrecorded": report.removed_unrecorded,
                "mock": false,
            }),
        ),
        Ok(Err(err)) => error_response(err),
        Err(err) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": err.to_string()}),
        ),
    }
}

fn data_dir() -> Result<PathBuf, Response> {
    board_route::data_dir()
        .map_err(|err| json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})))
}

fn retention_from_env() -> u64 {
    std::env::var("JARVIS_WORKTREE_RETENTION_MS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(WORKTREE_RETENTION_MS)
}

fn parse_disposition(value: &str) -> Option<WorktreeDisposition> {
    match value {
        "merged" => Some(WorktreeDisposition::Merged),
        "dropped" => Some(WorktreeDisposition::Dropped),
        _ => None,
    }
}

fn workspace_json(workspace: &Workspace) -> Value {
    json!({
        "id": workspace.id,
        "path": workspace.path,
        "branch": workspace.branch,
        "base_commit": workspace.base_commit,
        "state": workspace.state,
        "disposition": workspace.disposition,
        "destroy_after_ms": workspace.destroy_after_ms,
        "archive_path": workspace.archive_path,
        "mock": false,
    })
}

fn error_response(err: WorkspaceError) -> Response {
    let status = match &err {
        WorkspaceError::NotFound { .. } => StatusCode::NOT_FOUND,
        WorkspaceError::Invalid { .. } => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    json_status(status, json!({"error": err.to_string()}))
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}
