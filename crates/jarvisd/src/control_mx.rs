//! MXterm-inspired Multi-Pane Terminal Command Center & Agent Control Room API.
//!
//! Built clean-room on top of `jarvis-pty`, `jarvis-harness`, and `jarvisd`'s universal LLM hub:
//! - Real interactive PTY pane spawn / write / resize / kill / ANSI-stripped Chat View
//! - Honest `$PATH` detection of installed coding agent CLIs & dev tools
//! - Fixed, auditable local Command Recipes (`Ctrl+J`) with custom user recipe persistence
//! - Append-only Multi-Agent Control Room discussion bus (`@mention`, `probe` vs `execute`, Markdown export)
//! - Real measured Linux host telemetry (`/proc/loadavg`, `/proc/meminfo`, `/proc/uptime`, `/proc/net/tcp`, `df`)
//! - Real measured LLM Token Meter (`llm-usage.jsonl`)
//! - Local/Tailscale Remote Access pairing codes & per-pane `off|view|control` sharing policies

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path as UrlPath, Query};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use jarvis_harness::{HarnessCatalog, TaskSelectionRequest};
use jarvis_pty::{SessionId, SessionLabel, SessionOwner, Size, SpawnRequest};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{board_route, llm, start, workspace_code};

pub fn router() -> Router {
    Router::new()
        .route("/v1/control/cli-catalog", get(cli_catalog))
        .route("/v1/control/panes", post(spawn_pane))
        .route("/v1/control/panes/{id}/write", post(write_pane))
        .route("/v1/control/panes/{id}/resize", post(resize_pane))
        .route("/v1/control/panes/{id}/kill", post(kill_pane))
        .route("/v1/control/panes/{id}/chat", get(pane_chat_view))
        .route("/v1/control/recipes", get(list_recipes).post(create_recipe))
        .route("/v1/control/recipes/{id}", delete(delete_recipe))
        .route("/v1/control/room", get(list_room_messages))
        .route("/v1/control/room/messages", post(post_room_message))
        .route("/v1/control/room/export.md", get(export_room_markdown))
        .route("/v1/control/telemetry", get(host_telemetry))
        .route("/v1/control/tokens", get(token_meter))
        .route("/v1/control/remote", get(remote_status))
        .route("/v1/control/remote/pair", post(create_pairing_code))
        .route(
            "/v1/control/remote/pair/{code}",
            delete(revoke_pairing_code),
        )
        .route("/v1/control/remote/share", post(update_pane_share))
}

// ============================================================================
// 1. Honest Installed CLI Catalog
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub(crate) struct CliEntry {
    pub id: String,
    pub name: String,
    pub binary: String,
    pub category: String,
    pub description: String,
    pub installed: bool,
    pub resolved_path: Option<String>,
    pub default_args: Vec<String>,
}

pub(crate) fn detect_cli_catalog() -> Vec<CliEntry> {
    let shell_bin = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty() && Path::new(s).exists())
        .unwrap_or_else(|| "/bin/bash".to_owned());

    type CliSpec<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str, &'a [&'a str]);
    let specs: &[CliSpec<'_>] = &[
        (
            "shell",
            "Interactive Shell",
            &shell_bin,
            "shell",
            "Native login shell inside the workspace",
            &[],
        ),
        (
            "claude",
            "Claude Code",
            "claude",
            "agent",
            "Anthropic agentic coding CLI",
            &[],
        ),
        (
            "codex",
            "Codex CLI",
            "codex",
            "agent",
            "OpenAI coding CLI",
            &[],
        ),
        (
            "gemini",
            "Gemini CLI",
            "gemini",
            "agent",
            "Google Gemini terminal agent",
            &[],
        ),
        (
            "opencode",
            "OpenCode",
            "opencode",
            "agent",
            "Multi-provider TUI coding agent",
            &[],
        ),
        (
            "aider",
            "Aider",
            "aider",
            "agent",
            "Git-aware AI pair programmer",
            &[],
        ),
        (
            "hermes",
            "Hermes Agent",
            "hermes",
            "agent",
            "Nous Research self-improving terminal agent",
            &[],
        ),
        (
            "gh",
            "GitHub CLI",
            "gh",
            "devops",
            "Pull requests, Actions CI, and releases",
            &["status"],
        ),
        (
            "cargo",
            "Cargo (Rust)",
            "cargo",
            "build",
            "Rust compiler, test runner, and Clippy",
            &["--version"],
        ),
        (
            "pnpm",
            "pnpm (Node)",
            "pnpm",
            "build",
            "Frontend build and Playwright test runner",
            &["--version"],
        ),
        (
            "python3",
            "Python 3",
            "python3",
            "build",
            "Python runtime and factory sidecar",
            &["--version"],
        ),
        (
            "docker",
            "Docker",
            "docker",
            "infra",
            "Isolated container runtimes and QA pipelines",
            &["ps"],
        ),
    ];

    let mut list: Vec<CliEntry> = specs
        .iter()
        .map(|(id, name, bin, cat, desc, args)| {
            let resolved = resolve_binary(bin);
            CliEntry {
                id: (*id).to_owned(),
                name: (*name).to_owned(),
                binary: (*bin).to_owned(),
                category: (*cat).to_owned(),
                description: (*desc).to_owned(),
                installed: resolved.is_some(),
                resolved_path: resolved,
                default_args: args.iter().map(|s| (*s).to_owned()).collect(),
            }
        })
        .collect();

    let box_probe = jarvis_workspace::probe_strands_box_details();
    list.push(CliEntry {
        id: "strands-box".to_owned(),
        name: "Strands Box".to_owned(),
        binary: box_probe
            .binary_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "box".to_owned()),
        category: "infra".to_owned(),
        description: "Zero-trust Dogwood policy & credential-proxy agent sandbox".to_owned(),
        installed: box_probe.available,
        resolved_path: box_probe
            .available
            .then(|| {
                box_probe
                    .binary_path
                    .as_ref()
                    .map(|p| p.display().to_string())
            })
            .flatten(),
        default_args: vec!["--version".to_owned()],
    });
    list
}

