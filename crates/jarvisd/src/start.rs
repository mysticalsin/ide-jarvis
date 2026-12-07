//! `POST /v1/cards/{id}/start` for Claude Code and Codex.
//!
//! A Ready card gets a worktree, a PTY running that agent's binary, and a
//! `session.start` sent to the provider sidecar. The sidecar's `session.started`
//! line is what becomes `agent_started`. If the binary is missing or logged
//! out, the route returns 424 and does not move the card.
//!
//! The PTY does not write the event log. After a successful spawn, `jarvisd`
//! reads the session's heuristic channel and appends `agent_needs_input` or
//! `agent_resumed` when the card's lane allows it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use axum::extract::{Json, Path as UrlPath};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use jarvis_board::Lane;
use jarvis_pty::{PtyManager, SessionLabel, SessionOwner, Size, SpawnRequest};
use jarvis_workspace::{WorkspaceProvider, WorkspaceSpec, WorktreeProvider};
use serde::Deserialize;
use serde_json::json;

use crate::board_route;
use crate::sidecar;

static PTY: OnceLock<PtyManager> = OnceLock::new();

/// Open `data_dir/scrollback.sqlite` before the terminal routes are mounted.
pub fn install_scrollback(data_dir: &Path) -> Result<(), String> {
    let path = data_dir.join(jarvis_pty::SCROLLBACK_FILE);
    let manager = PtyManager::open(&path)
        .map_err(|err| format!("cannot open scrollback {}: {err}", path.display()))?;
    PTY.set(manager)
        .map_err(|_| "scrollback store was already opened".to_owned())
}

/// Process-wide terminals. Card start and the attach route share this.
pub fn pty_manager() -> PtyManager {
    PTY.get()
        .cloned()
        .expect("jarvisd::init must open the scrollback store before terminals are served")
}

pub fn router() -> Router {
    Router::new()
        .route("/v1/cards/{id}/start", post(start_card))
        .route("/v1/cards/{id}/answer", post(answer_card))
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

pub(crate) struct Agent {
    pub id: &'static str,
    pub program: &'static str,
    pub bin_env: &'static str,
    pub family: &'static str,
    pub unavailable: &'static str,
}

const AGENTS: &[Agent] = &[
    Agent {
        id: "claude-code",
        program: "claude",
        bin_env: "JARVIS_CLAUDE_BIN",
        family: "anthropic",
        unavailable: "claude code not available",
    },
    Agent {
        id: "codex",
        program: "codex",
        bin_env: "JARVIS_CODEX_BIN",
        family: "open_ai",
        unavailable: "codex not available",
    },
];

/// Agents the daemon will start. `JARVIS_AGENTS` is a comma-separated id list;
/// when it is unset, Claude Code and Codex are both registered.
pub(crate) fn registered_agents() -> Vec<&'static Agent> {
    match std::env::var("JARVIS_AGENTS") {
        Err(_) => AGENTS.iter().collect(),
        Ok(raw) => {
            let ids: Vec<&str> = raw
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .collect();
            AGENTS
                .iter()
                .filter(|agent| ids.contains(&agent.id))
                .collect()
        }
    }
}

