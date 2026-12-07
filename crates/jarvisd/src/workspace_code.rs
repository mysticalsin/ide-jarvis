//! Cursor-grade workspace editor, Orca-style worktree switcher, live Git diffs,
//! real integrated PTY shell, `Cmd+K` inline AI edit, and persistent thread-first
//! AI Composer backed by `jarvisd`'s universal LLM connector and auto-harness router.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path as AxumPath, Query};
use axum::http::StatusCode;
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
        .route("/v1/code/terminal", post(spawn_workspace_terminal))
        .route("/v1/code/inline-edit", post(inline_edit))
        .route("/v1/code/threads", get(list_threads).post(create_thread))
        .route("/v1/code/threads/{id}", delete(delete_thread))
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
    #[serde(default = "default_true")]
    scrub_secrets: bool,
}

fn default_project() -> String {
    "jarvis".to_owned()
}

fn default_true() -> bool {
    true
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
struct ProposedEdit {
    path: String,
    summary: String,
    content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ThreadTurn {
    id: String,
    role: String,
    content: String,
    ts_ms: i64,
    #[serde(default)]
    attached_files: Vec<String>,
    #[serde(default)]
    include_diff: bool,
    #[serde(default)]
    harness_id: Option<String>,
    #[serde(default)]
    harness_name: Option<String>,
    #[serde(default)]
    harness_accent: Option<String>,
    #[serde(default)]
    harness_mode: Option<String>,
    #[serde(default)]
    provider_name: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    latency_ms: Option<u64>,
    #[serde(default)]
    scrubbed_secrets: usize,
    #[serde(default)]
    edits: Vec<ProposedEdit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CodeThread {
    id: String,
    project: String,
    title: String,
    #[serde(default)]
    card_id: Option<String>,
    #[serde(default)]
    workspace_root: Option<String>,
    created_at_ms: i64,
    updated_at_ms: i64,
    #[serde(default)]
    messages: Vec<ThreadTurn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ThreadEvent {
    Created {
        thread: Box<CodeThread>,
    },
    TurnAppended {
        thread_id: String,
        title: Option<String>,
        turn: Box<ThreadTurn>,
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

async fn inline_edit(Json(body): Json<InlineEditBody>) -> Response {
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

    let outcome = match llm::run_completion(llm::ChatBody {
        provider_id: body.provider_id,
        model: body.model,
        system: Some(system),
        prompt: Some(user_prompt),
        messages: Vec::new(),
        temperature: Some(0.15),
        max_tokens: Some(2048),
        scrub_secrets: true,
    })
    .await
    {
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
    let id = format!("thr-{now}");
    let title = body
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("New composer thread")
        .to_owned();
    let thread = CodeThread {
        id,
        project: project.clone(),
        title,
        card_id: body.card_id,
        workspace_root: body.workspace_root,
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

async fn send_thread_message(
    AxumPath(thread_id): AxumPath<String>,
    Json(body): Json<SendMessageBody>,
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
    let root = match resolve_allowed_root(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };

    // Ensure thread exists (auto-create if first message targets a new id)
    let existing = match with_thread_lock(|| -> Result<CodeThread, String> {
        let threads = load_threads(&data_dir, &project)?;
        if let Some(found) = threads.into_iter().find(|t| t.id == thread_id) {
            Ok(found)
        } else {
            let now = now_ms();
            let thread = CodeThread {
                id: thread_id.clone(),
                project: project.clone(),
                title: derive_thread_title(&prompt),
                card_id: None,
                workspace_root: Some(root.display().to_string()),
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

    let system = format!(
        "{harness_header}\n\
        When proposing complete file changes the user can apply with 1 click, wrap the full updated file inside:\n\
        ```edit:relative/path/to/file.ext\n<full file content>\n```\n\
        Keep explanations crisp and grounded in the provided workspace context."
    );

    let outcome = match llm::run_completion(llm::ChatBody {
        provider_id: body.provider_id,
        model: body.model,
        system: Some(system),
        prompt: None,
        messages,
        temperature: Some(0.2),
        max_tokens: Some(4096),
        scrub_secrets: body.scrub_secrets,
    })
    .await
    {
        Ok(res) => res,
        Err((status, message)) => return err_resp(status, message),
    };

    let edits = extract_proposed_edits(&outcome.text);
    let now = now_ms();
    let user_turn = ThreadTurn {
        id: format!("u-{now}"),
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
        latency_ms: None,
        scrubbed_secrets: 0,
        edits: Vec::new(),
    };
    let assistant_turn = ThreadTurn {
        id: format!("a-{}", now + 1),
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
        latency_ms: Some(outcome.latency_ms),
        scrubbed_secrets: outcome.scrubbed_secrets,
        edits,
    };

    let updated_title = if existing.messages.is_empty() && existing.title == "New composer thread" {
        Some(derive_thread_title(&prompt))
    } else {
        None
    };

    let updated_thread = match with_thread_lock(|| -> Result<CodeThread, String> {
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
            ThreadEvent::Deleted { thread_id } => {
                map.remove(&thread_id);
            }
        }
    }
    let mut list: Vec<CodeThread> = map.into_values().collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.updated_at_ms));
    Ok(list)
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

fn safe_project(raw: &str) -> String {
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