fn resolve_binary(binary: &str) -> Option<String> {
    let p = Path::new(binary);
    if p.is_absolute() || binary.contains('/') {
        return p.is_file().then(|| p.display().to_string());
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate.display().to_string());
        }
    }
    None
}

async fn cli_catalog() -> Response {
    let items = detect_cli_catalog();
    let installed_count = items.iter().filter(|c| c.installed).count();
    (
        StatusCode::OK,
        Json(json!({
            "installed_count": installed_count,
            "total_count": items.len(),
            "clis": items,
        })),
    )
        .into_response()
}

// ============================================================================
// 2. Multi-Pane Live PTY Management & Terminal <-> Chat View
// ============================================================================

#[derive(Deserialize)]
struct SpawnPaneBody {
    #[serde(default = "default_project")]
    project_id: String,
    #[serde(default)]
    card_id: Option<String>,
    #[serde(default)]
    label: Option<String>,
    /// `shell`, `dev`, `tests`, `logs`, or a CLI id from `/v1/control/cli-catalog`.
    #[serde(default)]
    preset: Option<String>,
    /// Optional command automatically typed into the spawned shell once ready.
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
}

fn default_project() -> String {
    "jarvis".to_owned()
}

async fn spawn_pane(Json(body): Json<SpawnPaneBody>) -> Response {
    let preset = body
        .preset
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("shell");

    let workspace_root = workspace_code::primary_workspace_root();
    let cwd = match body.cwd.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let candidate = PathBuf::from(raw);
            let Ok(canonical) = fs::canonicalize(&candidate) else {
                return err(
                    StatusCode::BAD_REQUEST,
                    format!("directory not found: {raw}"),
                );
            };
            if !canonical.is_dir() {
                return err(StatusCode::BAD_REQUEST, format!("not a directory: {raw}"));
            }
            if !canonical.starts_with(&workspace_root) {
                return err(
                    StatusCode::FORBIDDEN,
                    "pane cwd must stay inside the active workspace root",
                );
            }
            canonical
        }
        None => workspace_root,
    };

    let catalog = detect_cli_catalog();
    let shell_bin = catalog
        .iter()
        .find(|c| c.id == "shell")
        .and_then(|c| c.resolved_path.clone())
        .unwrap_or_else(|| "/bin/bash".to_owned());

    let (program, args, role_tag, startup_cmd): (String, Vec<String>, String, Option<String>) =
        match preset {
            "shell" => (
                shell_bin,
                Vec::new(),
                "shell".to_owned(),
                body.command.clone(),
            ),
            "dev" => (
                shell_bin,
                Vec::new(),
                "dev-server".to_owned(),
                body.command.clone().or_else(|| {
                    Some("echo 'Dev server pane ready — run your dev command'".to_owned())
                }),
            ),
            "tests" => (
                shell_bin,
                Vec::new(),
                "test-runner".to_owned(),
                body.command
                    .clone()
                    .or_else(|| Some("echo 'Test runner pane ready'".to_owned())),
            ),
            "logs" => (
                shell_bin,
                Vec::new(),
                "logs".to_owned(),
                body.command
                    .clone()
                    .or_else(|| Some("git log -n 8 --oneline".to_owned())),
            ),
            other => {
                if let Some(cli) = catalog.iter().find(|c| c.id == other) {
                    if let Some(ref resolved) = cli.resolved_path {
                        if cli.category == "agent" {
                            (resolved.clone(), Vec::new(), cli.id.clone(), None)
                        } else {
                            let cmd = body.command.clone().unwrap_or_else(|| {
                                if cli.default_args.is_empty() {
                                    cli.binary.clone()
                                } else {
                                    format!("{} {}", cli.binary, cli.default_args.join(" "))
                                }
                            });
                            (shell_bin, Vec::new(), cli.id.clone(), Some(cmd))
                        }
                    } else {
                        return err(
                            StatusCode::FAILED_DEPENDENCY,
                            format!(
                                "CLI '{}' ({}) is not installed on PATH on this machine",
                                cli.name, cli.binary
                            ),
                        );
                    }
                } else {
                    return err(
                        StatusCode::BAD_REQUEST,
                        format!("unknown pane preset: {other}"),
                    );
                }
            }
        };

    let pane_label = body
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| role_tag.clone());

    let req = SpawnRequest {
        cwd: cwd.clone(),
        env: vec![
            (OsString::from("TERM"), OsString::from("xterm-256color")),
            (OsString::from("COLORTERM"), OsString::from("truecolor")),
        ],
        program: OsString::from(&program),
        args: args.iter().map(OsString::from).collect(),
        size: Size {
            cols: body.cols.unwrap_or(112).clamp(40, 320),
            rows: body.rows.unwrap_or(24).clamp(8, 120),
        },
        owner: SessionOwner::Human,
        label: SessionLabel {
            project_id: safe_id(&body.project_id, "jarvis"),
            card_id: body
                .card_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| pane_label.clone()),
            agent_id: role_tag,
        },
    };

    let manager = start::pty_manager();
    match manager.spawn(req) {
        Ok(id) => {
            if let Some(cmd) = startup_cmd
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let mut bytes = cmd.as_bytes().to_vec();
                bytes.push(b'\n');
                let _ = manager.write(&id, &bytes);
            }
            let snap = manager.inspect(&id).ok();
            (
                StatusCode::CREATED,
                Json(json!({
                    "id": id.as_str(),
                    "program": program,
                    "cwd": cwd.display().to_string(),
                    "label": pane_label,
                    "pid": snap.and_then(|s| s.pid),
                })),
            )
                .into_response()
        }
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct WritePaneBody {
    input: String,
    #[serde(default)]
    newline: bool,
}

