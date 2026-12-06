//! `POST /v1/cards/{id}/start` for Claude Code.
//!
//! A Ready card gets a worktree, a PTY running the Claude Code binary, and a
//! `session.start` sent to the provider sidecar. The sidecar's `session.started`
//! line is what becomes `agent_started`. If Claude Code is missing or logged
//! out, the route returns 424 and does not move the card.

use std::path::PathBuf;
use std::sync::OnceLock;

use axum::extract::{Json, Path as UrlPath};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use jarvis_board::Lane;
use jarvis_pty::{PtyManager, SessionOwner, Size, SpawnRequest};
use jarvis_workspace::{WorkspaceProvider, WorkspaceSpec, WorktreeProvider};
use serde::Deserialize;
use serde_json::json;

use crate::board_route;
use crate::sidecar;

static PTY: OnceLock<PtyManager> = OnceLock::new();

/// Process-wide terminals. Card start and the attach route share this.
pub fn pty_manager() -> PtyManager {
    PTY.get_or_init(PtyManager::new).clone()
}

pub fn router() -> Router {
    Router::new().route("/v1/cards/{id}/start", post(start_card))
}

#[derive(Deserialize)]
struct StartBody {
    agent_id: String,
    project_id: String,
    org_id: String,
    repo_id: String,
    repo_path: String,
    slug: String,
    base_commit: String,
}

async fn start_card(UrlPath(card_id): UrlPath<String>, Json(body): Json<StartBody>) -> Response {
    if body.agent_id != "claude-code" {
        return json_status(
            StatusCode::BAD_REQUEST,
            json!({"error": "unsupported agent"}),
        );
    }
    let lane = match board_route::card_lane(&body.project_id, &card_id) {
        Ok(Some(lane)) => lane,
        Ok(None) => {
            return json_status(StatusCode::NOT_FOUND, json!({"error": "unknown card"}));
        }
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    if lane != Lane::Ready {
        return json_status(StatusCode::CONFLICT, json!({"lane": lane}));
    }

    let claude = match tokio::task::spawn_blocking(probe_claude).await {
        Ok(Ok(path)) => path,
        Ok(Err(reason)) => {
            return json_status(
                StatusCode::FAILED_DEPENDENCY,
                json!({"error": format!("claude code not available: {reason}")}),
            );
        }
        Err(err) => {
            return json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": err.to_string()}),
            );
        }
    };

    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    let spec = WorkspaceSpec {
        card_id: card_id.clone(),
        slug: body.slug,
        repo_id: body.repo_id,
        repo_path: PathBuf::from(body.repo_path),
        base_commit: body.base_commit,
    };
    let workspace =
        match tokio::task::spawn_blocking(move || WorktreeProvider::new(data_dir).ensure(&spec))
            .await
        {
            Ok(Ok(workspace)) => workspace,
            Ok(Err(err)) => {
                return json_status(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({"error": err.to_string()}),
                );
            }
            Err(err) => {
                return json_status(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({"error": err.to_string()}),
                );
            }
        };

    let terminal = match pty_manager().spawn(SpawnRequest {
        cwd: workspace.path.clone(),
        env: Vec::new(),
        program: claude.as_os_str().to_os_string(),
        args: Vec::new(),
        size: Size { cols: 80, rows: 24 },
        owner: SessionOwner::Agent,
    }) {
        Ok(id) => id,
        Err(err) => {
            return json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": err.to_string()}),
            );
        }
    };

    let command = json!({
        "type": "session.start",
        "cardId": card_id,
        "orgId": body.org_id,
        "projectId": body.project_id,
        "agentId": body.agent_id,
        "family": "anthropic",
        "branch": workspace.branch,
        "cwd": workspace.path,
    });
    let line = match serde_json::to_string(&command) {
        Ok(line) => line,
        Err(err) => {
            return json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": err.to_string()}),
            );
        }
    };
    if let Err(err) = sidecar::send_to_sidecar(&line).await {
        return json_status(StatusCode::SERVICE_UNAVAILABLE, json!({"error": err}));
    }

    json_status(
        StatusCode::CREATED,
        json!({
            "card_id": card_id,
            "agent_id": "claude-code",
            "terminal_id": terminal.as_str(),
            "workspace": workspace.path,
            "branch": workspace.branch,
        }),
    )
}

/// `Ok` is the Claude Code binary. `Err` is the reason after `claude code not available:`.
fn probe_claude() -> Result<PathBuf, String> {
    let bin = if let Some(explicit) = std::env::var_os("JARVIS_CLAUDE_BIN") {
        let path = PathBuf::from(explicit);
        if !path.is_file() {
            return Err("not installed".to_owned());
        }
        path
    } else {
        which("claude").ok_or_else(|| "not installed".to_owned())?
    };
    let output = std::process::Command::new(&bin)
        .args(["auth", "status"])
        .output()
        .map_err(|_| "not installed".to_owned())?;
    if output.status.success() {
        return Ok(bin);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let reason = stderr.trim();
    if reason.is_empty() || reason.to_ascii_lowercase().contains("logged") {
        Err("not logged in".to_owned())
    } else {
        Err(reason.to_owned())
    }
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        let candidate = dir.join(name);
        candidate.is_file().then_some(candidate)
    })
}

fn json_status(status: StatusCode, body: serde_json::Value) -> Response {
    (status, Json(body)).into_response()
}
