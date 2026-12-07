//! Visual Git Rail backend (`GET /v1/code/git/graph`, branches, worktrees, rebase, squash, PR status).
//! Uses real `git` CLI and `gh` CLI (when installed with a remote) — zero new crate dependencies.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::workspace_code;

pub fn router() -> Router {
    Router::new()
        .route("/v1/code/git/graph", get(get_git_graph))
        .route("/v1/code/git/branch", post(post_git_branch))
        .route("/v1/code/git/worktree", post(post_git_worktree))
        .route("/v1/code/git/rebase", post(post_git_rebase))
        .route("/v1/code/git/squash", post(post_git_squash))
}

fn default_project() -> String {
    "jarvis".to_owned()
}

fn err_resp(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "ok": false, "error": msg.into() }))).into_response()
}

#[derive(Deserialize)]
struct GraphQuery {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct CommitRef {
    name: String,
    kind: String, // "head" | "branch" | "remote" | "tag"
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct GraphEdge {
    from_lane: usize,
    to_lane: usize,
    to_row: usize,
    color_idx: usize,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct RawCommit {
    hash: String,
    short_hash: String,
    parents: Vec<String>,
    refs: Vec<CommitRef>,
    author: String,
    ts_sec: i64,
    subject: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct GraphCommit {
    row: usize,
    hash: String,
    short_hash: String,
    parents: Vec<String>,
    refs: Vec<CommitRef>,
    author: String,
    ts_sec: i64,
    subject: String,
    lane: usize,
    color_idx: usize,
    edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct BranchInfo {
    name: String,
    current: bool,
    upstream: Option<String>,
    compare_base: Option<String>,
    ahead: usize,
    behind: usize,
    sha: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct WorktreeInfo {
    path: String,
    branch: String,
    head: String,
    is_main: bool,
    prunable: bool,
    ahead: usize,
    behind: usize,
}

fn git_out(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run git: {e}"))
}

fn current_branch(root: &Path) -> String {
    git_out(root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_else(|| "HEAD".to_owned())
}

fn validate_ref_name(root: &Path, name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains('\0') {
        return Err("invalid branch or ref name".to_owned());
    }
    let out = git_out(root, &["check-ref-format", "--branch", trimmed])?;
    if !out.status.success() {
        return Err(format!("invalid git branch name: {trimmed}"));
    }
    Ok(trimmed.to_owned())
}

fn validate_revision(root: &Path, rev: &str) -> Result<String, String> {
    let trimmed = rev.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains('\0') {
        return Err("invalid revision".to_owned());
    }
    let out = git_out(root, &["rev-parse", "--verify", "--quiet", trimmed])?;
    if !out.status.success() {
        return Err(format!("unknown git revision: {trimmed}"));
    }
    Ok(trimmed.to_owned())
}

fn parse_decorate_refs(raw: &str) -> Vec<CommitRef> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for part in trimmed.split(',') {
        let item = part.trim();
        if item.is_empty() {
            continue;
        }
        if let Some(rest) = item.strip_prefix("HEAD -> ") {
            out.push(CommitRef {
                name: rest.trim().to_owned(),
                kind: "head".to_owned(),
            });
        } else if item == "HEAD" {
            out.push(CommitRef {
                name: "HEAD".to_owned(),
                kind: "head".to_owned(),
            });
        } else if let Some(tag) = item.strip_prefix("tag: ") {
            out.push(CommitRef {
                name: tag.trim().to_owned(),
                kind: "tag".to_owned(),
            });
        } else if item.contains('/') && !item.starts_with("refs/") {
            let kind = if item.starts_with("origin/") || item.starts_with("upstream/") {
                "remote"
            } else {
                "branch"
            };
            out.push(CommitRef {
                name: item.to_owned(),
                kind: kind.to_owned(),
            });
        } else {
            out.push(CommitRef {
                name: item.to_owned(),
                kind: "branch".to_owned(),
            });
        }
    }
    out
}

fn parse_git_log_lines(raw: &str) -> Vec<RawCommit> {
    let mut commits = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\x1f').collect();
        if parts.len() < 7 {
            continue;
        }
        let parents = parts[2]
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        commits.push(RawCommit {
            hash: parts[0].trim().to_owned(),
            short_hash: parts[1].trim().to_owned(),
            parents,
            refs: parse_decorate_refs(parts[3]),
            author: parts[4].trim().to_owned(),
            ts_sec: parts[5].trim().parse().unwrap_or(0),
            subject: parts[6].trim().to_owned(),
        });
    }
    commits
}

pub(crate) fn compute_graph_layout(raw: Vec<RawCommit>) -> (Vec<GraphCommit>, usize) {
    let row_by_hash: HashMap<String, usize> = raw
        .iter()
        .enumerate()
        .map(|(i, c)| (c.hash.clone(), i))
        .collect();

    let mut active_lanes: Vec<Option<String>> = Vec::new();
    let mut assigned_lanes = vec![0usize; raw.len()];
    let mut max_lane = 0usize;

    for (row, commit) in raw.iter().enumerate() {
        let lane = if let Some(idx) = active_lanes
            .iter()
            .position(|slot| slot.as_deref() == Some(commit.hash.as_str()))
        {
            idx
        } else if let Some(free) = active_lanes.iter().position(|slot| slot.is_none()) {
            free
        } else {
            active_lanes.push(None);
            active_lanes.len() - 1
        };

        assigned_lanes[row] = lane;
        max_lane = max_lane.max(lane);

        for (idx, slot) in active_lanes.iter_mut().enumerate() {
            if idx != lane && slot.as_deref() == Some(commit.hash.as_str()) {
                *slot = None;
            }
        }
        active_lanes[lane] = None;

        if let Some(first_parent) = commit.parents.first() {
            if !active_lanes
                .iter()
                .any(|slot| slot.as_deref() == Some(first_parent.as_str()))
            {
                active_lanes[lane] = Some(first_parent.clone());
            }
        }
        for extra_parent in commit.parents.iter().skip(1) {
            if !active_lanes
                .iter()
                .any(|slot| slot.as_deref() == Some(extra_parent.as_str()))
            {
                if let Some(free) = active_lanes.iter().position(|slot| slot.is_none()) {
                    active_lanes[free] = Some(extra_parent.clone());
                    max_lane = max_lane.max(free);
                } else {
                    active_lanes.push(Some(extra_parent.clone()));
                    max_lane = max_lane.max(active_lanes.len() - 1);
                }
            }
        }

        while active_lanes.last().is_some_and(|s| s.is_none()) {
            active_lanes.pop();
        }
    }

    let mut out = Vec::with_capacity(raw.len());
    for (row, commit) in raw.into_iter().enumerate() {
        let lane = assigned_lanes[row];
        let color_idx = lane % 6;
        let mut edges = Vec::new();
        for p in &commit.parents {
            if let Some(&to_row) = row_by_hash.get(p) {
                if to_row > row {
                    edges.push(GraphEdge {
                        from_lane: lane,
                        to_lane: assigned_lanes[to_row],
                        to_row,
                        color_idx,
                    });
                }
            }
        }
        out.push(GraphCommit {
            row,
            hash: commit.hash,
            short_hash: commit.short_hash,
            parents: commit.parents,
            refs: commit.refs,
            author: commit.author,
            ts_sec: commit.ts_sec,
            subject: commit.subject,
            lane,
            color_idx,
            edges,
        });
    }

    let lane_count = if out.is_empty() { 0 } else { max_lane + 1 };
    (out, lane_count)
}

pub(crate) fn parse_branch_track(track: &str) -> (usize, usize) {
    let mut ahead = 0usize;
    let mut behind = 0usize;
    let clean = track.trim().trim_start_matches('[').trim_end_matches(']');
    for part in clean.split(',') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("ahead ") {
            ahead = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = p.strip_prefix("behind ") {
            behind = rest.trim().parse().unwrap_or(0);
        }
    }
    (ahead, behind)
}

fn rev_list_counts(root: &Path, base: &str, branch: &str) -> (usize, usize) {
    let range = format!("{base}...{branch}");
    let Ok(out) = git_out(root, &["rev-list", "--left-right", "--count", &range]) else {
        return (0, 0);
    };
    if !out.status.success() {
        return (0, 0);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text.split_whitespace();
    let behind = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let ahead = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (ahead, behind)
}

fn list_branches(root: &Path) -> Vec<BranchInfo> {
    let Ok(out) = git_out(
        root,
        &[
            "for-each-ref",
            "--format=%(HEAD)%1f%(refname:short)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(objectname:short)",
            "refs/heads",
        ],
    ) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut names = HashSet::new();
    let mut rows = Vec::new();
    for line in raw.lines() {
        let parts: Vec<&str> = line.split('\x1f').collect();
        if parts.len() < 5 {
            continue;
        }
        let name = parts[1].trim().to_owned();
        names.insert(name.clone());
        let upstream_raw = parts[2].trim();
        let (ahead, behind) = parse_branch_track(parts[3]);
        rows.push(BranchInfo {
            name,
            current: parts[0].trim() == "*",
            upstream: (!upstream_raw.is_empty()).then(|| upstream_raw.to_owned()),
            compare_base: None,
            ahead,
            behind,
            sha: parts[4].trim().to_owned(),
        });
    }

    let default_base = if names.contains("main") {
        Some("main".to_owned())
    } else if names.contains("master") {
        Some("master".to_owned())
    } else {
        None
    };

    if let Some(base) = default_base {
        for row in &mut rows {
            if row.upstream.is_none() && row.name != base {
                let (ahead, behind) = rev_list_counts(root, &base, &row.name);
                row.compare_base = Some(base.clone());
                row.ahead = ahead;
                row.behind = behind;
            }
        }
    }

    rows.sort_by(|a, b| b.current.cmp(&a.current).then_with(|| a.name.cmp(&b.name)));
    rows
}

pub(crate) fn parse_worktree_porcelain(
    raw: &str,
    main_root: &Path,
    branch_counts: &BTreeMap<String, (usize, usize)>,
) -> Vec<WorktreeInfo> {
    let canonical_main = fs::canonicalize(main_root).unwrap_or_else(|_| main_root.to_path_buf());
    let mut out = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut cur_head = String::new();
    let mut cur_branch = String::new();
    let mut cur_prunable = false;

    for line in raw.lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            if let Some(path_str) = cur_path.take() {
                let pb = PathBuf::from(&path_str);
                let canon = fs::canonicalize(&pb).unwrap_or(pb);
                let is_main = canon == canonical_main;
                let branch = if cur_branch.is_empty() {
                    "(detached)".to_owned()
                } else {
                    cur_branch.clone()
                };
                let (ahead, behind) = branch_counts.get(&branch).copied().unwrap_or((0, 0));
                out.push(WorktreeInfo {
                    path: canon.display().to_string(),
                    branch,
                    head: cur_head.chars().take(8).collect(),
                    is_main,
                    prunable: cur_prunable,
                    ahead,
                    behind,
                });
            }
            cur_head.clear();
            cur_branch.clear();
            cur_prunable = false;
            continue;
        }
        if let Some(p) = line.strip_prefix("worktree ") {
            cur_path = Some(p.trim().to_owned());
        } else if let Some(h) = line.strip_prefix("HEAD ") {
            cur_head = h.trim().to_owned();
        } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
            cur_branch = b.trim().to_owned();
        } else if line.starts_with("prunable") {
            cur_prunable = true;
        }
    }

    out
}

fn probe_pr_status(root: &Path) -> (bool, Option<Value>) {
    let remotes = git_out(root, &["remote"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    if remotes.is_empty() {
        return (false, None);
    }
    let out = Command::new("gh")
        .args([
            "pr",
            "view",
            "--json",
            "number,title,url,state,mergeStateStatus,statusCheckRollup",
        ])
        .current_dir(root)
        .output();
    match out {
        Ok(res) if res.status.success() => {
            let parsed = serde_json::from_slice::<Value>(&res.stdout).ok();
            (true, parsed)
        }
        Ok(_) => (true, None),
        Err(_) => (false, None),
    }
}

async fn get_git_graph(Query(query): Query<GraphQuery>) -> Response {
    let project = workspace_code::safe_project(&query.project);
    let root = match workspace_code::resolve_allowed_root_pub(&project, query.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let limit = query.limit.unwrap_or(40).clamp(5, 120);

    let res = tokio::task::spawn_blocking(move || {
        let main_root = workspace_code::primary_workspace_root();
        let max_count_arg = format!("--max-count={limit}");
        let log_out = git_out(
            &root,
            &[
                "log",
                "--all",
                "--topo-order",
                &max_count_arg,
                "--format=%H%x1f%h%x1f%P%x1f%D%x1f%an%x1f%at%x1f%s",
            ],
        );
        let raw_commits = match log_out {
            Ok(out) if out.status.success() => {
                parse_git_log_lines(&String::from_utf8_lossy(&out.stdout))
            }
            _ => Vec::new(),
        };
        let (commits, max_lanes) = compute_graph_layout(raw_commits);
        let branches = list_branches(&root);
        let branch_counts: BTreeMap<String, (usize, usize)> = branches
            .iter()
            .map(|b| (b.name.clone(), (b.ahead, b.behind)))
            .collect();
        let wt_raw = git_out(&main_root, &["worktree", "list", "--porcelain"])
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let worktrees = parse_worktree_porcelain(&wt_raw, &main_root, &branch_counts);
        let (gh_available, pr) = probe_pr_status(&root);
        let branch = current_branch(&root);

        json!({
            "root": root.display().to_string(),
            "branch": branch,
            "max_lanes": max_lanes,
            "commits": commits,
            "branches": branches,
            "worktrees": worktrees,
            "gh_available": gh_available,
            "pr": pr,
        })
    })
    .await;

    match res {
        Ok(body) => (StatusCode::OK, Json(body)).into_response(),
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

#[derive(Deserialize)]
struct BranchBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    action: String,
    name: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    force: bool,
}

async fn post_git_branch(Json(body): Json<BranchBody>) -> Response {
    let project = workspace_code::safe_project(&body.project);
    let root = match workspace_code::resolve_allowed_root_pub(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let res = tokio::task::spawn_blocking(move || exec_branch_action(&root, body)).await;
    match res {
        Ok(Ok(val)) => (StatusCode::OK, Json(val)).into_response(),
        Ok(Err((st, msg))) => err_resp(st, msg),
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

fn exec_branch_action(root: &Path, body: BranchBody) -> Result<Value, (StatusCode, String)> {
    let name = validate_ref_name(root, &body.name).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    match body.action.trim() {
        "create" => {
            let mut args = vec!["checkout", "-b", &name];
            let base;
            if let Some(ref raw_from) = body.from {
                if !raw_from.trim().is_empty() {
                    base = validate_revision(root, raw_from)
                        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
                    args.push(&base);
                }
            }
            let out = git_out(root, &args).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err((StatusCode::BAD_REQUEST, err));
            }
            Ok(json!({ "ok": true, "action": "create", "branch": name }))
        }
        "switch" => {
            let out = git_out(root, &["checkout", &name])
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err((StatusCode::CONFLICT, err));
            }
            Ok(json!({ "ok": true, "action": "switch", "branch": name }))
        }
        "delete" => {
            if name == current_branch(root) {
                return Err((
                    StatusCode::CONFLICT,
                    "cannot delete currently checked out branch".to_owned(),
                ));
            }
            let flag = if body.force { "-D" } else { "-d" };
            let out = git_out(root, &["branch", flag, &name])
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err((StatusCode::CONFLICT, err));
            }
            Ok(json!({ "ok": true, "action": "delete", "branch": name }))
        }
        other => Err((
            StatusCode::BAD_REQUEST,
            format!("unknown branch action: {other}"),
        )),
    }
}

#[derive(Deserialize)]
struct WorktreeActionBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    action: String,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    force: bool,
}

async fn post_git_worktree(Json(body): Json<WorktreeActionBody>) -> Response {
    let project = workspace_code::safe_project(&body.project);
    let _root = match workspace_code::resolve_allowed_root_pub(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let res = tokio::task::spawn_blocking(move || exec_worktree_action(&project, body)).await;
    match res {
        Ok(Ok(val)) => (StatusCode::OK, Json(val)).into_response(),
        Ok(Err((st, msg))) => err_resp(st, msg),
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

fn slugify_segment(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == '-' || ch == '_' || ch == '/' || ch == ' ') && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "wt".to_owned()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn exec_worktree_action(
    project: &str,
    body: WorktreeActionBody,
) -> Result<Value, (StatusCode, String)> {
    let main_root = workspace_code::primary_workspace_root();
    match body.action.trim() {
        "create" => {
            let raw_branch = body.branch.as_deref().unwrap_or("");
            let branch = validate_ref_name(&main_root, raw_branch)
                .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
            let slug = format!(
                "{}-{}",
                slugify_segment(&branch),
                workspace_code::next_seq_pub()
            );
            let wt_parent = main_root
                .parent()
                .unwrap_or(&main_root)
                .join(".jarvis-worktrees");
            fs::create_dir_all(&wt_parent).map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to prepare worktree folder: {e}"),
                )
            })?;
            let wt_dir = wt_parent.join(&slug);
            let wt_str = wt_dir.display().to_string();
            let exists_ref = git_out(
                &main_root,
                &[
                    "show-ref",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{branch}"),
                ],
            )
            .is_ok_and(|o| o.status.success());

            let out = if exists_ref {
                git_out(&main_root, &["worktree", "add", &wt_str, &branch])
            } else {
                git_out(
                    &main_root,
                    &["worktree", "add", "-b", &branch, &wt_str, "HEAD"],
                )
            }
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err((StatusCode::BAD_REQUEST, err));
            }
            let canonical = fs::canonicalize(&wt_dir).unwrap_or(wt_dir);
            Ok(json!({
                "ok": true,
                "action": "create",
                "branch": branch,
                "path": canonical.display().to_string(),
            }))
        }
        "prune" => {
            let out = git_out(&main_root, &["worktree", "prune", "-v"])
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err((StatusCode::INTERNAL_SERVER_ERROR, err));
            }
            let detail = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
            .trim()
            .to_owned();
            Ok(json!({ "ok": true, "action": "prune", "detail": detail }))
        }
        "remove" => {
            let raw_path = body.path.as_deref().map(str::trim).unwrap_or("");
            if raw_path.is_empty() {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "worktree path is required".to_owned(),
                ));
            }
            let target = match workspace_code::resolve_allowed_root_pub(project, Some(raw_path)) {
                Ok(p) => p,
                Err(_) => {
                    // Also allow pruning missing registered paths listed in `worktree list --porcelain`
                    PathBuf::from(raw_path)
                }
            };
            let canonical_main = fs::canonicalize(&main_root).unwrap_or_else(|_| main_root.clone());
            if target == canonical_main || target == main_root {
                return Err((
                    StatusCode::CONFLICT,
                    "cannot remove the primary workspace worktree".to_owned(),
                ));
            }
            let target_str = target.display().to_string();
            let args: Vec<&str> = if body.force {
                vec!["worktree", "remove", "--force", &target_str]
            } else {
                vec!["worktree", "remove", &target_str]
            };
            let out =
                git_out(&main_root, &args).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err((StatusCode::CONFLICT, err));
            }
            Ok(json!({ "ok": true, "action": "remove", "path": target_str }))
        }
        other => Err((
            StatusCode::BAD_REQUEST,
            format!("unknown worktree action: {other}"),
        )),
    }
}

#[derive(Deserialize)]
struct RebaseBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    onto: String,
}