async fn write_pane(UrlPath(id): UrlPath<String>, Json(body): Json<WritePaneBody>) -> Response {
    if body.input.len() > 32_768 {
        return err(StatusCode::BAD_REQUEST, "input exceeds 32 KiB limit");
    }
    let mut payload = body.input.into_bytes();
    if body.newline && !payload.ends_with(b"\n") && !payload.ends_with(b"\r") {
        payload.push(b'\n');
    }
    let manager = start::pty_manager();
    match manager.write(&SessionId::new(&id), &payload) {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "id": id, "bytes_written": payload.len() })),
        )
            .into_response(),
        Err(e) => err(StatusCode::NOT_FOUND, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ResizePaneBody {
    cols: u16,
    rows: u16,
}

async fn resize_pane(UrlPath(id): UrlPath<String>, Json(body): Json<ResizePaneBody>) -> Response {
    let manager = start::pty_manager();
    let size = Size {
        cols: body.cols.clamp(20, 400),
        rows: body.rows.clamp(4, 200),
    };
    match manager.resize(&SessionId::new(&id), size) {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "id": id, "cols": size.cols, "rows": size.rows })),
        )
            .into_response(),
        Err(e) => err(StatusCode::NOT_FOUND, e.to_string()),
    }
}

async fn kill_pane(UrlPath(id): UrlPath<String>) -> Response {
    let manager = start::pty_manager();
    match manager.kill(&SessionId::new(&id)) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true, "killed": id }))).into_response(),
        Err(e) => err(StatusCode::NOT_FOUND, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ChatViewQuery {
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
struct ChatViewTurn {
    index: usize,
    kind: String, // "command" | "output" | "prompt"
    text: String,
}

async fn pane_chat_view(
    UrlPath(id): UrlPath<String>,
    Query(query): Query<ChatViewQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(160).clamp(10, 500);
    let manager = start::pty_manager();
    let sid = SessionId::new(&id);
    let snap = match manager.inspect(&sid) {
        Ok(s) => s,
        Err(e) => return err(StatusCode::NOT_FOUND, e.to_string()),
    };
    let lines = manager.recent_lines(&sid, limit).unwrap_or_default();
    let turns = group_lines_into_turns(&lines);

    (
        StatusCode::OK,
        Json(json!({
            "id": snap.id,
            "agent_id": snap.agent_id,
            "card_id": snap.card_id,
            "running": snap.running,
            "needs_input": snap.needs_input,
            "line_count": lines.len(),
            "turns": turns,
        })),
    )
        .into_response()
}

fn group_lines_into_turns(lines: &[String]) -> Vec<ChatViewTurn> {
    let mut turns: Vec<ChatViewTurn> = Vec::new();
    let mut buf: Vec<String> = Vec::new();
    let mut idx = 0usize;

    let flush_output = |turns: &mut Vec<ChatViewTurn>, buf: &mut Vec<String>, idx: &mut usize| {
        if !buf.is_empty() {
            let joined = buf.join("\n").trim().to_owned();
            if !joined.is_empty() {
                *idx += 1;
                turns.push(ChatViewTurn {
                    index: *idx,
                    kind: "output".to_owned(),
                    text: joined,
                });
            }
            buf.clear();
        }
    };

    for raw in lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let is_prompt = trimmed.ends_with('?')
            && (trimmed.to_ascii_lowercase().contains("allow")
                || trimmed.to_ascii_lowercase().contains("continue")
                || trimmed.to_ascii_lowercase().contains("[y/n]")
                || trimmed.to_ascii_lowercase().contains("approve"));
        let is_command = trimmed.starts_with("$ ")
            || trimmed.starts_with("❯ ")
            || trimmed.starts_with("› ")
            || trimmed.contains(":~$ ")
            || trimmed.contains(":/# ");

        if is_prompt {
            flush_output(&mut turns, &mut buf, &mut idx);
            idx += 1;
            turns.push(ChatViewTurn {
                index: idx,
                kind: "prompt".to_owned(),
                text: trimmed.to_owned(),
            });
        } else if is_command {
            flush_output(&mut turns, &mut buf, &mut idx);
            idx += 1;
            turns.push(ChatViewTurn {
                index: idx,
                kind: "command".to_owned(),
                text: trimmed.to_owned(),
            });
        } else {
            buf.push(raw.clone());
        }
    }
    flush_output(&mut turns, &mut buf, &mut idx);
    turns
}

// ============================================================================
// 3. MXterm-Style Fixed Command Recipes (Ctrl+J)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CommandRecipe {
    id: String,
    title: String,
    category: String,
    command: String,
    description: String,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    builtin: bool,
}

