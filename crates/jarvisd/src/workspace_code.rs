//! Cursor-grade workspace editor, Orca-style worktree switcher, live Git diffs,
//! real integrated PTY shell, `Cmd+K` inline AI edit, and persistent thread-first
//! AI Composer backed by `jarvisd`'s universal LLM connector and auto-harness router.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path as AxumPath, Query};
use axum::http::header::ACCEPT;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use jarvis_events::{EventKind, Workspace};
use jarvis_harness::{HarnessCatalog, TaskSelectionRequest, TaskSelectionResult};
use jarvis_pty::{SessionLabel, SessionOwner, Size, SpawnRequest};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{board_route, llm, start};

const MAX_FILE_BYTES: u64 = 1_048_576; // 1 MiB text file cap
const MAX_TREE_ENTRIES: usize = 3_000;
const MAX_ATTACHED_FILES: usize = 6;
const MAX_ATTACHED_CHARS: usize = 24_000;

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".turbo",
    "__pycache__",
    ".venv",
    ".cache",
];

pub fn router() -> Router {
    Router::new()
        .route("/v1/code/workspaces", get(list_workspaces))
        .route("/v1/code/tree", get(file_tree))
        .route("/v1/code/file", get(read_file).post(write_file))
        .route("/v1/code/git", get(git_status_and_diff))
        .route("/v1/code/git/revert", post(git_revert_file))
        .route("/v1/code/git/commit", post(git_commit))
        .route("/v1/code/git/push", post(git_push))
        .route("/v1/code/git/pr", post(git_pr))
        .route("/v1/code/terminal", post(spawn_workspace_terminal))
        .route("/v1/code/inline-edit", post(inline_edit))
        .route("/v1/code/threads", get(list_threads).post(create_thread))
        .route("/v1/code/threads/{id}", delete(delete_thread))
        .route("/v1/code/threads/{id}/meta", post(update_thread_meta))
        .route("/v1/code/threads/{id}/revert", post(revert_thread))
        .route("/v1/code/threads/{id}/send", post(send_thread_message))
}

#[derive(Deserialize)]
struct ProjectQuery {
    #[serde(default = "default_project")]
    project: String,
}

#[derive(Deserialize)]
struct TreeQuery {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    #[serde(default)]
    q: Option<String>,
}

#[derive(Deserialize)]
struct FileQuery {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    path: String,
}

#[derive(Deserialize)]
struct WriteFileBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    path: String,
    content: String,
}

#[derive(Deserialize)]
struct GitQuery {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
}

#[derive(Deserialize)]
struct GitRevertBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    path: String,
}

#[derive(Deserialize)]
struct GitCommitBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    message: String,
    #[serde(default = "default_true")]
    stage_all: bool,
    #[serde(default)]
    files: Vec<String>,
}

#[derive(Deserialize)]
struct GitPushBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    #[serde(default)]
    remote: Option<String>,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default = "default_true")]
    set_upstream: bool,
}

#[derive(Deserialize)]
struct GitPrBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    title: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    draft: bool,
}

#[derive(Deserialize)]
struct TerminalBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
}

#[derive(Deserialize)]
struct InlineEditBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    path: String,
    selection_start_line: usize,
    selection_end_line: usize,
    instruction: String,
    #[serde(default)]
    file_content: Option<String>,
    #[serde(default)]
    provider_id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    harness_id: Option<String>,
}

#[derive(Deserialize)]
struct CreateThreadBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    card_id: Option<String>,
    #[serde(default)]
    workspace_root: Option<String>,
    #[serde(default)]
    workspace_mode: Option<String>,
    #[serde(default)]
    branch_name: Option<String>,
    #[serde(default)]
    permission_mode: Option<String>,
}

#[derive(Deserialize)]
struct UpdateThreadMetaBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    pinned: Option<bool>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    permission_mode: Option<String>,
}

#[derive(Deserialize)]
struct RevertThreadBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    turn_id: String,
    #[serde(default)]
    restore_files: bool,
}

#[derive(Deserialize)]
struct SendMessageBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    prompt: String,
    #[serde(default)]
    attached_files: Vec<String>,
    #[serde(default)]
    include_diff: bool,
    #[serde(default)]
    provider_id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    harness_id: Option<String>,
    #[serde(default)]
    permission_mode: Option<String>,
    #[serde(default = "default_true")]
    scrub_secrets: bool,
}

fn default_project() -> String {
    "jarvis".to_owned()
}

fn default_true() -> bool {
    true
}

fn default_thread_status() -> String {
    "active".to_owned()
}

fn default_workspace_mode() -> String {
    "local".to_owned()
}

fn default_permission_mode() -> String {
    "ask".to_owned()
}