async fn post_git_rebase(Json(body): Json<RebaseBody>) -> Response {
    let project = workspace_code::safe_project(&body.project);
    let root = match workspace_code::resolve_allowed_root_pub(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let onto_raw = body.onto;
    let res = tokio::task::spawn_blocking(move || exec_rebase(&root, &onto_raw)).await;
    match res {
        Ok(Ok(val)) => (StatusCode::OK, Json(val)).into_response(),
        Ok(Err((st, payload))) => (st, Json(payload)).into_response(),
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

fn exec_rebase(root: &Path, onto_raw: &str) -> Result<Value, (StatusCode, Value)> {
    let onto = validate_revision(root, onto_raw).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            json!({ "ok": false, "aborted": false, "error": e }),
        )
    })?;
    let out = git_out(root, &["rebase", &onto]).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "ok": false, "aborted": false, "error": e }),
        )
    })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let _ = git_out(root, &["rebase", "--abort"]);
        let msg = if stderr.is_empty() { stdout } else { stderr };
        return Err((
            StatusCode::CONFLICT,
            json!({
                "ok": false,
                "aborted": true,
                "error": format!("rebase conflicted and was cleanly aborted: {msg}"),
            }),
        ));
    }
    let sha = git_out(root, &["rev-parse", "--short", "HEAD"])
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    Ok(json!({ "ok": true, "onto": onto, "sha": sha }))
}

