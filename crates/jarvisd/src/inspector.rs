//! Card inspector: workspace, terminal id, event timeline, and the worktree diff.

use std::path::Path;
use std::process::Command;

use axum::extract::{Path as UrlPath, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use axum::Router;
use jarvis_events::Envelope;
use jarvis_workspace::{Workspace, WorkspaceProvider, WorktreeProvider};
use serde::Deserialize;
use serde::Serialize;

use crate::board_route;
use crate::sessions;

#[derive(Deserialize)]
struct ProjectQuery {
    project_id: String,
}

pub fn router() -> Router {
    Router::new()
        .route("/v1/cards/{id}/inspector", get(inspector))
        .route("/v1/cards/{id}/diff", get(diff))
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
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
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
    let workspace = match workspace_for(&card_id) {
        Ok(Some(workspace)) => workspace,
        Ok(None) => return error(StatusCode::NOT_FOUND, "no workspace yet"),
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    match worktree_diff(&workspace) {
        Ok(text) => json(StatusCode::OK, &DiffBody { diff: text }),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

#[derive(Serialize)]
struct DiffBody {
    diff: String,
}

fn workspace_for(card_id: &str) -> Result<Option<Workspace>, String> {
    let data = board_route::data_dir()?;
    let provider = WorktreeProvider::new(data);
    let listed = provider.list().map_err(|err| err.to_string())?;
    Ok(listed
        .into_iter()
        .find(|workspace| workspace.card_id == card_id))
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
        text.push_str(&format!("diff --git a/{name} b/{name}\nnew file mode 100644\n--- /dev/null\n+++ b/{name}\n{body}"));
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