#[derive(Debug, Clone, Serialize)]
struct WorkspaceEntry {
    id: String,
    label: String,
    branch: String,
    path: String,
    is_main: bool,
    exists: bool,
    dirty_count: usize,
    card_id: Option<String>,
    card_title: Option<String>,
    lane: Option<String>,
    agent_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct AgentTouch {
    card_id: String,
    title: String,
    agent_id: Option<String>,
    lane: String,
}

#[derive(Debug, Clone, Serialize)]
struct TreeEntry {
    path: String,
    name: String,
    is_dir: bool,
    size: u64,
    git_status: Option<String>,
    active_agents: Vec<AgentTouch>,
}

#[derive(Debug, Clone, Serialize)]
struct ChangedFile {
    path: String,
    status: String,
    additions: usize,
    deletions: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ProposedEdit {
    pub(crate) path: String,
    pub(crate) summary: String,
    pub(crate) content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct FileCheckpoint {
    pub(crate) path: String,
    pub(crate) existed: bool,
    #[serde(default)]
    pub(crate) previous_content: Option<String>,
    #[serde(default)]
    pub(crate) step: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AgentToolTrace {
    pub(crate) step: usize,
    pub(crate) tool: String,
    pub(crate) args_summary: String,
    pub(crate) ok: bool,
    pub(crate) summary: String,
    pub(crate) output_preview: String,
    pub(crate) duration_ms: u64,
    #[serde(default)]
    pub(crate) vm_isolated: bool,
    #[serde(default)]
    pub(crate) vm_backend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) diff_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ThreadTurn {
    pub(crate) id: String,
    pub(crate) role: String,
    pub(crate) content: String,
    pub(crate) ts_ms: i64,
    #[serde(default)]
    pub(crate) attached_files: Vec<String>,
    #[serde(default)]
    pub(crate) include_diff: bool,
    #[serde(default)]
    pub(crate) harness_id: Option<String>,
    #[serde(default)]
    pub(crate) harness_name: Option<String>,
    #[serde(default)]
    pub(crate) harness_accent: Option<String>,
    #[serde(default)]
    pub(crate) harness_mode: Option<String>,
    #[serde(default)]
    pub(crate) provider_name: Option<String>,
    #[serde(default)]
    pub(crate) model: Option<String>,
    #[serde(default)]
    pub(crate) handoff_from_model: Option<String>,
    #[serde(default)]
    pub(crate) permission_mode: Option<String>,
    #[serde(default)]
    pub(crate) auto_applied: bool,
    #[serde(default)]
    pub(crate) turn_diff: Option<String>,
    #[serde(default)]
    pub(crate) checkpoint_files: Vec<FileCheckpoint>,
    #[serde(default)]
    pub(crate) latency_ms: Option<u64>,
    #[serde(default)]
    pub(crate) scrubbed_secrets: usize,
    #[serde(default)]
    pub(crate) edits: Vec<ProposedEdit>,
    #[serde(default)]
    pub(crate) tool_calls: Vec<AgentToolTrace>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CodeThread {
    pub(crate) id: String,
    pub(crate) project: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) card_id: Option<String>,
    #[serde(default)]
    pub(crate) workspace_root: Option<String>,
    #[serde(default = "default_workspace_mode")]
    pub(crate) workspace_mode: String,
    #[serde(default)]
    pub(crate) branch: Option<String>,
    #[serde(default = "default_permission_mode")]
    pub(crate) permission_mode: String,
    #[serde(default)]
    pub(crate) pinned: bool,
    #[serde(default = "default_thread_status")]
    pub(crate) status: String,
    pub(crate) created_at_ms: i64,
    pub(crate) updated_at_ms: i64,
    #[serde(default)]
    pub(crate) messages: Vec<ThreadTurn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum ThreadEvent {
    Created {
        thread: Box<CodeThread>,
    },
    TurnAppended {
        thread_id: String,
        title: Option<String>,
        turn: Box<ThreadTurn>,
    },
    MetaUpdated {
        thread_id: String,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        pinned: Option<bool>,
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        permission_mode: Option<String>,
        updated_at_ms: i64,
    },
    Reverted {
        thread_id: String,
        keep_count: usize,
        updated_at_ms: i64,
    },
    Deleted {
        thread_id: String,
    },
}

// ============================================================================
// HTTP Handlers
// ============================================================================

async fn list_workspaces(Query(query): Query<ProjectQuery>) -> Response {
    let project = safe_project(&query.project);
    let workspaces = discover_workspaces(&project);
    (
        StatusCode::OK,
        Json(json!({
            "project": project,
            "workspaces": workspaces,
        })),
    )
        .into_response()
}

async fn file_tree(Query(query): Query<TreeQuery>) -> Response {
    let project = safe_project(&query.project);
    let root = match resolve_allowed_root(&project, query.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let git_map = git_status_map(&root);
    let touches = project_file_touches(&project);
    let needle = query
        .q
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut entries = Vec::new();
    walk_tree(&root, &root, &git_map, &touches, &mut entries);

    if let Some(ref q) = needle {
        entries.retain(|entry| !entry.is_dir && fuzzy_match(&entry.path, q));
        entries.sort_by(|a, b| {
            fuzzy_rank(&b.path, q)
                .cmp(&fuzzy_rank(&a.path, q))
                .then_with(|| a.path.cmp(&b.path))
        });
        entries.truncate(120);
    } else {
        entries.sort_by(|a, b| {
            let a_parent = parent_dir(&a.path);
            let b_parent = parent_dir(&b.path);
            a_parent
                .cmp(b_parent)
                .then_with(|| b.is_dir.cmp(&a.is_dir))
                .then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                })
        });
    }

    (
        StatusCode::OK,
        Json(json!({
            "project": project,
            "root": root.display().to_string(),
            "entries": entries,
        })),
    )
        .into_response()
}

async fn read_file(Query(query): Query<FileQuery>) -> Response {
    let project = safe_project(&query.project);
    let root = match resolve_allowed_root(&project, query.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let (abs, rel) = match safe_resolve_file(&root, &query.path, false) {
        Ok(pair) => pair,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let meta = match fs::metadata(&abs) {
        Ok(m) => m,
        Err(_) => return err_resp(StatusCode::NOT_FOUND, format!("file not found: {rel}")),
    };
    if !meta.is_file() {
        return err_resp(
            StatusCode::BAD_REQUEST,
            format!("not a regular file: {rel}"),
        );
    }
    if meta.len() > MAX_FILE_BYTES {
        return err_resp(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("file exceeds 1 MiB limit ({} bytes)", meta.len()),
        );
    }
    let bytes = match fs::read(&abs) {
        Ok(b) => b,
        Err(err) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    if bytes.iter().take(4096).any(|&b| b == 0) {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "binary file cannot be opened as text".to_owned(),
        );
    }
    let content = String::from_utf8_lossy(&bytes).into_owned();
    let line_count = content.lines().count().max(1);
    let status_map = git_status_map(&root);
    let git_status = status_map.get(&rel).cloned();
    let git_diff = git_file_diff(&root, &rel, git_status.as_deref(), &content);

    (
        StatusCode::OK,
        Json(json!({
            "root": root.display().to_string(),
            "path": rel,
            "language": detect_language(&rel),
            "content": content,
            "line_count": line_count,
            "git_status": git_status,
            "git_diff": git_diff,
        })),
    )
        .into_response()
}

async fn write_file(Json(body): Json<WriteFileBody>) -> Response {
    let project = safe_project(&body.project);
    let root = match resolve_allowed_root(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    if body.content.len() as u64 > MAX_FILE_BYTES {
        return err_resp(
            StatusCode::PAYLOAD_TOO_LARGE,
            "file content exceeds 1 MiB limit".to_owned(),
        );
    }
    let (abs, rel) = match safe_resolve_file(&root, &body.path, true) {
        Ok(pair) => pair,
        Err((status, msg)) => return err_resp(status, msg),
    };
    if let Some(parent) = abs.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
        }
    }
    if let Err(err) = fs::write(&abs, body.content.as_bytes()) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
    }
    let line_count = body.content.lines().count().max(1);
    let status_map = git_status_map(&root);
    let git_status = status_map.get(&rel).cloned();
    let git_diff = git_file_diff(&root, &rel, git_status.as_deref(), &body.content);

    (
        StatusCode::OK,
        Json(json!({
            "saved": true,
            "root": root.display().to_string(),
            "path": rel,
            "line_count": line_count,
            "git_status": git_status,
            "git_diff": git_diff,
        })),
    )
        .into_response()
}

async fn git_status_and_diff(Query(query): Query<GitQuery>) -> Response {
    let project = safe_project(&query.project);
    let root = match resolve_allowed_root(&project, query.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let info = collect_git_summary(&root);
    (
        StatusCode::OK,
        Json(json!({
            "root": root.display().to_string(),
            "branch": info.branch,
            "ahead": info.ahead,
            "behind": info.behind,
            "changed_files": info.changed_files,
            "diff": info.diff,
        })),
    )
        .into_response()
}

async fn git_revert_file(Json(body): Json<GitRevertBody>) -> Response {
    let project = safe_project(&body.project);
    let root = match resolve_allowed_root(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let (_abs, rel) = match safe_resolve_file(&root, &body.path, false) {
        Ok(pair) => pair,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let out = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["checkout", "--", &rel])
        .output();
    match out {
        Ok(res) if res.status.success() => (
            StatusCode::OK,
            Json(json!({ "reverted": true, "path": rel })),
        )
            .into_response(),
        Ok(res) => err_resp(
            StatusCode::BAD_REQUEST,
            String::from_utf8_lossy(&res.stderr).trim().to_owned(),
        ),
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

async fn git_commit(Json(body): Json<GitCommitBody>) -> Response {
    let project = safe_project(&body.project);
    let message = body.message.trim().to_owned();
    if message.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "commit message is required".into());
    }
    let root = match resolve_allowed_root(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };

    if !body.files.is_empty() {
        let mut clean_files = Vec::new();
        for f in &body.files {
            match safe_resolve_file(&root, f, true) {
                Ok((_, rel)) => clean_files.push(rel),
                Err((status, msg)) => return err_resp(status, msg),
            }
        }
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&root).args(["add", "--"]);
        for rel in &clean_files {
            cmd.arg(rel);
        }
        match cmd.output() {
            Ok(res) if res.status.success() => {}
            Ok(res) => {
                return err_resp(
                    StatusCode::BAD_REQUEST,
                    String::from_utf8_lossy(&res.stderr).trim().to_owned(),
                );
            }
            Err(err) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        }
    } else if body.stage_all {
        match Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["add", "-A"])
            .output()
        {
            Ok(res) if res.status.success() => {}
            Ok(res) => {
                return err_resp(
                    StatusCode::BAD_REQUEST,
                    String::from_utf8_lossy(&res.stderr).trim().to_owned(),
                );
            }
            Err(err) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        }
    }

    let out = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["commit", "-m", &message])
        .output();
    match out {
        Ok(res) if res.status.success() => {
            let sha = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["rev-parse", "--short", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .unwrap_or_default();
            let branch = git_current_branch(&root);
            let stdout = String::from_utf8_lossy(&res.stdout).trim().to_owned();
            (
                StatusCode::OK,
                Json(json!({
                    "committed": true,
                    "sha": sha,
                    "branch": branch,
                    "message": message,
                    "output": stdout,
                })),
            )
                .into_response()
        }
        Ok(res) => {
            let stderr = String::from_utf8_lossy(&res.stderr).trim().to_owned();
            let stdout = String::from_utf8_lossy(&res.stdout).trim().to_owned();
            let detail = if stderr.is_empty() { stdout } else { stderr };
            err_resp(StatusCode::BAD_REQUEST, detail)
        }
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

async fn git_push(Json(body): Json<GitPushBody>) -> Response {
    let project = safe_project(&body.project);
    let root = match resolve_allowed_root(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let remote = body
        .remote
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("origin")
        .to_owned();
    let branch = body
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| git_current_branch(&root));

    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(&root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("push");
    if body.set_upstream {
        cmd.arg("-u");
    }
    cmd.arg(&remote).arg(&branch);

    match cmd.output() {
        Ok(res) if res.status.success() => {
            let stdout = String::from_utf8_lossy(&res.stdout).trim().to_owned();
            let stderr = String::from_utf8_lossy(&res.stderr).trim().to_owned();
            let output = if stdout.is_empty() { stderr } else { stdout };
            (
                StatusCode::OK,
                Json(json!({
                    "pushed": true,
                    "remote": remote,
                    "branch": branch,
                    "output": output,
                })),
            )
                .into_response()
        }
        Ok(res) => {
            let stderr = String::from_utf8_lossy(&res.stderr).trim().to_owned();
            let stdout = String::from_utf8_lossy(&res.stdout).trim().to_owned();
            err_resp(
                StatusCode::BAD_REQUEST,
                if stderr.is_empty() { stdout } else { stderr },
            )
        }
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

async fn git_pr(Json(body): Json<GitPrBody>) -> Response {
    let project = safe_project(&body.project);
    let title = body.title.trim().to_owned();
    if title.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "PR title is required".into());
    }
    let root = match resolve_allowed_root(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };

    let pr_body = body
        .body
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Opened from IDE Jarvis Threads.")
        .to_owned();

    let mut cmd = Command::new("gh");
    cmd.current_dir(&root)
        .args(["pr", "create", "--title", &title, "--body", &pr_body]);
    if let Some(base) = body
        .base
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cmd.args(["--base", base]);
    }
    if body.draft {
        cmd.arg("--draft");
    }

    match cmd.output() {
        Ok(res) if res.status.success() => {
            let stdout = String::from_utf8_lossy(&res.stdout).trim().to_owned();
            let url = stdout
                .lines()
                .rev()
                .find(|l| l.starts_with("http://") || l.starts_with("https://"))
                .unwrap_or(&stdout)
                .to_owned();
            (
                StatusCode::OK,
                Json(json!({
                    "created": true,
                    "url": url,
                    "output": stdout,
                })),
            )
                .into_response()
        }
        Ok(res) => {
            let stderr = String::from_utf8_lossy(&res.stderr).trim().to_owned();
            let stdout = String::from_utf8_lossy(&res.stdout).trim().to_owned();
            err_resp(
                StatusCode::BAD_REQUEST,
                if stderr.is_empty() { stdout } else { stderr },
            )
        }
        Err(err) => err_resp(
            StatusCode::BAD_REQUEST,
            format!("GitHub CLI `gh` unavailable: {err}"),
        ),
    }
}

async fn spawn_workspace_terminal(Json(body): Json<TerminalBody>) -> Response {
    let project = safe_project(&body.project);
    let root = match resolve_allowed_root(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty() && Path::new(s).exists())
        .or_else(|| {
            ["/bin/bash", "/bin/zsh", "/bin/sh"]
                .into_iter()
                .find(|p| Path::new(p).exists())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| "/bin/sh".to_owned());

    let cols = body.cols.unwrap_or(110).clamp(40, 300);
    let rows = body.rows.unwrap_or(18).clamp(8, 120);

    let spawn_res = start::pty_manager().spawn(SpawnRequest {
        cwd: root.clone(),
        env: vec![(OsString::from("TERM"), OsString::from("xterm-256color"))],
        program: OsString::from(shell.clone()),
        args: Vec::new(),
        size: Size { cols, rows },
        owner: SessionOwner::Human,
        label: SessionLabel {
            project_id: project.clone(),
            card_id: "code-shell".to_owned(),
            agent_id: "shell".to_owned(),
        },
    });
    match spawn_res {
        Ok(id) => (
            StatusCode::CREATED,
            Json(json!({
                "terminal_id": id.as_str(),
                "cwd": root.display().to_string(),
                "shell": shell,
            })),
        )
            .into_response(),
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

async fn inline_edit(headers: HeaderMap, Json(body): Json<InlineEditBody>) -> Response {
    let wants_stream = headers
        .get(ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream"));
    if !wants_stream {
        return inline_edit_inner(body, None).await;
    }
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, Infallible>>(64);
    tokio::spawn(async move {
        let (dtx, mut drx) = tokio::sync::mpsc::unbounded_channel::<(String, Option<u64>)>();
        let fwd_tx = tx.clone();
        let forward = tokio::spawn(async move {
            while let Some((text, ttft)) = drx.recv().await {
                if let Some(ms) = ttft {
                    let status = Event::default()
                        .event("status")
                        .data(json!({ "phase": "streaming", "ttft_ms": ms }).to_string());
                    if fwd_tx.send(Ok(status)).await.is_err() {
                        break;
                    }
                }
                let ev = Event::default()
                    .event("delta")
                    .data(json!({ "text": text }).to_string());
                if fwd_tx.send(Ok(ev)).await.is_err() {
                    break;
                }
            }
        });
        let resp = inline_edit_inner(body, Some(dtx)).await;
        let _ = forward.await;
        let status = resp.status();
        let payload: Value = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| json!({}));
        let ev = if status.is_success() {
            Event::default().event("done").data(payload.to_string())
        } else {
            let message = payload
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("request failed")
                .to_owned();
            Event::default()
                .event("error")
                .data(json!({ "error": message, "status": status.as_u16() }).to_string())
        };
        let _ = tx.send(Ok(ev)).await;
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async {
        rx.recv().await.map(|item| (item, rx))
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

async fn inline_edit_inner(
    body: InlineEditBody,
    delta_tx: Option<tokio::sync::mpsc::UnboundedSender<(String, Option<u64>)>>,
) -> Response {
    let project = safe_project(&body.project);
    let instruction = body.instruction.trim();
    if instruction.is_empty() {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "inline edit instruction is empty".into(),
        );
    }
    let root = match resolve_allowed_root(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let (abs, rel) = match safe_resolve_file(&root, &body.path, false) {
        Ok(pair) => pair,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let content = match body.file_content {
        Some(text) => text,
        None => match fs::read_to_string(&abs) {
            Ok(text) => text,
            Err(err) => return err_resp(StatusCode::NOT_FOUND, err.to_string()),
        },
    };

    let lines: Vec<&str> = content.lines().collect();
    let total = lines.len().max(1);
    let start_line = body.selection_start_line.clamp(1, total);
    let end_line = body.selection_end_line.clamp(start_line, total);
    let original_block = if lines.is_empty() {
        String::new()
    } else {
        lines[start_line - 1..end_line].join("\n")
    };

    let harness_pick = select_project_harness(
        &project,
        instruction,
        std::slice::from_ref(&rel),
        body.harness_id.as_deref(),
    );

    let before_ctx_start = start_line.saturating_sub(21);
    let before_ctx = if start_line > 1 {
        lines[before_ctx_start..start_line - 1].join("\n")
    } else {
        String::new()
    };
    let after_ctx_end = (end_line + 20).min(lines.len());
    let after_ctx = if end_line < lines.len() {
        lines[end_line..after_ctx_end].join("\n")
    } else {
        String::new()
    };

    let harness_guidance = harness_pick
        .as_ref()
        .map(|h| {
            format!(
                "Active harness: {} ({}). Guidance: {}",
                h.selected.name, h.selected.id, h.selected.file.instructions
            )
        })
        .unwrap_or_default();

    let system = format!(
        "You are an inline code editor inside IDE Jarvis. {harness_guidance}\n\
        Rewrite ONLY the selected lines according to the user's instruction.\n\
        Return ONLY the replacement code for the selected lines with exact indentation. \
        Do not include explanations or markdown fences."
    );
    let user_prompt = format!(
        "File: {rel}\nInstruction: {instruction}\n\n\
        --- CONTEXT BEFORE (lines {}-{}) ---\n{before_ctx}\n\n\
        --- SELECTED LINES TO REPLACE (lines {start_line}-{end_line}) ---\n{original_block}\n\n\
        --- CONTEXT AFTER (lines {}-{}) ---\n{after_ctx}",
        before_ctx_start + 1,
        start_line.saturating_sub(1),
        end_line + 1,
        after_ctx_end,
    );

    let chat_body = llm::ChatBody {
        provider_id: body.provider_id,
        model: body.model,
        system: Some(system),
        prompt: Some(user_prompt),
        messages: Vec::new(),
        temperature: Some(0.15),
        max_tokens: Some(2048),
        scrub_secrets: true,
    };
    let llm_result = match delta_tx {
        Some(dtx) => {
            llm::run_completion_stream(
                chat_body,
                move |text, ttft| {
                    let _ = dtx.send((text.to_owned(), ttft));
                },
                None,
            )
            .await
        }
        None => llm::run_completion(chat_body).await,
    };
    let outcome = match llm_result {
        Ok(res) => res,
        Err((status, message)) => return err_resp(status, message),
    };

    let proposed_block = strip_code_fences(&outcome.text);
    let mut rebuilt = Vec::new();
    if start_line > 1 {
        rebuilt.extend(lines[..start_line - 1].iter().copied());
    }
    rebuilt.push(proposed_block.as_str());
    if end_line < lines.len() {
        rebuilt.extend(lines[end_line..].iter().copied());
    }
    let mut full_proposed_content = rebuilt.join("\n");
    if content.ends_with('\n') && !full_proposed_content.ends_with('\n') {
        full_proposed_content.push('\n');
    }

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "path": rel,
            "selection_start_line": start_line,
            "selection_end_line": end_line,
            "original_block": original_block,
            "proposed_block": proposed_block,
            "full_proposed_content": full_proposed_content,
            "provider_id": outcome.provider_id,
            "provider_name": outcome.provider_name,
            "model": outcome.model,
            "latency_ms": outcome.latency_ms,
            "scrubbed_secrets": outcome.scrubbed_secrets,
            "harness": harness_pick.map(|h| json!({
                "id": h.selected.id,
                "name": h.selected.name,
                "accent": h.selected.accent,
                "mode": h.selection_mode,
                "confidence": h.confidence,
                "reasons": h.reasons,
            })),
        })),
    )
        .into_response()
}

async fn list_threads(Query(query): Query<ProjectQuery>) -> Response {
    let project = safe_project(&query.project);
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };
    let threads = match with_thread_lock(|| load_threads(&data_dir, &project)) {
        Ok(list) => list,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };
    (
        StatusCode::OK,
        Json(json!({
            "project": project,
            "threads": threads,
        })),
    )
        .into_response()
}

async fn create_thread(Json(body): Json<CreateThreadBody>) -> Response {
    let project = safe_project(&body.project);
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };
    let now = now_ms();
    let seq = next_seq();
    let id = format!("thr-{now}-{seq}");
    let title = body
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("New thread")
        .to_owned();
    let workspace_mode = match body.workspace_mode.as_deref().map(str::trim) {
        Some("worktree") => "worktree".to_owned(),
        _ => "local".to_owned(),
    };
    let permission_mode = normalize_permission_mode(body.permission_mode.as_deref());

    let (workspace_root, branch) = if workspace_mode == "worktree" {
        let main_root = primary_workspace_root();
        let raw_slug = body
            .branch_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&title);
        let slug = format!("{}-{seq}", slugify_branch(raw_slug));
        let branch_name = format!("jarvis/{slug}");
        let wt_parent = main_root
            .parent()
            .unwrap_or(&main_root)
            .join(".jarvis-worktrees");
        if let Err(err) = fs::create_dir_all(&wt_parent) {
            return err_resp(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to prepare worktree directory: {err}"),
            );
        }
        let wt_dir = wt_parent.join(&slug);
        let out = Command::new("git")
            .arg("-C")
            .arg(&main_root)
            .args(["worktree", "add", "-b", &branch_name])
            .arg(&wt_dir)
            .arg("HEAD")
            .output();
        match out {
            Ok(res) if res.status.success() => {
                let canonical = fs::canonicalize(&wt_dir).unwrap_or(wt_dir);
                (Some(canonical.display().to_string()), Some(branch_name))
            }
            Ok(res) => {
                let stderr = String::from_utf8_lossy(&res.stderr).trim().to_owned();
                return err_resp(
                    StatusCode::BAD_REQUEST,
                    format!("git worktree add failed: {stderr}"),
                );
            }
            Err(err) => {
                return err_resp(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("git worktree add failed: {err}"),
                );
            }
        }
    } else {
        let resolved = match resolve_allowed_root(&project, body.workspace_root.as_deref()) {
            Ok(p) => p,
            Err((status, msg)) => return err_resp(status, msg),
        };
        let br = git_current_branch(&resolved);
        (Some(resolved.display().to_string()), Some(br))
    };

    let thread = CodeThread {
        id,
        project: project.clone(),
        title,
        card_id: body.card_id,
        workspace_root,
        workspace_mode,
        branch,
        permission_mode,
        pinned: false,
        status: "active".to_owned(),
        created_at_ms: now,
        updated_at_ms: now,
        messages: Vec::new(),
    };
    if let Err(msg) = with_thread_lock(|| {
        append_thread_event(
            &data_dir,
            &project,
            &ThreadEvent::Created {
                thread: Box::new(thread.clone()),
            },
        )
    }) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg);
    }
    (StatusCode::CREATED, Json(thread)).into_response()
}

async fn update_thread_meta(
    AxumPath(thread_id): AxumPath<String>,
    Json(body): Json<UpdateThreadMetaBody>,
) -> Response {
    let project = safe_project(&body.project);
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };
    let clean_title = body
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(120).collect::<String>());
    let clean_status = body.status.as_deref().map(normalize_thread_status);
    let clean_perm = body
        .permission_mode
        .as_deref()
        .map(|m| normalize_permission_mode(Some(m)));
    let now = now_ms();

    let updated = with_thread_lock(|| -> Result<Option<CodeThread>, String> {
        let threads = load_threads(&data_dir, &project)?;
        if !threads.iter().any(|t| t.id == thread_id) {
            return Ok(None);
        }
        append_thread_event(
            &data_dir,
            &project,
            &ThreadEvent::MetaUpdated {
                thread_id: thread_id.clone(),
                title: clean_title.clone(),
                pinned: body.pinned,
                status: clean_status.clone(),
                permission_mode: clean_perm.clone(),
                updated_at_ms: now,
            },
        )?;
        Ok(load_threads(&data_dir, &project)?
            .into_iter()
            .find(|t| t.id == thread_id))
    });

    match updated {
        Ok(Some(thread)) => (StatusCode::OK, Json(thread)).into_response(),
        Ok(None) => err_resp(
            StatusCode::NOT_FOUND,
            format!("thread not found: {thread_id}"),
        ),
        Err(msg) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    }
}

async fn revert_thread(
    AxumPath(thread_id): AxumPath<String>,
    Json(body): Json<RevertThreadBody>,
) -> Response {
    let project = safe_project(&body.project);
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };

    let thread = match with_thread_lock(|| load_threads(&data_dir, &project)) {
        Ok(list) => match list.into_iter().find(|t| t.id == thread_id) {
            Some(t) => t,
            None => {
                return err_resp(
                    StatusCode::NOT_FOUND,
                    format!("thread not found: {thread_id}"),
                );
            }
        },
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };

    let Some(idx) = thread.messages.iter().position(|m| m.id == body.turn_id) else {
        return err_resp(
            StatusCode::NOT_FOUND,
            format!("turn not found: {}", body.turn_id),
        );
    };

    let dropped = &thread.messages[idx..];
    let removed_turns = dropped.len();
    let mut restored_files: Vec<String> = Vec::new();

    if body.restore_files {
        let root_req = body.root.as_deref().or(thread.workspace_root.as_deref());
        let root = match resolve_allowed_root(&project, root_req) {
            Ok(p) => p,
            Err((status, msg)) => return err_resp(status, msg),
        };
        let mut seen = BTreeSet::new();
        // Walk dropped turns newest -> oldest so earliest pre-turn snapshot wins.
        for turn in dropped.iter().rev() {
            for cp in turn.checkpoint_files.iter().rev() {
                if let Ok((abs, rel)) = safe_resolve_file(&root, &cp.path, true) {
                    if cp.existed {
                        if let Some(ref prev) = cp.previous_content {
                            if let Some(parent) = abs.parent() {
                                let _ = fs::create_dir_all(parent);
                            }
                            if let Err(err) = fs::write(&abs, prev.as_bytes()) {
                                return err_resp(
                                    StatusCode::INTERNAL_SERVER_ERROR,
                                    format!("failed to restore {rel}: {err}"),
                                );
                            }
                            if seen.insert(rel.clone()) {
                                restored_files.push(rel);
                            }
                        }
                    } else {
                        if abs.exists() {
                            if let Err(err) = fs::remove_file(&abs) {
                                return err_resp(
                                    StatusCode::INTERNAL_SERVER_ERROR,
                                    format!("failed to remove {rel}: {err}"),
                                );
                            }
                        }
                        if seen.insert(rel.clone()) {
                            restored_files.push(rel);
                        }
                    }
                }
            }
        }
    }

    let now = now_ms();
    let updated = match with_thread_lock(|| -> Result<CodeThread, String> {
        append_thread_event(
            &data_dir,
            &project,
            &ThreadEvent::Reverted {
                thread_id: thread_id.clone(),
                keep_count: idx,
                updated_at_ms: now,
            },
        )?;
        load_threads(&data_dir, &project)?
            .into_iter()
            .find(|t| t.id == thread_id)
            .ok_or_else(|| "thread missing after revert".to_owned())
    }) {
        Ok(t) => t,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };

    (
        StatusCode::OK,
        Json(json!({
            "reverted": true,
            "removed_turns": removed_turns,
            "restored_files": restored_files,
            "thread": updated,
        })),
    )
        .into_response()
}

async fn delete_thread(
    AxumPath(thread_id): AxumPath<String>,
    Query(query): Query<ProjectQuery>,
) -> Response {
    let project = safe_project(&query.project);
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };
    if let Err(msg) = with_thread_lock(|| {
        append_thread_event(
            &data_dir,
            &project,
            &ThreadEvent::Deleted {
                thread_id: thread_id.clone(),
            },
        )
    }) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg);
    }
    (
        StatusCode::OK,
        Json(json!({ "deleted": true, "id": thread_id })),
    )
        .into_response()
}