fn builtin_recipes() -> Vec<CommandRecipe> {
    vec![
        CommandRecipe {
            id: "git-status-short".into(),
            title: "Git status & branch".into(),
            category: "Git".into(),
            command: "git status -sb".into(),
            description: "Compact branch, ahead/behind, and modified file overview".into(),
            keywords: vec!["git".into(), "branch".into(), "status".into(), "diff".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "git-worktrees".into(),
            title: "List Git worktrees".into(),
            category: "Git".into(),
            command: "git worktree list".into(),
            description: "Show every isolated agent worktree and branch".into(),
            keywords: vec!["git".into(), "worktree".into(), "parallel".into(), "orca".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "git-recent-log".into(),
            title: "Recent commits graph".into(),
            category: "Git".into(),
            command: "git log --oneline --decorate -n 15".into(),
            description: "Show the last 15 commits with branch pointers".into(),
            keywords: vec!["git".into(), "log".into(), "commits".into(), "history".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "ports-listening".into(),
            title: "Listening TCP ports".into(),
            category: "Network".into(),
            command: "ss -tulpn 2>/dev/null || netstat -tulpn 2>/dev/null || lsof -iTCP -sTCP:LISTEN".into(),
            description: "Inspect every process bound to a local TCP/UDP port".into(),
            keywords: vec!["ports".into(), "network".into(), "listen".into(), "conflict".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "disk-usage".into(),
            title: "Disk usage summary".into(),
            category: "System".into(),
            command: "df -h".into(),
            description: "Check mounted filesystem capacity and free space".into(),
            keywords: vec!["disk".into(), "df".into(), "storage".into(), "space".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "large-files".into(),
            title: "Find large files (>50MB)".into(),
            category: "System".into(),
            command: "find . -maxdepth 4 -type f -size +50M -exec ls -lh {} + 2>/dev/null | head -n 20".into(),
            description: "Locate oversized build artifacts or logs in the workspace".into(),
            keywords: vec!["disk".into(), "large".into(), "files".into(), "cleanup".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "memory-top".into(),
            title: "Top memory processes".into(),
            category: "System".into(),
            command: "ps -eo pid,ppid,%cpu,%mem,comm --sort=-%mem | head -n 15".into(),
            description: "Show the top 15 processes by RAM utilization".into(),
            keywords: vec!["memory".into(), "ram".into(), "cpu".into(), "ps".into(), "processes".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "rust-check-test".into(),
            title: "Rust fmt + clippy + test".into(),
            category: "Rust".into(),
            command: "cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked".into(),
            description: "Run the full Rust formatting, Clippy, and test gate".into(),
            keywords: vec!["rust".into(), "cargo".into(), "clippy".into(), "test".into(), "gate".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "web-typecheck-build".into(),
            title: "Web typecheck & build".into(),
            category: "Web".into(),
            command: "pnpm --dir apps/web typecheck && pnpm --dir apps/web build".into(),
            description: "Verify TypeScript types and Vite production bundle".into(),
            keywords: vec!["web".into(), "pnpm".into(), "vite".into(), "typescript".into(), "build".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "docker-ps".into(),
            title: "Running Docker containers".into(),
            category: "Docker".into(),
            command: "docker ps --format 'table {{.Names}}\t{{.Status}}\t{{.Ports}}'".into(),
            description: "Inspect active local Docker sandboxes and services".into(),
            keywords: vec!["docker".into(), "containers".into(), "sandbox".into()],
            builtin: true,
        },
        CommandRecipe {
            id: "strands-box-version".into(),
            title: "Strands Box runtime version".into(),
            category: "Sandbox".into(),
            command: "${JARVIS_STRANDS_BOX_BIN:-$HOME/.strands/box-core/box} --version".into(),
            description: "Inspect the installed strands-agents/box Core binary version".into(),
            keywords: vec![
                "strands".into(),
                "box".into(),
                "dogwood".into(),
                "sandbox".into(),
                "policy".into(),
            ],
            builtin: true,
        },
    ]
}

#[derive(Deserialize)]
struct RecipeQuery {
    #[serde(default)]
    q: Option<String>,
}

#[derive(Deserialize)]
struct CreateRecipeBody {
    title: String,
    #[serde(default = "default_custom_cat")]
    category: String,
    command: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    keywords: Vec<String>,
}

fn default_custom_cat() -> String {
    "Custom".to_owned()
}

fn recipes_path(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = data_dir.join("control");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("recipes.json"))
}

fn load_custom_recipes(data_dir: &Path) -> Vec<CommandRecipe> {
    let Ok(path) = recipes_path(data_dir) else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_custom_recipes(data_dir: &Path, items: &[CommandRecipe]) -> Result<(), String> {
    let path = recipes_path(data_dir)?;
    let bytes = serde_json::to_vec_pretty(items).map_err(|e| e.to_string())?;
    fs::write(path, bytes).map_err(|e| e.to_string())
}

async fn list_recipes(Query(query): Query<RecipeQuery>) -> Response {
    let mut all = builtin_recipes();
    if let Ok(dir) = board_route::data_dir() {
        let custom = with_mx_lock(|| Ok(load_custom_recipes(&dir))).unwrap_or_default();
        all.extend(custom);
    }
    if let Some(needle) = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
    {
        all.retain(|r| {
            r.title.to_ascii_lowercase().contains(&needle)
                || r.category.to_ascii_lowercase().contains(&needle)
                || r.command.to_ascii_lowercase().contains(&needle)
                || r.description.to_ascii_lowercase().contains(&needle)
                || r.keywords
                    .iter()
                    .any(|k| k.to_ascii_lowercase().contains(&needle))
        });
    }
    (StatusCode::OK, Json(json!({ "recipes": all }))).into_response()
}

async fn create_recipe(Json(body): Json<CreateRecipeBody>) -> Response {
    let title = body.title.trim();
    let command = body.command.trim();
    if title.is_empty() || command.is_empty() {
        return err(StatusCode::BAD_REQUEST, "title and command are required");
    }
    let Ok(data_dir) = board_route::data_dir() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "data dir unavailable");
    };
    let recipe = CommandRecipe {
        id: format!("custom-{}", next_id()),
        title: title.to_owned(),
        category: body.category.trim().to_owned(),
        command: command.to_owned(),
        description: body.description.trim().to_owned(),
        keywords: body.keywords,
        builtin: false,
    };
    match with_mx_lock(|| {
        let mut items = load_custom_recipes(&data_dir);
        items.push(recipe.clone());
        save_custom_recipes(&data_dir, &items)
    }) {
        Ok(()) => (StatusCode::CREATED, Json(json!({ "recipe": recipe }))).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn delete_recipe(UrlPath(id): UrlPath<String>) -> Response {
    let Ok(data_dir) = board_route::data_dir() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "data dir unavailable");
    };
    match with_mx_lock(|| {
        let mut items = load_custom_recipes(&data_dir);
        let before = items.len();
        items.retain(|r| r.id != id);
        if items.len() == before {
            return Err("custom recipe not found".to_owned());
        }
        save_custom_recipes(&data_dir, &items)
    }) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => err(StatusCode::NOT_FOUND, e),
    }
}

// ============================================================================
// 4. Multi-Agent Control Room Discussion Bus (@mention, Probe/Execute, .md)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RoomMessage {
    id: String,
    ts_ms: i64,
    sender: String,
    target: String,
    mode: String, // "probe" | "execute"
    body: String,
    #[serde(default)]
    pane_id: Option<String>,
    #[serde(default)]
    delivered_to_pty: bool,
    #[serde(default)]
    harness_name: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

#[derive(Deserialize)]
struct PostRoomBody {
    #[serde(default = "default_sender")]
    sender: String,
    #[serde(default = "default_target")]
    target: String,
    #[serde(default = "default_mode")]
    mode: String,
    body: String,
    #[serde(default)]
    pane_id: Option<String>,
    #[serde(default)]
    deliver_to_pty: bool,
    #[serde(default)]
    ask_llm: bool,
    #[serde(default = "default_project")]
    project: String,
}

fn default_sender() -> String {
    "Operator".to_owned()
}
fn default_target() -> String {
    "Everyone".to_owned()
}
fn default_mode() -> String {
    "probe".to_owned()
}

fn room_log_path(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = data_dir.join("control");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("room.jsonl"))
}

fn load_room_messages(data_dir: &Path) -> Vec<RoomMessage> {
    let Ok(path) = room_log_path(data_dir) else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| serde_json::from_str::<RoomMessage>(line).ok())
        .collect()
}

fn append_room_message(data_dir: &Path, msg: &RoomMessage) -> Result<(), String> {
    let path = room_log_path(data_dir)?;
    let mut line = serde_json::to_string(msg).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    f.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

async fn list_room_messages() -> Response {
    let messages = board_route::data_dir()
        .ok()
        .and_then(|d| with_mx_lock(|| Ok(load_room_messages(&d))).ok())
        .unwrap_or_default();
    let participants: Vec<Value> = start::pty_manager()
        .list()
        .into_iter()
        .filter(|s| s.running && !s.archived)
        .map(|s| {
            let label = if !s.agent_id.is_empty() {
                s.agent_id
            } else {
                s.card_id.clone()
            };
            json!({
                "id": s.id,
                "label": label,
                "card_id": s.card_id,
                "needs_input": s.needs_input,
            })
        })
        .collect();
    (
        StatusCode::OK,
        Json(json!({
            "messages": messages,
            "participants": participants,
        })),
    )
        .into_response()
}

async fn post_room_message(Json(body): Json<PostRoomBody>) -> Response {
    let text = body.body.trim();
    if text.is_empty() {
        return err(StatusCode::BAD_REQUEST, "message body is required");
    }
    let Ok(data_dir) = board_route::data_dir() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "data dir unavailable");
    };
    let mode = if body.mode.eq_ignore_ascii_case("execute") {
        "execute".to_owned()
    } else {
        "probe".to_owned()
    };

    let mut delivered_to_pty = false;
    if body.deliver_to_pty {
        if let Some(ref pid) = body.pane_id {
            let mut bytes = text.as_bytes().to_vec();
            bytes.push(b'\n');
            if start::pty_manager()
                .write(&SessionId::new(pid), &bytes)
                .is_ok()
            {
                delivered_to_pty = true;
            }
        }
    }

    let user_msg = RoomMessage {
        id: format!("rm-{}", next_id()),
        ts_ms: now_ms(),
        sender: body.sender.trim().to_owned(),
        target: body.target.trim().to_owned(),
        mode: mode.clone(),
        body: text.to_owned(),
        pane_id: body.pane_id.clone(),
        delivered_to_pty,
        harness_name: None,
        model: None,
    };

    if let Err(e) = with_mx_lock(|| append_room_message(&data_dir, &user_msg)) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }

    let mut assistant_msg: Option<RoomMessage> = None;
    if body.ask_llm {
        let project = safe_id(&body.project, "jarvis");
        let harness = HarnessCatalog::open(data_dir.join("harness").join(&project))
            .ok()
            .and_then(|cat| {
                cat.select_for_task(
                    &TaskSelectionRequest {
                        title: text.to_owned(),
                        description: format!("Control Room {mode} to {}", user_msg.target),
                        touched_paths: Vec::new(),
                        lane: Some("working".to_owned()),
                        override_harness_id: None,
                        ..Default::default()
                    },
                    None,
                )
                .ok()
            });
        let history = with_mx_lock(|| Ok(load_room_messages(&data_dir))).unwrap_or_default();
        let transcript: String = history
            .iter()
            .rev()
            .take(8)
            .rev()
            .map(|m| format!("[{} -> {} ({})]: {}", m.sender, m.target, m.mode, m.body))
            .collect::<Vec<_>>()
            .join("\n");

        let system = format!(
            "You are the Coordinator inside IDE Jarvis Control Room. Mode: {mode}. Be concise, concrete, and engineering-focused.{}",
            harness
                .as_ref()
                .map(|h| format!(" Active harness: {} ({}).", h.selected.name, h.selected.tagline))
                .unwrap_or_default()
        );
        let chat_req = llm::ChatBody {
            provider_id: None,
            model: None,
            system: Some(system),
            prompt: Some(format!(
                "Recent Control Room transcript:\n{transcript}\n\nRespond to the latest message."
            )),
            messages: Vec::new(),
            temperature: Some(0.2),
            max_tokens: Some(400),
            scrub_secrets: true,
        };
        if let Ok(outcome) = llm::run_completion(chat_req).await {
            let reply = RoomMessage {
                id: format!("rm-{}", next_id()),
                ts_ms: now_ms(),
                sender: outcome.provider_name.clone(),
                target: user_msg.sender.clone(),
                mode: mode.clone(),
                body: outcome.text,
                pane_id: None,
                delivered_to_pty: false,
                harness_name: harness.map(|h| h.selected.name),
                model: Some(outcome.model),
            };
            let _ = with_mx_lock(|| append_room_message(&data_dir, &reply));
            assistant_msg = Some(reply);
        }
    }

    (
        StatusCode::CREATED,
        Json(json!({
            "message": user_msg,
            "reply": assistant_msg,
        })),
    )
        .into_response()
}

async fn export_room_markdown() -> Response {
    let messages = board_route::data_dir()
        .ok()
        .and_then(|d| with_mx_lock(|| Ok(load_room_messages(&d))).ok())
        .unwrap_or_default();
    let mut md = String::from("# IDE Jarvis — Control Room Transcript\n\n");
    if messages.is_empty() {
        md.push_str("_No Control Room messages recorded yet._\n");
    } else {
        for m in &messages {
            md.push_str(&format!(
                "### {} → {} (`{}`)\n\n{}\n\n",
                m.sender, m.target, m.mode, m.body
            ));
        }
    }
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/markdown; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"control-room-transcript.md\"",
            ),
        ],
        md,
    )
        .into_response()
}