#[derive(Deserialize)]
struct SquashBody {
    #[serde(default = "default_project")]
    project: String,
    #[serde(default)]
    root: Option<String>,
    count: usize,
    message: String,
}

async fn post_git_squash(Json(body): Json<SquashBody>) -> Response {
    let project = workspace_code::safe_project(&body.project);
    let root = match workspace_code::resolve_allowed_root_pub(&project, body.root.as_deref()) {
        Ok(path) => path,
        Err((status, msg)) => return err_resp(status, msg),
    };
    let count = body.count;
    let message = body.message;
    let res = tokio::task::spawn_blocking(move || exec_squash(&root, count, &message)).await;
    match res {
        Ok(Ok(val)) => (StatusCode::OK, Json(val)).into_response(),
        Ok(Err((st, msg))) => err_resp(st, msg),
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

fn exec_squash(root: &Path, count: usize, message: &str) -> Result<Value, (StatusCode, String)> {
    if !(2..=50).contains(&count) {
        return Err((
            StatusCode::BAD_REQUEST,
            "squash count must be between 2 and 50 commits".to_owned(),
        ));
    }
    let clean_msg = message.trim();
    if clean_msg.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "squash commit message cannot be empty".to_owned(),
        ));
    }
    let st_out = git_out(root, &["status", "--porcelain"])
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !st_out.status.success() || !String::from_utf8_lossy(&st_out.stdout).trim().is_empty() {
        return Err((
            StatusCode::CONFLICT,
            "working tree has uncommitted changes; commit or revert before squashing".to_owned(),
        ));
    }
    let target = format!("HEAD~{count}");
    validate_revision(root, &target).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            format!("cannot squash {count} commits: {target} does not exist"),
        )
    })?;
    let reset = git_out(root, &["reset", "--soft", &target])
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !reset.status.success() {
        let err = String::from_utf8_lossy(&reset.stderr).trim().to_owned();
        return Err((StatusCode::INTERNAL_SERVER_ERROR, err));
    }
    let commit = git_out(root, &["commit", "-m", clean_msg])
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !commit.status.success() {
        let err = String::from_utf8_lossy(&commit.stderr).trim().to_owned();
        return Err((StatusCode::INTERNAL_SERVER_ERROR, err));
    }
    let sha = git_out(root, &["rev-parse", "--short", "HEAD"])
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    Ok(json!({ "ok": true, "sha": sha, "count": count, "message": clean_msg }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn graph_layout_assigns_lanes_for_linear_branch_and_merge_commits() {
        // Merge m1 has parents c2 (main) and b1 (feature); b1's parent is c1; c2's parent is c1.
        let raw = vec![
            RawCommit {
                hash: "m1".into(),
                short_hash: "m1".into(),
                parents: vec!["c2".into(), "b1".into()],
                refs: vec![CommitRef {
                    name: "main".into(),
                    kind: "head".into(),
                }],
                author: "A".into(),
                ts_sec: 40,
                subject: "merge feat".into(),
            },
            RawCommit {
                hash: "b1".into(),
                short_hash: "b1".into(),
                parents: vec!["c1".into()],
                refs: vec![CommitRef {
                    name: "feat".into(),
                    kind: "branch".into(),
                }],
                author: "B".into(),
                ts_sec: 30,
                subject: "feat work".into(),
            },
            RawCommit {
                hash: "c2".into(),
                short_hash: "c2".into(),
                parents: vec!["c1".into()],
                refs: vec![],
                author: "A".into(),
                ts_sec: 20,
                subject: "main work".into(),
            },
            RawCommit {
                hash: "c1".into(),
                short_hash: "c1".into(),
                parents: vec![],
                refs: vec![],
                author: "A".into(),
                ts_sec: 10,
                subject: "init".into(),
            },
        ];

        let (commits, max_lanes) = compute_graph_layout(raw);
        assert_eq!(commits.len(), 4);
        assert!(max_lanes >= 2, "branch + merge must allocate >=2 lanes");
        assert_eq!(commits[0].edges.len(), 2);
        assert_eq!(commits[0].lane, 0);
        assert_ne!(commits[1].lane, commits[2].lane);
        assert_eq!(commits[0].edges[0].to_row, 2);
        assert_eq!(commits[0].edges[1].to_row, 1);
    }

    #[test]
    fn parse_branch_track_extracts_ahead_behind() {
        assert_eq!(parse_branch_track("[ahead 3, behind 2]"), (3, 2));
        assert_eq!(parse_branch_track("ahead 5"), (5, 0));
        assert_eq!(parse_branch_track("behind 4"), (0, 4));
        assert_eq!(parse_branch_track("gone"), (0, 0));
        assert_eq!(parse_branch_track(""), (0, 0));
    }

    #[test]
    fn parse_worktree_porcelain_handles_main_linked_and_prunable() {
        let base = std::env::temp_dir().join(format!(
            "jarvis-wt-parse-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let main_dir = base.join("repo");
        let linked_dir = base.join("wt-feat");
        fs::create_dir_all(&main_dir).unwrap();
        fs::create_dir_all(&linked_dir).unwrap();

        let porcelain = format!(
            "worktree {}\nHEAD 1111111111111111\nbranch refs/heads/main\n\n\
             worktree {}\nHEAD 2222222222222222\nbranch refs/heads/feat\n\n\
             worktree {}\nHEAD 3333333333333333\ndetached\nprunable gitdir file points to non-existent location\n",
            main_dir.display(),
            linked_dir.display(),
            base.join("gone-wt").display()
        );
        let mut counts = BTreeMap::new();
        counts.insert("feat".to_owned(), (2, 1));
        let parsed = parse_worktree_porcelain(&porcelain, &main_dir, &counts);
        assert_eq!(parsed.len(), 3);
        assert!(parsed[0].is_main);
        assert_eq!(parsed[0].branch, "main");
        assert!(!parsed[1].is_main);
        assert_eq!(parsed[1].branch, "feat");
        assert_eq!((parsed[1].ahead, parsed[1].behind), (2, 1));
        assert!(parsed[2].prunable);
        assert_eq!(parsed[2].branch, "(detached)");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn git_graph_branch_squash_rebase_and_worktree_ops_work_on_real_repo() {
        let base = std::env::temp_dir().join(format!(
            "jarvis-git-graph-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        fs::create_dir_all(&repo).unwrap();

        let run_git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.email", "git-rail@jarvis.local"]);
        run_git(&["config", "user.name", "Jarvis Rail"]);
        fs::write(repo.join("a.txt"), "v1\n").unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "initial commit"]);

        // Create branch `feat`, make 2 commits, verify squash 2 -> 1
        let res = exec_branch_action(
            &repo,
            BranchBody {
                project: "test".into(),
                root: None,
                action: "create".into(),
                name: "feat".into(),
                from: None,
                force: false,
            },
        )
        .unwrap();
        assert_eq!(res["branch"], "feat");
        fs::write(repo.join("b.txt"), "b1\n").unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "feat 1"]);
        fs::write(repo.join("c.txt"), "c1\n").unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "feat 2"]);

        let branches_before = list_branches(&repo);
        let feat_b = branches_before.iter().find(|b| b.name == "feat").unwrap();
        assert_eq!(feat_b.ahead, 2);

        let sq = exec_squash(&repo, 2, "squashed feat work").unwrap();
        assert_eq!(sq["count"], 2);
        let branches_after = list_branches(&repo);
        let feat_after = branches_after.iter().find(|b| b.name == "feat").unwrap();
        assert_eq!(feat_after.ahead, 1);

        // Advance main without conflict, then rebase feat onto main
        exec_branch_action(
            &repo,
            BranchBody {
                project: "test".into(),
                root: None,
                action: "switch".into(),
                name: "main".into(),
                from: None,
                force: false,
            },
        )
        .unwrap();
        fs::write(repo.join("main_only.txt"), "m1\n").unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "main commit"]);

        exec_branch_action(
            &repo,
            BranchBody {
                project: "test".into(),
                root: None,
                action: "switch".into(),
                name: "feat".into(),
                from: None,
                force: false,
            },
        )
        .unwrap();
        let rb = exec_rebase(&repo, "main").unwrap();
        assert_eq!(rb["ok"], true);
        let feat_rebased = list_branches(&repo)
            .into_iter()
            .find(|b| b.name == "feat")
            .unwrap();
        assert_eq!((feat_rebased.ahead, feat_rebased.behind), (1, 0));

        // Conflicting rebase cleanly aborts
        fs::write(repo.join("a.txt"), "feat conflict\n").unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "feat edit a"]);
        exec_branch_action(
            &repo,
            BranchBody {
                project: "test".into(),
                root: None,
                action: "switch".into(),
                name: "main".into(),
                from: None,
                force: false,
            },
        )
        .unwrap();
        fs::write(repo.join("a.txt"), "main conflict\n").unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "main edit a"]);
        exec_branch_action(
            &repo,
            BranchBody {
                project: "test".into(),
                root: None,
                action: "switch".into(),
                name: "feat".into(),
                from: None,
                force: false,
            },
        )
        .unwrap();
        let conflict = exec_rebase(&repo, "main").unwrap_err();
        assert_eq!(conflict.0, StatusCode::CONFLICT);
        assert_eq!(conflict.1["aborted"], true);

        let _ = fs::remove_dir_all(&base);
    }
}