/// `POST /v1/code/threads/{id}/send`.
///
/// Plain JSON by default. With `Accept: text/event-stream` the same turn is served
/// over SSE: real upstream text deltas arrive as `delta` events while the provider
/// streams, then one `done` event carries exactly the JSON body the non-streaming
/// call returns (or one `error` event).
async fn send_thread_message(
    AxumPath(thread_id): AxumPath<String>,
    headers: HeaderMap,
    Json(body): Json<SendMessageBody>,
) -> Response {
    let wants_stream = headers
        .get(ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream"));
    if !wants_stream {
        return send_thread_message_inner(thread_id, body, None).await;
    }
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, Infallible>>(64);
    tokio::spawn(async move {
        let (dtx, mut drx) = tokio::sync::mpsc::unbounded_channel::<(String, Option<u64>)>();
        let fwd_tx = tx.clone();
        let forward = tokio::spawn(async move {
            while let Some((text, ttft)) = drx.recv().await {
                if let Some(ms) = ttft {
                    let status = Event::default()
                        .event("status")
                        .data(json!({ "phase": "streaming", "ttft_ms": ms }).to_string());
                    if fwd_tx.send(Ok(status)).await.is_err() {
                        break;
                    }
                }
                let ev = Event::default()
                    .event("delta")
                    .data(json!({ "text": text }).to_string());
                if fwd_tx.send(Ok(ev)).await.is_err() {
                    break;
                }
            }
        });
        let resp = send_thread_message_inner(thread_id, body, Some(dtx)).await;
        let _ = forward.await;
        let status = resp.status();
        let payload: Value = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| json!({}));
        let ev = if status.is_success() {
            Event::default().event("done").data(payload.to_string())
        } else {
            let message = payload
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("request failed")
                .to_owned();
            Event::default()
                .event("error")
                .data(json!({ "error": message, "status": status.as_u16() }).to_string())
        };
        let _ = tx.send(Ok(ev)).await;
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async {
        rx.recv().await.map(|item| (item, rx))
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

async fn send_thread_message_inner(
    thread_id: String,
    body: SendMessageBody,
    delta_tx: Option<tokio::sync::mpsc::UnboundedSender<(String, Option<u64>)>>,
) -> Response {
    let project = safe_project(&body.project);
    let prompt = body.prompt.trim().to_owned();
    if prompt.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "message prompt is empty".into());
    }
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };

    // Ensure thread exists (auto-create if first message targets a new id)
    let fallback_root = match resolve_allowed_root(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let existing = match with_thread_lock(|| -> Result<CodeThread, String> {
        let threads = load_threads(&data_dir, &project)?;
        if let Some(found) = threads.into_iter().find(|t| t.id == thread_id) {
            Ok(found)
        } else {
            let now = now_ms();
            let br = git_current_branch(&fallback_root);
            let thread = CodeThread {
                id: thread_id.clone(),
                project: project.clone(),
                title: derive_thread_title(&prompt),
                card_id: None,
                workspace_root: Some(fallback_root.display().to_string()),
                workspace_mode: "local".to_owned(),
                branch: Some(br),
                permission_mode: normalize_permission_mode(body.permission_mode.as_deref()),
                pinned: false,
                status: "active".to_owned(),
                created_at_ms: now,
                updated_at_ms: now,
                messages: Vec::new(),
            };
            append_thread_event(
                &data_dir,
                &project,
                &ThreadEvent::Created {
                    thread: Box::new(thread.clone()),
                },
            )?;
            Ok(thread)
        }
    }) {
        Ok(t) => t,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };

    let root_req = body.root.as_deref().or(existing.workspace_root.as_deref());
    let root = match resolve_allowed_root(&project, root_req) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };

    let permission_mode = normalize_permission_mode(
        body.permission_mode
            .as_deref()
            .or(Some(existing.permission_mode.as_str())),
    );
    let prev_assistant_model = existing
        .messages
        .iter()
        .rev()
        .find(|m| m.role == "assistant" && m.model.is_some())
        .and_then(|m| m.model.clone());

    // Auto-select the best harness for this prompt + attached file paths
    let harness_pick = select_project_harness(
        &project,
        &prompt,
        &body.attached_files,
        body.harness_id.as_deref(),
    );

    // Read attached workspace files safely
    let mut context_blocks = Vec::new();
    let mut attached_clean = Vec::new();
    let mut total_chars = 0usize;
    for raw_path in body.attached_files.iter().take(MAX_ATTACHED_FILES) {
        if let Ok((abs, rel)) = safe_resolve_file(&root, raw_path, false) {
            if let Ok(text) = fs::read_to_string(&abs) {
                let remaining = MAX_ATTACHED_CHARS.saturating_sub(total_chars);
                if remaining == 0 {
                    break;
                }
                let snippet: String = text.chars().take(remaining).collect();
                total_chars += snippet.len();
                attached_clean.push(rel.clone());
                context_blocks.push(format!("### File: `{rel}`\n```\n{snippet}\n```"));
            }
        }
    }
    if body.include_diff {
        let git = collect_git_summary(&root);
        if !git.diff.trim().is_empty() {
            let diff_clip: String = git.diff.chars().take(8_000).collect();
            context_blocks.push(format!(
                "### Current git diff (`{}`)\n```diff\n{diff_clip}\n```",
                git.branch
            ));
        }
    }

    // Build message history + current turn
    let mut messages: Vec<llm::ChatMessage> = existing
        .messages
        .iter()
        .rev()
        .take(12)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|turn| llm::ChatMessage {
            role: turn.role.clone(),
            content: turn.content.clone(),
        })
        .collect();

    let enriched_user = if context_blocks.is_empty() {
        prompt.clone()
    } else {
        format!(
            "{prompt}\n\n--- WORKSPACE CONTEXT ---\n{}",
            context_blocks.join("\n\n")
        )
    };
    messages.push(llm::ChatMessage {
        role: "user".to_owned(),
        content: enriched_user,
    });

    let harness_header = harness_pick
        .as_ref()
        .map(|h| {
            format!(
                "Active Harness: {} ({} v{}). Instructions: {}",
                h.selected.name,
                h.selected.id,
                h.selected.file.version,
                h.selected.file.instructions
            )
        })
        .unwrap_or_else(|| "You are IDE Jarvis, an expert coding assistant.".to_owned());

    let handoff_note = match (&prev_assistant_model, body.model.as_deref()) {
        (Some(prev), Some(next)) if !next.trim().is_empty() && next.trim() != prev => format!(
            "\nHandoff context: You are taking over this thread mid-conversation from model `{prev}`. Continue smoothly from prior context without duplicating earlier work."
        ),
        _ => String::new(),
    };

    let permission_note = match permission_mode.as_str() {
        "plan" => "\nPermission mode: PLAN ONLY. Return a concise architectural plan and checklist. Do NOT emit ```edit:...``` blocks.",
        "auto_edit" | "full_auto" => "\nPermission mode: AUTO-EDIT. Any ```edit:relative/path/to/file.ext``` blocks you emit will be applied immediately to this thread's workspace with an automatic checkpoint.",
        _ => "\nPermission mode: ASK. Propose complete file updates inside ```edit:relative/path/to/file.ext``` blocks for 1-click user review and approval.",
    };

    let system = format!(
        "{harness_header}{handoff_note}{permission_note}\n\
        When proposing complete file changes, wrap the full updated file inside:\n\
        ```edit:relative/path/to/file.ext\n<full file content>\n```\n\
        Keep explanations crisp and grounded in the provided workspace context."
    );

    let chat_body = llm::ChatBody {
        provider_id: body.provider_id,
        model: body.model,
        system: Some(system),
        prompt: None,
        messages,
        temperature: Some(0.2),
        max_tokens: Some(4096),
        scrub_secrets: body.scrub_secrets,
    };
    let llm_result = match delta_tx {
        Some(dtx) => {
            llm::run_completion_stream(
                chat_body,
                move |text, ttft| {
                    let _ = dtx.send((text.to_owned(), ttft));
                },
                None,
            )
            .await
        }
        None => llm::run_completion(chat_body).await,
    };
    let outcome = match llm_result {
        Ok(res) => res,
        Err((status, message)) => return err_resp(status, message),
    };

    let hud = outcome.hud_json();
    let handoff_from_model = prev_assistant_model
        .as_ref()
        .filter(|prev| prev.as_str() != outcome.model.as_str())
        .cloned();

    let edits = if permission_mode == "plan" {
        Vec::new()
    } else {
        extract_proposed_edits(&outcome.text)
    };

    let mut checkpoint_files: Vec<FileCheckpoint> = Vec::new();
    let mut auto_applied = false;
    let mut diff_pairs: Vec<(String, Option<String>, String)> = Vec::new();

    if matches!(permission_mode.as_str(), "auto_edit" | "full_auto") && !edits.is_empty() {
        let mut seen_paths = BTreeSet::new();
        for edit in &edits {
            if edit.content.len() as u64 > MAX_FILE_BYTES {
                continue;
            }
            if let Ok((abs, rel)) = safe_resolve_file(&root, &edit.path, true) {
                let existed = abs.exists();
                let previous_content = if existed {
                    fs::read_to_string(&abs).ok()
                } else {
                    None
                };
                if seen_paths.insert(rel.clone()) {
                    checkpoint_files.push(FileCheckpoint {
                        path: rel.clone(),
                        existed,
                        previous_content: previous_content.clone(),
                        step: 0,
                    });
                }
                if let Some(parent) = abs.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if fs::write(&abs, edit.content.as_bytes()).is_ok() {
                    auto_applied = true;
                    diff_pairs.push((rel, previous_content, edit.content.clone()));
                }
            }
        }
    } else if !edits.is_empty() {
        // Preview diff for proposed edits even in `ask` mode
        for edit in &edits {
            if let Ok((abs, rel)) = safe_resolve_file(&root, &edit.path, true) {
                let previous_content = if abs.exists() {
                    fs::read_to_string(&abs).ok()
                } else {
                    None
                };
                diff_pairs.push((rel, previous_content, edit.content.clone()));
            }
        }
    }

    let turn_diff = if diff_pairs.is_empty() {
        None
    } else {
        let rendered = build_turn_diff(&diff_pairs);
        if rendered.trim().is_empty() {
            None
        } else {
            Some(rendered)
        }
    };

    let now = now_ms();
    let seq_u = next_seq();
    let seq_a = next_seq();
    let user_turn = ThreadTurn {
        id: format!("u-{now}-{seq_u}"),
        role: "user".to_owned(),
        content: prompt.clone(),
        ts_ms: now,
        attached_files: attached_clean,
        include_diff: body.include_diff,
        harness_id: harness_pick.as_ref().map(|h| h.selected.id.clone()),
        harness_name: harness_pick.as_ref().map(|h| h.selected.name.clone()),
        harness_accent: harness_pick.as_ref().map(|h| h.selected.accent.clone()),
        harness_mode: harness_pick.as_ref().map(|h| h.selection_mode.clone()),
        provider_name: None,
        model: None,
        handoff_from_model: None,
        permission_mode: Some(permission_mode.clone()),
        auto_applied: false,
        turn_diff: None,
        checkpoint_files: Vec::new(),
        latency_ms: None,
        scrubbed_secrets: 0,
        edits: Vec::new(),
        tool_calls: Vec::new(),
    };
    let assistant_turn = ThreadTurn {
        id: format!("a-{}-{seq_a}", now + 1),
        role: "assistant".to_owned(),
        content: outcome.text,
        ts_ms: now + 1,
        attached_files: Vec::new(),
        include_diff: false,
        harness_id: harness_pick.as_ref().map(|h| h.selected.id.clone()),
        harness_name: harness_pick.as_ref().map(|h| h.selected.name.clone()),
        harness_accent: harness_pick.as_ref().map(|h| h.selected.accent.clone()),
        harness_mode: harness_pick.as_ref().map(|h| h.selection_mode.clone()),
        provider_name: Some(outcome.provider_name),
        model: Some(outcome.model),
        handoff_from_model,
        permission_mode: Some(permission_mode.clone()),
        auto_applied,
        turn_diff,
        checkpoint_files,
        latency_ms: Some(outcome.latency_ms),
        scrubbed_secrets: outcome.scrubbed_secrets,
        edits,
        tool_calls: Vec::new(),
    };

    let updated_title = if existing.messages.is_empty()
        && matches!(
            existing.title.as_str(),
            "New composer thread" | "New thread"
        ) {
        Some(derive_thread_title(&prompt))
    } else {
        None
    };

    let perm_changed = existing.permission_mode != permission_mode;

    let updated_thread = match with_thread_lock(|| -> Result<CodeThread, String> {
        if perm_changed {
            append_thread_event(
                &data_dir,
                &project,
                &ThreadEvent::MetaUpdated {
                    thread_id: thread_id.clone(),
                    title: None,
                    pinned: None,
                    status: None,
                    permission_mode: Some(permission_mode.clone()),
                    updated_at_ms: now,
                },
            )?;
        }
        append_thread_event(
            &data_dir,
            &project,
            &ThreadEvent::TurnAppended {
                thread_id: thread_id.clone(),
                title: updated_title.clone(),
                turn: Box::new(user_turn),
            },
        )?;
        append_thread_event(
            &data_dir,
            &project,
            &ThreadEvent::TurnAppended {
                thread_id: thread_id.clone(),
                title: None,
                turn: Box::new(assistant_turn.clone()),
            },
        )?;
        load_threads(&data_dir, &project)?
            .into_iter()
            .find(|t| t.id == thread_id)
            .ok_or_else(|| "thread missing after append".to_owned())
    }) {
        Ok(thread) => thread,
        Err(msg) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg),
    };

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "thread": updated_thread,
            "reply": assistant_turn,
            "hud": hud,
            "harness": harness_pick.map(|h| json!({
                "id": h.selected.id,
                "name": h.selected.name,
                "accent": h.selected.accent,
                "mode": h.selection_mode,
                "confidence": h.confidence,
                "reasons": h.reasons,
            })),
        })),
    )
        .into_response()
}