// ============================================================================
// 5. Real Measured Host Telemetry HUD & Real Token Meter
// ============================================================================

pub(crate) fn measure_host_telemetry() -> Value {
    // Load average from /proc/loadavg
    let (load_1m, load_5m, load_15m) = fs::read_to_string("/proc/loadavg")
        .ok()
        .map(|s| {
            let parts: Vec<f64> = s
                .split_whitespace()
                .take(3)
                .filter_map(|p| p.parse::<f64>().ok())
                .collect();
            (
                parts.first().copied().unwrap_or(0.0),
                parts.get(1).copied().unwrap_or(0.0),
                parts.get(2).copied().unwrap_or(0.0),
            )
        })
        .unwrap_or((0.0, 0.0, 0.0));

    // Memory from /proc/meminfo
    let (mem_total_kb, mem_avail_kb) = fs::read_to_string("/proc/meminfo")
        .ok()
        .map(|s| {
            let mut total = 0u64;
            let mut avail = 0u64;
            for line in s.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    total = rest
                        .split_whitespace()
                        .next()
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0);
                } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                    avail = rest
                        .split_whitespace()
                        .next()
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0);
                }
            }
            (total, avail)
        })
        .unwrap_or((0, 0));
    let mem_used_kb = mem_total_kb.saturating_sub(mem_avail_kb);
    let mem_used_pct = if mem_total_kb > 0 {
        ((mem_used_kb as f64 / mem_total_kb as f64) * 100.0).round() as u64
    } else {
        0
    };

    // Uptime from /proc/uptime
    let uptime_secs = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|v| v as u64)
        .unwrap_or(0);

    // Disk usage via `df -Pk <workspace_root>`
    let root = workspace_code::primary_workspace_root();
    let (disk_used_pct, disk_avail_gb, disk_total_gb) = Command::new("df")
        .args(["-Pk", &root.display().to_string()])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            let line = text.lines().nth(1)?;
            let cols: Vec<&str> = line.split_whitespace().collect();
            let total_kb: u64 = cols.get(1)?.parse().ok()?;
            let avail_kb: u64 = cols.get(3)?.parse().ok()?;
            let pct: u64 = cols.get(4)?.trim_end_matches('%').parse().ok()?;
            Some((
                pct,
                (avail_kb as f64 / (1024.0 * 1024.0) * 10.0).round() / 10.0,
                (total_kb as f64 / (1024.0 * 1024.0) * 10.0).round() / 10.0,
            ))
        })
        .unwrap_or((0, 0.0, 0.0));

    // Listening TCP ports from /proc/net/tcp & /proc/net/tcp6
    let mut ports = std::collections::BTreeSet::new();
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        if let Ok(raw) = fs::read_to_string(path) {
            for line in raw.lines().skip(1) {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.get(3).copied() == Some("0A") {
                    if let Some(port_hex) = cols.get(1).and_then(|a| a.rsplit(':').next()) {
                        if let Ok(port) = u16::from_str_radix(port_hex, 16) {
                            ports.insert(port);
                        }
                    }
                }
            }
        }
    }
    let listening_ports: Vec<u16> = ports.into_iter().take(24).collect();
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    json!({
        "measured": true,
        "cpu_cores": cpu_cores,
        "load_1m": (load_1m * 100.0).round() / 100.0,
        "load_5m": (load_5m * 100.0).round() / 100.0,
        "load_15m": (load_15m * 100.0).round() / 100.0,
        "mem_used_mb": mem_used_kb / 1024,
        "mem_total_mb": mem_total_kb / 1024,
        "mem_used_pct": mem_used_pct,
        "disk_used_pct": disk_used_pct,
        "disk_avail_gb": disk_avail_gb,
        "disk_total_gb": disk_total_gb,
        "uptime_secs": uptime_secs,
        "listening_ports": listening_ports,
    })
}