async fn start_card(UrlPath(card_id): UrlPath<String>, Json(body): Json<StartBody>) -> Response {
    let Some(agent) = registered_agents()
        .into_iter()
        .find(|agent| agent.id == body.agent_id)
    else {
        return json_status(
            StatusCode::BAD_REQUEST,
            json!({"error": "unsupported agent"}),
        );
    };
    let unavailable = agent.unavailable;
    let family = agent.family;
    let agent_id = agent.id.to_owned();
    let bin_env = agent.bin_env.to_owned();
    let program = agent.program.to_owned();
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

    let binary = match tokio::task::spawn_blocking(move || probe(&bin_env, &program)).await {
        Ok(Ok(path)) => path,
        Ok(Err(reason)) => {
            return json_status(
                StatusCode::FAILED_DEPENDENCY,
                json!({"error": format!("{unavailable}: {reason}")}),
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
        program: binary.as_os_str().to_os_string(),
        args: vec![OsString::from(&agent_id)],
        size: Size { cols: 80, rows: 24 },
        owner: SessionOwner::Agent,
        label: SessionLabel {
            project_id: body.project_id.clone(),
            card_id: card_id.clone(),
            agent_id: agent_id.clone(),
        },
    }) {
        Ok(id) => {
            crate::sessions::remember(crate::sessions::SessionBinding {
                card_id: card_id.clone(),
                terminal_id: id.as_str().to_owned(),
                agent_id: agent_id.clone(),
                family: family.to_owned(),
                project_id: body.project_id.clone(),
            });
            crate::needs_input::watch(crate::needs_input::Watch {
                session: id.clone(),
                org_id: body.org_id.clone(),
                project_id: body.project_id.clone(),
                card_id: card_id.clone(),
                agent_id: agent_id.clone(),
            });
            id
        }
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
        "agentId": agent_id,
        "family": family,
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
            "agent_id": agent_id,
            "terminal_id": terminal.as_str(),
            "workspace": workspace.path,
            "branch": workspace.branch,
        }),
    )
}

#[derive(Deserialize)]
struct AnswerBody {
    action: String,
    #[serde(default)]
    text: String,
    project_id: String,
}

async fn answer_card(UrlPath(card_id): UrlPath<String>, Json(body): Json<AnswerBody>) -> Response {
    let lane = match board_route::card_lane(&body.project_id, &card_id) {
        Ok(Some(lane)) => lane,
        Ok(None) => return json_status(StatusCode::NOT_FOUND, json!({"error": "unknown card"})),
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    if lane != Lane::NeedsYou {
        return json_status(StatusCode::CONFLICT, json!({"lane": lane}));
    }
    let prompt = match body.action.as_str() {
        "approve" => "approve\n".to_owned(),
        "deny" => "deny\n".to_owned(),
        "reply" => {
            if body.text.trim().is_empty() {
                return json_status(
                    StatusCode::BAD_REQUEST,
                    json!({"error": "reply text required"}),
                );
            }
            format!("{}\n", body.text.trim())
        }
        _ => {
            return json_status(
                StatusCode::BAD_REQUEST,
                json!({"error": "unsupported action"}),
            );
        }
    };
    let Some(session_id) = crate::sessions::terminal(&card_id) else {
        return json_status(
            StatusCode::CONFLICT,
            json!({"error": "agent no longer running"}),
        );
    };
    let session = jarvis_pty::SessionId::new(session_id);
    if !pty_manager().is_running(&session).unwrap_or(false) {
        return json_status(
            StatusCode::CONFLICT,
            json!({"error": "agent no longer running"}),
        );
    }
    if pty_manager().write(&session, prompt.as_bytes()).is_err() {
        return json_status(
            StatusCode::CONFLICT,
            json!({"error": "agent no longer running"}),
        );
    }
    let org_id = match board_route::card_org(&card_id) {
        Ok(Some(org)) => org,
        Ok(None) => return json_status(StatusCode::NOT_FOUND, json!({"error": "unknown card"})),
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    };
    let command = json!({
        "type": "session.answer",
        "cardId": card_id,
        "orgId": org_id,
        "projectId": body.project_id,
        "decision": body.action,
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
    json_status(StatusCode::OK, json!({"ok": true}))
}

/// `Ok` is the agent binary. `Err` is the reason after the unavailable prefix.
pub(crate) fn probe(bin_env: &str, program: &str) -> Result<PathBuf, String> {
    let bin = if let Some(explicit) = std::env::var_os(bin_env) {
        let path = PathBuf::from(explicit);
        if !path.is_file() {
            return Err("not installed".to_owned());
        }
        path
    } else {
        which(program).ok_or_else(|| "not installed".to_owned())?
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