// ============================================================================
// Workspace Discovery, Safe Path Confinement, Git & Harness Helpers
// ============================================================================

pub(crate) fn primary_workspace_root() -> PathBuf {
    for var in ["JARVIS_WORKSPACE_ROOT", "JARVIS_REPO_ROOT"] {
        if let Ok(raw) = std::env::var(var) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let candidate = PathBuf::from(trimmed);
                if candidate.is_dir() {
                    return fs::canonicalize(&candidate).unwrap_or(candidate);
                }
            }
        }
    }
    if let Ok(out) = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
    {
        if out.status.success() {
            let top = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !top.is_empty() {
                let p = PathBuf::from(top);
                if p.is_dir() {
                    return fs::canonicalize(&p).unwrap_or(p);
                }
            }
        }
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    fs::canonicalize(&cwd).unwrap_or(cwd)
}

fn discover_workspaces(project: &str) -> Vec<WorkspaceEntry> {
    let main_root = primary_workspace_root();
    let main_str = main_root.display().to_string();
    let mut by_path: BTreeMap<String, WorkspaceEntry> = BTreeMap::new();

    // 1. Primary repo root
    let main_branch = git_current_branch(&main_root);
    let main_dirty = git_status_map(&main_root).len();
    by_path.insert(
        main_str.clone(),
        WorkspaceEntry {
            id: "main".to_owned(),
            label: format!(
                "{} (main)",
                main_root
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("workspace")
            ),
            branch: main_branch,
            path: main_str.clone(),
            is_main: true,
            exists: main_root.is_dir(),
            dirty_count: main_dirty,
            card_id: None,
            card_title: None,
            lane: None,
            agent_id: None,
        },
    );

    // 2. Active git worktrees (`git worktree list --porcelain`)
    if let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(&main_root)
        .args(["worktree", "list", "--porcelain"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut cur_path: Option<String> = None;
            let mut cur_branch = String::new();
            for line in text.lines().chain(std::iter::once("")) {
                if let Some(p) = line.strip_prefix("worktree ") {
                    cur_path = Some(p.trim().to_owned());
                    cur_branch.clear();
                } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                    cur_branch = b.trim().to_owned();
                } else if line.trim().is_empty() {
                    if let Some(p) = cur_path.take() {
                        let pb = PathBuf::from(&p);
                        let canonical = fs::canonicalize(&pb).unwrap_or(pb);
                        let key = canonical.display().to_string();
                        by_path.entry(key.clone()).or_insert_with(|| {
                            let dirty = git_status_map(&canonical).len();
                            let branch = if cur_branch.is_empty() {
                                git_current_branch(&canonical)
                            } else {
                                cur_branch.clone()
                            };
                            let slug = canonical
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("worktree")
                                .to_owned();
                            WorkspaceEntry {
                                id: format!("wt-{slug}"),
                                label: branch.clone(),
                                branch,
                                path: key,
                                is_main: false,
                                exists: canonical.is_dir(),
                                dirty_count: dirty,
                                card_id: None,
                                card_title: None,
                                lane: None,
                                agent_id: None,
                            }
                        });
                    }
                }
            }
        }
    }

    // 3. Annotate or include board card workspaces from project events
    if let Ok(doc) = board_route::board_document(project) {
        let mut card_meta: BTreeMap<String, (String, String, Option<String>)> = BTreeMap::new();
        if let Some(lanes) = doc.get("lanes").and_then(Value::as_array) {
            for lane_obj in lanes {
                let lane_name = lane_obj
                    .get("lane")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                if let Some(cards) = lane_obj.get("cards").and_then(Value::as_array) {
                    for card in cards {
                        if let Some(cid) = card.get("id").and_then(Value::as_str) {
                            let title = card
                                .get("title")
                                .and_then(Value::as_str)
                                .unwrap_or(cid)
                                .to_owned();
                            let agent = card
                                .get("agent_id")
                                .and_then(Value::as_str)
                                .map(ToOwned::to_owned);
                            card_meta.insert(cid.to_owned(), (title, lane_name.clone(), agent));
                        }
                    }
                }
            }
        }
        if let Ok(orgs) = board_route::project_orgs(project) {
            for org in orgs {
                if let Ok(events) = board_route::project_events(&org, project) {
                    for env in events {
                        if let EventKind::AgentStarted {
                            workspace: Workspace::Worktree { path },
                            branch,
                            ..
                        } = env.kind
                        {
                            let pb = PathBuf::from(&path);
                            if !pb.is_dir() {
                                continue;
                            }
                            let canonical = fs::canonicalize(&pb).unwrap_or(pb);
                            let key = canonical.display().to_string();
                            let meta = card_meta.get(&env.corr.card_id);
                            let entry = by_path.entry(key.clone()).or_insert_with(|| {
                                let dirty = git_status_map(&canonical).len();
                                WorkspaceEntry {
                                    id: env.corr.card_id.clone(),
                                    label: branch.clone(),
                                    branch: branch.clone(),
                                    path: key,
                                    is_main: false,
                                    exists: true,
                                    dirty_count: dirty,
                                    card_id: Some(env.corr.card_id.clone()),
                                    card_title: None,
                                    lane: None,
                                    agent_id: env.corr.agent_id.clone(),
                                }
                            });
                            entry.card_id = Some(env.corr.card_id.clone());
                            if let Some((title, lane, agent)) = meta {
                                entry.card_title = Some(title.clone());
                                entry.lane = Some(lane.clone());
                                entry.agent_id =
                                    agent.clone().or_else(|| env.corr.agent_id.clone());
                            }
                        }
                    }
                }
            }
        }
    }

    let mut list: Vec<WorkspaceEntry> = by_path.into_values().collect();
    list.sort_by(|a, b| {
        b.is_main
            .cmp(&a.is_main)
            .then_with(|| a.label.cmp(&b.label))
    });
    list
}