async fn host_telemetry() -> Response {
    (StatusCode::OK, Json(measure_host_telemetry())).into_response()
}

async fn token_meter() -> Response {
    (StatusCode::OK, Json(llm::token_meter_summary())).into_response()
}

// ============================================================================
// 6. Remote Access Pairing & Per-Pane Sharing Policies
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct RemoteState {
    #[serde(default)]
    pairings: Vec<PairingRecord>,
    #[serde(default)]
    pane_shares: BTreeMap<String, PaneShare>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PairingRecord {
    code: String,
    label: String,
    created_at_ms: i64,
    expires_at_ms: i64,
    revoked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PaneShare {
    pane_id: String,
    mode: String, // "off" | "view" | "control"
    expires_at_ms: Option<i64>,
}

#[derive(Deserialize)]
struct PairRequestBody {
    #[serde(default = "default_pair_label")]
    label: String,
    #[serde(default)]
    ttl_mins: Option<u64>,
}

fn default_pair_label() -> String {
    "Companion device".to_owned()
}

#[derive(Deserialize)]
struct ShareUpdateBody {
    pane_id: String,
    mode: String, // "off" | "view" | "control"
    #[serde(default)]
    ttl_mins: Option<u64>,
}

fn remote_state_path(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = data_dir.join("control");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("remote.json"))
}

fn load_remote_state(data_dir: &Path) -> RemoteState {
    let Ok(path) = remote_state_path(data_dir) else {
        return RemoteState::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return RemoteState::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_remote_state(data_dir: &Path, state: &RemoteState) -> Result<(), String> {
    let path = remote_state_path(data_dir)?;
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    fs::write(path, bytes).map_err(|e| e.to_string())
}

fn detect_host_addresses() -> Vec<Value> {
    let mut addrs = Vec::new();
    if let Ok(out) = Command::new("hostname").arg("-I").output() {
        if out.status.success() {
            for ip in String::from_utf8_lossy(&out.stdout).split_whitespace() {
                if ip.contains(':') {
                    continue;
                }
                let kind = if ip.starts_with("100.") {
                    "tailscale"
                } else {
                    "lan"
                };
                addrs.push(json!({ "kind": kind, "ip": ip }));
            }
        }
    }
    if addrs.is_empty() {
        addrs.push(json!({ "kind": "loopback", "ip": "127.0.0.1" }));
    }
    addrs
}

fn generate_six_char_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let seed = (now_ms() as u64).wrapping_mul(6364136223846793005) ^ next_id();
    let mut x = seed;
    let mut out = String::with_capacity(6);
    for _ in 0..6 {
        x = x.wrapping_mul(2862933555777941757).wrapping_add(3037000493);
        let idx = ((x >> 32) as usize) % ALPHABET.len();
        out.push(ALPHABET[idx] as char);
    }
    out
}

async fn remote_status() -> Response {
    let now = now_ms();
    let state = board_route::data_dir()
        .ok()
        .and_then(|d| with_mx_lock(|| Ok(load_remote_state(&d))).ok())
        .unwrap_or_default();
    let active_pairings: Vec<PairingRecord> = state
        .pairings
        .into_iter()
        .filter(|p| !p.revoked && p.expires_at_ms > now)
        .collect();
    let pane_shares: Vec<PaneShare> = state.pane_shares.into_values().collect();
    (
        StatusCode::OK,
        Json(json!({
            "addresses": detect_host_addresses(),
            "pairings": active_pairings,
            "pane_shares": pane_shares,
        })),
    )
        .into_response()
}

async fn create_pairing_code(Json(body): Json<PairRequestBody>) -> Response {
    let Ok(data_dir) = board_route::data_dir() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "data dir unavailable");
    };
    let ttl_mins = body.ttl_mins.unwrap_or(15).clamp(1, 480);
    let now = now_ms();
    let record = PairingRecord {
        code: generate_six_char_code(),
        label: body.label.trim().to_owned(),
        created_at_ms: now,
        expires_at_ms: now + (ttl_mins as i64) * 60_000,
        revoked: false,
    };
    match with_mx_lock(|| {
        let mut state = load_remote_state(&data_dir);
        state.pairings.push(record.clone());
        save_remote_state(&data_dir, &state)
    }) {
        Ok(()) => (StatusCode::CREATED, Json(json!({ "pairing": record }))).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn revoke_pairing_code(UrlPath(code): UrlPath<String>) -> Response {
    let Ok(data_dir) = board_route::data_dir() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "data dir unavailable");
    };
    match with_mx_lock(|| {
        let mut state = load_remote_state(&data_dir);
        let mut found = false;
        for p in &mut state.pairings {
            if p.code.eq_ignore_ascii_case(&code) {
                p.revoked = true;
                found = true;
            }
        }
        if !found {
            return Err("pairing code not found".to_owned());
        }
        save_remote_state(&data_dir, &state)
    }) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => err(StatusCode::NOT_FOUND, e),
    }
}