fn resolve_allowed_root(
    project: &str,
    requested: Option<&str>,
) -> Result<PathBuf, (StatusCode, String)> {
    let workspaces = discover_workspaces(project);
    let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(primary_workspace_root());
    };
    let req_path = fs::canonicalize(raw).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            format!("workspace path not found: {raw}"),
        )
    })?;
    let req_str = req_path.display().to_string();
    if workspaces.iter().any(|w| w.path == req_str) {
        Ok(req_path)
    } else {
        Err((
            StatusCode::FORBIDDEN,
            "requested root is outside registered project workspaces".to_owned(),
        ))
    }
}

fn safe_resolve_file(
    root: &Path,
    rel: &str,
    allow_new: bool,
) -> Result<(PathBuf, String), (StatusCode, String)> {
    let trimmed = rel.trim().trim_start_matches('/');
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err((StatusCode::BAD_REQUEST, "invalid file path".to_owned()));
    }
    let rel_path = Path::new(trimmed);
    let mut normalized = Vec::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s == ".git" {
                    return Err((
                        StatusCode::FORBIDDEN,
                        "access to .git internals is refused".to_owned(),
                    ));
                }
                normalized.push(s.into_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err((
                    StatusCode::FORBIDDEN,
                    "path traversal outside workspace is refused".to_owned(),
                ));
            }
        }
    }
    if normalized.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "empty relative path".to_owned()));
    }
    let clean_rel = normalized.join("/");
    let joined = root.join(&clean_rel);
    if joined.exists() {
        let canonical =
            fs::canonicalize(&joined).map_err(|err| (StatusCode::BAD_REQUEST, err.to_string()))?;
        if !canonical.starts_with(root) {
            return Err((
                StatusCode::FORBIDDEN,
                "symlink escape outside workspace is refused".to_owned(),
            ));
        }
        Ok((canonical, clean_rel))
    } else if allow_new {
        // Walk up to deepest existing ancestor and verify it sits inside `root`.
        let mut cursor = joined.parent();
        while let Some(dir) = cursor {
            if dir.exists() {
                let canonical = fs::canonicalize(dir)
                    .map_err(|err| (StatusCode::BAD_REQUEST, err.to_string()))?;
                if !canonical.starts_with(root) {
                    return Err((
                        StatusCode::FORBIDDEN,
                        "target path escapes workspace root".to_owned(),
                    ));
                }
                break;
            }
            cursor = dir.parent();
        }
        Ok((joined, clean_rel))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            format!("file not found: {clean_rel}"),
        ))
    }
}

fn walk_tree(
    root: &Path,
    dir: &Path,
    git_map: &BTreeMap<String, String>,
    touches: &BTreeMap<String, Vec<AgentTouch>>,
    out: &mut Vec<TreeEntry>,
) {
    if out.len() >= MAX_TREE_ENTRIES {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<_> = read_dir.flatten().collect();
    items.sort_by_key(|e| e.file_name());

    for entry in items {
        if out.len() >= MAX_TREE_ENTRIES {
            break;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let is_dir = ft.is_dir();
        if is_dir && SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        let Ok(rel_path) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let size = if is_dir {
            0
        } else {
            entry.metadata().map(|m| m.len()).unwrap_or(0)
        };
        let git_status = git_map.get(&rel).cloned();
        let active_agents = matching_touches(&rel, touches);

        out.push(TreeEntry {
            path: rel,
            name,
            is_dir,
            size,
            git_status,
            active_agents,
        });
        if is_dir {
            walk_tree(root, &path, git_map, touches, out);
        }
    }
}

fn matching_touches(rel: &str, touches: &BTreeMap<String, Vec<AgentTouch>>) -> Vec<AgentTouch> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (pattern, agents) in touches {
        if rel == pattern || rel.ends_with(pattern) || pattern.ends_with(rel) {
            for agent in agents {
                if seen.insert(agent.card_id.clone()) {
                    out.push(agent.clone());
                }
            }
        }
    }
    out
}

fn project_file_touches(project: &str) -> BTreeMap<String, Vec<AgentTouch>> {
    let mut map: BTreeMap<String, Vec<AgentTouch>> = BTreeMap::new();
    let Ok(doc) = board_route::board_document(project) else {
        return map;
    };
    let mut active_cards: BTreeMap<String, AgentTouch> = BTreeMap::new();
    if let Some(lanes) = doc.get("lanes").and_then(Value::as_array) {
        for lane_obj in lanes {
            let lane = lane_obj
                .get("lane")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if matches!(lane.as_str(), "merged" | "shipped" | "learned" | "dropped") {
                continue;
            }
            if let Some(cards) = lane_obj.get("cards").and_then(Value::as_array) {
                for card in cards {
                    if let Some(cid) = card.get("id").and_then(Value::as_str) {
                        active_cards.insert(
                            cid.to_owned(),
                            AgentTouch {
                                card_id: cid.to_owned(),
                                title: card
                                    .get("title")
                                    .and_then(Value::as_str)
                                    .unwrap_or(cid)
                                    .to_owned(),
                                agent_id: card
                                    .get("agent_id")
                                    .and_then(Value::as_str)
                                    .map(ToOwned::to_owned),
                                lane: lane.clone(),
                            },
                        );
                    }
                }
            }
        }
    }
    if active_cards.is_empty() {
        return map;
    }
    if let Ok(orgs) = board_route::project_orgs(project) {
        for org in orgs {
            if let Ok(events) = board_route::project_events(&org, project) {
                for env in events {
                    if let EventKind::SpecApproved { touched_paths, .. } = env.kind {
                        if let Some(touch) = active_cards.get(&env.corr.card_id) {
                            for p in touched_paths {
                                let clean = p.trim().trim_start_matches("./").to_owned();
                                if !clean.is_empty() {
                                    map.entry(clean).or_default().push(touch.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    map
}

fn git_current_branch(root: &Path) -> String {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "detached".to_owned())
}

fn git_status_map(root: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain=v1", "-uall"])
        .output()
    else {
        return map;
    };
    if !out.status.success() {
        return map;
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.len() < 4 {
            continue;
        }
        let code = &line[..2];
        let raw_path = line[3..].trim();
        let path = raw_path
            .rsplit_once(" -> ")
            .map(|(_, after)| after)
            .unwrap_or(raw_path)
            .trim_matches('"')
            .to_owned();
        let badge = if code == "??" {
            "?"
        } else if code.contains('A') {
            "A"
        } else if code.contains('D') {
            "D"
        } else {
            "M"
        };
        map.insert(path, badge.to_owned());
    }
    map
}

struct GitSummary {
    branch: String,
    ahead: usize,
    behind: usize,
    changed_files: Vec<ChangedFile>,
    diff: String,
}

fn collect_git_summary(root: &Path) -> GitSummary {
    let mut branch = git_current_branch(root);
    let mut ahead = 0usize;
    let mut behind = 0usize;

    if let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain=v1", "-b"])
        .output()
    {
        if out.status.success() {
            if let Some(first) = String::from_utf8_lossy(&out.stdout).lines().next() {
                if let Some(rest) = first.strip_prefix("## ") {
                    let head = rest.split("...").next().unwrap_or(rest).trim();
                    if !head.is_empty() && head != "HEAD (no branch)" {
                        branch = head.to_owned();
                    }
                    if let Some(bracket) = rest.split('[').nth(1) {
                        for part in bracket.trim_end_matches(']').split(',') {
                            let part = part.trim();
                            if let Some(n) = part.strip_prefix("ahead ") {
                                ahead = n.parse().unwrap_or(0);
                            } else if let Some(n) = part.strip_prefix("behind ") {
                                behind = n.parse().unwrap_or(0);
                            }
                        }
                    }
                }
            }
        }
    }

    let status_map = git_status_map(root);
    let mut numstat: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    if let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["diff", "--numstat", "HEAD"])
        .output()
    {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let mut cols = line.split('\t');
                let add = cols.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let del = cols.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                if let Some(path) = cols.next() {
                    numstat.insert(path.trim().to_owned(), (add, del));
                }
            }
        }
    }

    let changed_files: Vec<ChangedFile> = status_map
        .into_iter()
        .map(|(path, status)| {
            let (additions, deletions) = numstat.get(&path).copied().unwrap_or((0, 0));
            ChangedFile {
                path,
                status,
                additions,
                deletions,
            }
        })
        .collect();

    let diff = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["diff", "--unified=3", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();

    GitSummary {
        branch,
        ahead,
        behind,
        changed_files,
        diff,
    }
}

fn git_file_diff(root: &Path, rel: &str, status: Option<&str>, content: &str) -> String {
    if status == Some("?") {
        let mut out = format!(
            "--- /dev/null\n+++ b/{rel}\n@@ -0,0 +1,{} @@\n",
            content.lines().count()
        );
        for line in content.lines().take(200) {
            out.push('+');
            out.push_str(line);
            out.push('\n');
        }
        return out;
    }
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["diff", "--unified=3", "HEAD", "--", rel])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn select_project_harness(
    project: &str,
    prompt: &str,
    paths: &[String],
    override_id: Option<&str>,
) -> Option<TaskSelectionResult> {
    let data = board_route::data_dir().ok()?;
    let root = data.join("harness").join(project);
    let catalog = HarnessCatalog::open(root).ok()?;
    catalog
        .select_for_task(
            &TaskSelectionRequest {
                title: prompt.to_owned(),
                touched_paths: paths.to_vec(),
                lane: Some("working".to_owned()),
                override_harness_id: override_id.map(ToOwned::to_owned),
                ..Default::default()
            },
            None,
        )
        .ok()
}

fn extract_proposed_edits(text: &str) -> Vec<ProposedEdit> {
    let mut edits = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("```edit:") {
            let path = rest.trim().to_owned();
            if path.is_empty() {
                continue;
            }
            let mut buf = Vec::new();
            for inner in lines.by_ref() {
                if inner.trim() == "```" {
                    break;
                }
                buf.push(inner);
            }
            let content = if buf.is_empty() {
                String::new()
            } else {
                format!("{}\n", buf.join("\n"))
            };
            edits.push(ProposedEdit {
                summary: format!("Update {path} ({} lines)", buf.len()),
                path,
                content,
            });
        }
    }
    edits
}

fn strip_code_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("```") && trimmed.ends_with("```") {
        let mut lines: Vec<&str> = trimmed.lines().collect();
        if lines.len() >= 2 {
            lines.remove(0);
            lines.pop();
            return lines.join("\n");
        }
    }
    trimmed.to_owned()
}

fn detect_language(path: &str) -> &'static str {
    match Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "json" | "jsonl" => "json",
        "css" | "scss" => "css",
        "html" | "svg" => "html",
        "md" => "markdown",
        "toml" | "yaml" | "yml" => "config",
        "sh" | "bash" | "zsh" => "shell",
        "py" => "python",
        "sql" => "sql",
        _ => "text",
    }
}

fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map(|(p, _)| p).unwrap_or("")
}

fn fuzzy_match(path: &str, needle: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if lower.contains(needle) {
        return true;
    }
    let mut chars = needle.chars();
    let mut cur = match chars.next() {
        Some(c) => c,
        None => return true,
    };
    for ch in lower.chars() {
        if ch == cur {
            cur = match chars.next() {
                Some(c) => c,
                None => return true,
            };
        }
    }
    false
}

fn fuzzy_rank(path: &str, needle: &str) -> i32 {
    let lower = path.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    if file_name == needle {
        return 100;
    }
    if file_name.starts_with(needle) {
        return 80;
    }
    if file_name.contains(needle) {
        return 60;
    }
    if lower.contains(needle) {
        return 40;
    }
    10
}

// ============================================================================
// Append-Only Thread Persistence
// ============================================================================

fn with_thread_lock<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    f()
}

fn thread_log_path(data_dir: &Path, project: &str) -> Result<PathBuf, String> {
    let dir = data_dir.join("code-threads");
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir.join(format!("{project}.jsonl")))
}