async fn update_pane_share(Json(body): Json<ShareUpdateBody>) -> Response {
    let mode = match body.mode.trim().to_ascii_lowercase().as_str() {
        "off" => "off",
        "view" => "view",
        "control" => "control",
        other => {
            return err(
                StatusCode::BAD_REQUEST,
                format!("invalid share mode: {other}"),
            )
        }
    };
    let Ok(data_dir) = board_route::data_dir() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "data dir unavailable");
    };
    let expires_at_ms = if mode == "off" {
        None
    } else {
        Some(now_ms() + (body.ttl_mins.unwrap_or(60).clamp(5, 480) as i64) * 60_000)
    };
    let share = PaneShare {
        pane_id: body.pane_id.trim().to_owned(),
        mode: mode.to_owned(),
        expires_at_ms,
    };
    match with_mx_lock(|| {
        let mut state = load_remote_state(&data_dir);
        if mode == "off" {
            state.pane_shares.remove(&share.pane_id);
        } else {
            state
                .pane_shares
                .insert(share.pane_id.clone(), share.clone());
        }
        save_remote_state(&data_dir, &state)
    }) {
        Ok(()) => (StatusCode::OK, Json(json!({ "share": share }))).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

// ============================================================================
// Shared Helpers
// ============================================================================

fn with_mx_lock<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    f()
}

fn next_id() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn safe_id(raw: &str, fallback: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    if clean.is_empty() {
        fallback.to_owned()
    } else {
        clean
    }
}

fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}