fn append_thread_event(data_dir: &Path, project: &str, event: &ThreadEvent) -> Result<(), String> {
    let path = thread_log_path(data_dir, project)?;
    let line = serde_json::to_string(event).map_err(|err| err.to_string())?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|err| err.to_string())?;
    writeln!(file, "{line}").map_err(|err| err.to_string())?;
    file.sync_all().map_err(|err| err.to_string())
}

fn load_threads(data_dir: &Path, project: &str) -> Result<Vec<CodeThread>, String> {
    let path = thread_log_path(data_dir, project)?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let mut map: BTreeMap<String, CodeThread> = BTreeMap::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(ev) = serde_json::from_str::<ThreadEvent>(line) else {
            continue;
        };
        match ev {
            ThreadEvent::Created { thread } => {
                map.insert(thread.id.clone(), *thread);
            }
            ThreadEvent::TurnAppended {
                thread_id,
                title,
                turn,
            } => {
                if let Some(thread) = map.get_mut(&thread_id) {
                    if let Some(new_title) = title {
                        thread.title = new_title;
                    }
                    thread.updated_at_ms = turn.ts_ms;
                    thread.messages.push(*turn);
                }
            }
            ThreadEvent::MetaUpdated {
                thread_id,
                title,
                pinned,
                status,
                permission_mode,
                updated_at_ms,
            } => {
                if let Some(thread) = map.get_mut(&thread_id) {
                    if let Some(t) = title {
                        thread.title = t;
                    }
                    if let Some(p) = pinned {
                        thread.pinned = p;
                    }
                    if let Some(s) = status {
                        thread.status = s;
                    }
                    if let Some(m) = permission_mode {
                        thread.permission_mode = m;
                    }
                    thread.updated_at_ms = updated_at_ms;
                }
            }
            ThreadEvent::Reverted {
                thread_id,
                keep_count,
                updated_at_ms,
            } => {
                if let Some(thread) = map.get_mut(&thread_id) {
                    thread.messages.truncate(keep_count);
                    thread.updated_at_ms = updated_at_ms;
                }
            }
            ThreadEvent::Deleted { thread_id } => {
                map.remove(&thread_id);
            }
        }
    }
    let mut list: Vec<CodeThread> = map.into_values().collect();
    list.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
    });
    Ok(list)
}

fn normalize_permission_mode(raw: Option<&str>) -> String {
    match raw.map(str::trim) {
        Some("plan") => "plan".to_owned(),
        Some("auto_edit") => "auto_edit".to_owned(),
        Some("full_auto") => "full_auto".to_owned(),
        _ => "ask".to_owned(),
    }
}

fn normalize_thread_status(raw: &str) -> String {
    match raw.trim() {
        "settled" => "settled".to_owned(),
        _ => "active".to_owned(),
    }
}

fn slugify_branch(raw: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 32 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        "thread".to_owned()
    } else {
        trimmed
    }
}

fn next_seq() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

fn build_turn_diff(pairs: &[(String, Option<String>, String)]) -> String {
    let mut out = String::new();
    for (rel, old_opt, new_text) in pairs {
        let new_lines: Vec<&str> = new_text.lines().collect();
        match old_opt {
            None => {
                out.push_str(&format!(
                    "--- /dev/null\n+++ b/{rel}\n@@ -0,0 +1,{} @@\n",
                    new_lines.len()
                ));
                for line in &new_lines {
                    out.push('+');
                    out.push_str(line);
                    out.push('\n');
                }
            }
            Some(old_text) => {
                if old_text == new_text {
                    continue;
                }
                let old_lines: Vec<&str> = old_text.lines().collect();
                let mut prefix = 0usize;
                while prefix < old_lines.len()
                    && prefix < new_lines.len()
                    && old_lines[prefix] == new_lines[prefix]
                {
                    prefix += 1;
                }
                let mut suffix = 0usize;
                while suffix + prefix < old_lines.len()
                    && suffix + prefix < new_lines.len()
                    && old_lines[old_lines.len() - 1 - suffix]
                        == new_lines[new_lines.len() - 1 - suffix]
                {
                    suffix += 1;
                }
                let ctx_start = prefix.saturating_sub(3);
                let old_end = (old_lines.len() - suffix + 3).min(old_lines.len());
                let new_end = (new_lines.len() - suffix + 3).min(new_lines.len());
                let old_count = old_end.saturating_sub(ctx_start);
                let new_count = new_end.saturating_sub(ctx_start);
                out.push_str(&format!(
                    "--- a/{rel}\n+++ b/{rel}\n@@ -{},{} +{},{} @@\n",
                    ctx_start + 1,
                    old_count,
                    ctx_start + 1,
                    new_count
                ));
                for line in &old_lines[ctx_start..prefix] {
                    out.push(' ');
                    out.push_str(line);
                    out.push('\n');
                }
                for line in &old_lines[prefix..old_lines.len() - suffix] {
                    out.push('-');
                    out.push_str(line);
                    out.push('\n');
                }
                for line in &new_lines[prefix..new_lines.len() - suffix] {
                    out.push('+');
                    out.push_str(line);
                    out.push('\n');
                }
                let tail_start = old_lines.len() - suffix;
                for line in &old_lines[tail_start..old_end] {
                    out.push(' ');
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
    }
    out
}

fn derive_thread_title(prompt: &str) -> String {
    let clean: String = prompt
        .lines()
        .next()
        .unwrap_or(prompt)
        .trim()
        .chars()
        .take(56)
        .collect();
    if clean.is_empty() {
        "Composer thread".to_owned()
    } else {
        clean
    }
}

pub(crate) fn safe_project(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(96)
        .collect();
    if clean.is_empty() {
        "jarvis".to_owned()
    } else {
        clean
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn err_resp(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

pub(crate) fn resolve_project_root_for_sandbox(_project: &str) -> PathBuf {
    primary_workspace_root()
}

pub(crate) fn load_thread_for_agent(
    data_dir: &Path,
    project: &str,
    thread_id: &str,
) -> Result<CodeThread, String> {
    let clean = safe_project(project);
    let threads = with_thread_lock(|| load_threads(data_dir, &clean))?;
    threads
        .into_iter()
        .find(|t| t.id == thread_id)
        .ok_or_else(|| format!("thread `{thread_id}` not found"))
}

pub(crate) fn append_agent_turns(
    data_dir: &Path,
    project: &str,
    thread_id: &str,
    prompt: &str,
    permission_mode: &str,
    user_turn: ThreadTurn,
    assistant_turn: ThreadTurn,
) -> Result<CodeThread, String> {
    let clean = safe_project(project);
    with_thread_lock(|| {
        let existing = load_threads(data_dir, &clean)?
            .into_iter()
            .find(|t| t.id == thread_id)
            .ok_or_else(|| format!("thread `{thread_id}` not found"))?;
        let updated_title = if existing.messages.is_empty()
            && matches!(
                existing.title.as_str(),
                "New composer thread" | "New thread"
            ) {
            Some(derive_thread_title(prompt))
        } else {
            None
        };
        if existing.permission_mode != permission_mode {
            append_thread_event(
                data_dir,
                &clean,
                &ThreadEvent::MetaUpdated {
                    thread_id: thread_id.to_string(),
                    title: None,
                    pinned: None,
                    status: None,
                    permission_mode: Some(permission_mode.to_string()),
                    updated_at_ms: user_turn.ts_ms,
                },
            )?;
        }
        append_thread_event(
            data_dir,
            &clean,
            &ThreadEvent::TurnAppended {
                thread_id: thread_id.to_string(),
                title: updated_title,
                turn: Box::new(user_turn),
            },
        )?;
        append_thread_event(
            data_dir,
            &clean,
            &ThreadEvent::TurnAppended {
                thread_id: thread_id.to_string(),
                title: None,
                turn: Box::new(assistant_turn),
            },
        )?;
        load_threads(data_dir, &clean)?
            .into_iter()
            .find(|t| t.id == thread_id)
            .ok_or_else(|| "thread missing after append".to_string())
    })
}

pub(crate) fn extract_proposed_edits_pub(text: &str) -> Vec<ProposedEdit> {
    extract_proposed_edits(text)
}

pub(crate) fn normalize_permission_mode_pub(raw: Option<&str>) -> String {
    normalize_permission_mode(raw)
}

pub(crate) fn now_ms_pub() -> i64 {
    now_ms()
}

pub(crate) fn next_seq_pub() -> u64 {
    next_seq()
}

pub(crate) fn resolve_allowed_root_pub(
    project: &str,
    requested: Option<&str>,
) -> Result<PathBuf, (StatusCode, String)> {
    resolve_allowed_root(project, requested)
}
