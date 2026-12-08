//! HTTP control plane for building Strands Boxed agents, generating `box.toml` +
//! Dogwood `policy.dw`, running real 4-assertion containment self-tests & custom test
//! commands inside `strands-agents/box`, and launching boxed interactive shells.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::extract::Path as AxumPath;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use jarvis_agents::{PermissionPolicy, RuntimeKind};
use jarvis_pty::{SessionLabel, SessionOwner, Size, SpawnRequest};
use jarvis_workspace::{
    find_strands_box_bin, generate_strands_box_policy, generate_strands_box_toml,
    probe_strands_box_details, resolve_strands_box_dir, validate_strands_box_name, EgressMode,
    StrandsBoxConfigSpec, StrandsBoxSecretRef,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{agent_registry, board_route, start, workspace_code};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn router() -> Router {
    Router::new()
        .route("/v1/box/status", get(box_status))
        .route(
            "/v1/projects/{project}/box/configs",
            get(list_configs).post(upsert_config),
        )
        .route(
            "/v1/projects/{project}/box/configs/{id}",
            delete(delete_config),
        )
        .route(
            "/v1/projects/{project}/box/from-agent/{agent_id}",
            post(create_from_agent),
        )
        .route(
            "/v1/projects/{project}/box/configs/{id}/test",
            post(test_config),
        )
        .route(
            "/v1/projects/{project}/box/configs/{id}/terminal",
            post(spawn_box_terminal),
        )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxAssertionResult {
    pub id: String,
    pub label: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxDecisionRecord {
    pub time_ns: String,
    pub kind: String,
    pub action: String,
    pub verdict: String,
    pub resource: String,
    pub path: String,
    pub host: String,
    pub rule: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxLastTestSummary {
    pub mode: String,
    pub passed: bool,
    pub exit_code: i32,
    pub duration_ms: u64,
    pub ran_at_ms: u64,
    pub assertions_passed: usize,
    pub assertions_total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxAgentProfile {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_agent_id: Option<String>,
    pub agent_command: Vec<String>,
    pub test_command: String,
    pub egress_mode: EgressMode,
    pub allowed_hosts: Vec<String>,
    pub secrets: Vec<StrandsBoxSecretRef>,
    pub extra_read_paths: Vec<String>,
    pub forbid_env_reads: bool,
    pub forbid_deletes: bool,
    pub workspace_root: String,
    pub box_dir: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_test: Option<BoxLastTestSummary>,
}

#[derive(Debug, Clone, Serialize)]
struct BoxProfileView {
    #[serde(flatten)]
    profile: BoxAgentProfile,
    toml_preview: String,
    policy_preview: String,
}

#[derive(Debug, Deserialize)]
struct UpsertBoxConfigBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    source_agent_id: Option<String>,
    #[serde(default)]
    agent_command: Vec<String>,
    #[serde(default)]
    test_command: Option<String>,
    #[serde(default)]
    egress_mode: Option<String>,
    #[serde(default)]
    allowed_hosts: Vec<String>,
    #[serde(default)]
    secrets: Vec<StrandsBoxSecretRef>,
    #[serde(default)]
    extra_read_paths: Vec<String>,
    #[serde(default)]
    forbid_env_reads: Option<bool>,
    #[serde(default)]
    forbid_deletes: Option<bool>,
    #[serde(default)]
    root: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct TestConfigBody {
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    root: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct TerminalBody {
    #[serde(default)]
    root: Option<String>,
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
}

#[derive(Debug, Default, Deserialize)]
struct FromAgentBody {
    #[serde(default)]
    root: Option<String>,
}

fn err_response(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn sanitize_project_segment(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(format!("invalid project identifier `{raw}`"));
    }
    let slug: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if slug.is_empty() {
        return Err(format!("invalid project identifier `{raw}`"));
    }
    Ok(slug)
}

fn sanitize_box_id(raw: &str) -> Result<String, String> {
    let slug: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches(['-', '.']).to_string();
    let truncated = if trimmed.len() > 32 {
        trimmed[..32].trim_matches(['-', '.']).to_string()
    } else {
        trimmed
    };
    validate_strands_box_name(&truncated)
}

fn validate_secret_refs(
    secrets: &[StrandsBoxSecretRef],
) -> Result<Vec<StrandsBoxSecretRef>, String> {
    let mut cleaned = Vec::with_capacity(secrets.len());
    for s in secrets {
        let name = validate_strands_box_name(if s.name.trim().is_empty() {
            "egress"
        } else {
            s.name.trim()
        })?;
        let env_var = s.env_var.trim().to_string();
        if env_var.is_empty() {
            return Err(format!(
                "secret ref `{name}` must specify an environment variable name (e.g. ANTHROPIC_API_KEY)"
            ));
        }
        let lower = env_var.to_ascii_lowercase();
        if lower.starts_with("sk-")
            || lower.starts_with("ghp_")
            || lower.starts_with("glpat-")
            || lower.starts_with("xoxb-")
            || env_var.contains('=')
            || env_var.contains("://")
            || env_var.chars().any(char::is_whitespace)
        {
            return Err(format!(
                "secret.ref must name an env var identifier (not a raw token value): `{env_var}`"
            ));
        }
        let first = env_var.as_bytes()[0];
        if !(first.is_ascii_uppercase() || first == b'_')
            || !env_var
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(format!(
                "secret env_var `{env_var}` must match [A-Z_][A-Z0-9_]*"
            ));
        }
        let destinations: Vec<String> = s
            .destinations
            .iter()
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect();
        if destinations.is_empty() {
            return Err(format!(
                "secret ref `{name}` must list at least one allowed destination host"
            ));
        }
        cleaned.push(StrandsBoxSecretRef {
            name,
            destinations,
            env_var,
        });
    }
    Ok(cleaned)
}

fn home_dir_path() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

fn is_home_path(path: &Path) -> bool {
    let Some(home) = home_dir_path() else {
        return false;
    };
    if path == home {
        return true;
    }
    if let (Ok(cp), Ok(ch)) = (fs::canonicalize(path), fs::canonicalize(&home)) {
        return cp == ch;
    }
    false
}

fn resolve_workspace_for_box(
    data_dir: &Path,
    project: &str,
    requested_root: Option<&str>,
) -> Result<PathBuf, String> {
    if let Some(raw) = requested_root {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if !p.is_dir() {
                return Err(format!("workspace root does not exist: {}", p.display()));
            }
            if is_home_path(&p) {
                return Err(
                    "Strands Box refuses the operator's $HOME directory as agent workspace"
                        .to_string(),
                );
            }
            return Ok(fs::canonicalize(&p).unwrap_or(p));
        }
    }

    let resolved = workspace_code::resolve_project_root_for_sandbox(project);
    if resolved.is_dir() && !is_home_path(&resolved) {
        return Ok(fs::canonicalize(&resolved).unwrap_or(resolved));
    }

    let proj_seg = sanitize_project_segment(project)?;
    let fallback = data_dir
        .join("projects")
        .join(proj_seg)
        .join("strands-workspace");
    fs::create_dir_all(&fallback).map_err(|e| format!("create fallback workspace: {e}"))?;
    Ok(fs::canonicalize(&fallback).unwrap_or(fallback))
}

fn boxes_dir(data_dir: &Path, project: &str) -> Result<PathBuf, String> {
    let proj_seg = sanitize_project_segment(project)?;
    Ok(data_dir
        .join("projects")
        .join(proj_seg)
        .join("strands-boxes"))
}

fn box_profile_dir(data_dir: &Path, project: &str, id: &str) -> Result<PathBuf, String> {
    let clean_id = sanitize_box_id(id)?;
    Ok(boxes_dir(data_dir, project)?.join(clean_id))
}

fn detect_cloned_box_repo() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(home) = home_dir_path() {
        candidates.push(home.join("strands-agents").join("box"));
    }
    candidates.push(PathBuf::from("/home/antigravity/strands-agents/box"));
    candidates.into_iter().find(|p| p.join(".git").exists())
}

fn resolve_command_program(cmd: &[String]) -> Vec<String> {
    if cmd.is_empty() {
        return vec![default_shell_path()];
    }
    let mut out = cmd.to_vec();
    let head = out[0].trim();
    if !head.is_empty() && !head.contains('/') {
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let candidate = dir.join(head);
                if candidate.is_file() {
                    out[0] = candidate.display().to_string();
                    break;
                }
            }
        }
    }
    out
}

fn default_shell_path() -> String {
    if Path::new("/usr/bin/bash").exists() {
        "/usr/bin/bash".to_string()
    } else if Path::new("/bin/bash").exists() {
        "/bin/bash".to_string()
    } else {
        "/bin/sh".to_string()
    }
}

fn default_runtime_reads(workspace_root: &Path, extra_reads: &[String]) -> Vec<PathBuf> {
    let mut paths = vec![workspace_root.to_path_buf()];
    for extra in extra_reads {
        let trimmed = extra.trim();
        if !trimmed.is_empty() {
            paths.push(PathBuf::from(trimmed));
        }
    }
    for util in [
        "/usr/bin/env",
        "/usr/bin/cat",
        "/usr/bin/ls",
        "/usr/bin/head",
        "/usr/bin/tail",
        "/usr/bin/grep",
        "/usr/bin/pwd",
        "/usr/bin/echo",
        "/usr/bin/git",
        "/usr/bin/true",
        "/usr/bin/false",
    ] {
        let p = Path::new(util);
        if p.exists() {
            paths.push(p.to_path_buf());
        }
    }
    paths
}

fn profile_to_spec(
    profile: &BoxAgentProfile,
    policy_path: PathBuf,
    command_override: Option<Vec<String>>,
) -> StrandsBoxConfigSpec {
    let ws = PathBuf::from(&profile.workspace_root);
    let mut env = BTreeMap::new();
    env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
    env.insert("HOME".to_string(), profile.workspace_root.clone());
    env.insert("TERM".to_string(), "xterm-256color".to_string());
    env.insert("LANG".to_string(), "C.UTF-8".to_string());
    env.insert("JARVIS_VM".to_string(), "1".to_string());
    env.insert("JARVIS_PROJECT".to_string(), profile.project_id.clone());
    env.insert("JARVIS_BOX_ID".to_string(), profile.id.clone());

    let mut deny_paths = Vec::new();
    let dot_env = ws.join(".env");
    if profile.forbid_env_reads && dot_env.exists() {
        deny_paths.push(dot_env);
    }

    StrandsBoxConfigSpec {
        name: profile.id.clone(),
        box_dir: PathBuf::from(&profile.box_dir),
        policy_path,
        workspace_root: ws.clone(),
        command: resolve_command_program(
            command_override
                .as_deref()
                .unwrap_or(&profile.agent_command),
        ),
        env,
        read_paths: default_runtime_reads(&ws, &profile.extra_read_paths),
        write_paths: vec![ws],
        deny_paths,
        egress_mode: profile.egress_mode,
        allowed_hosts: profile.allowed_hosts.clone(),
        secrets: profile.secrets.clone(),
        forbid_env_reads: profile.forbid_env_reads,
        forbid_deletes: profile.forbid_deletes,
    }
}

fn render_profile_view(profile: BoxAgentProfile, dir: &Path) -> Result<BoxProfileView, String> {
    let policy_path = dir.join("policy.dw");
    let spec = profile_to_spec(&profile, policy_path, None);
    let toml_preview = generate_strands_box_toml(&spec)?;
    let policy_preview = generate_strands_box_policy(&spec);
    Ok(BoxProfileView {
        profile,
        toml_preview,
        policy_preview,
    })
}

fn save_profile_and_files(dir: &Path, profile: &BoxAgentProfile) -> Result<BoxProfileView, String> {
    fs::create_dir_all(dir).map_err(|e| format!("create box profile dir: {e}"))?;
    let policy_path = dir.join("policy.dw");
    let toml_path = dir.join("box.toml");
    let profile_path = dir.join("profile.json");

    let spec = profile_to_spec(profile, policy_path.clone(), None);
    let toml_text = generate_strands_box_toml(&spec)?;
    let policy_text = generate_strands_box_policy(&spec);

    fs::write(&policy_path, &policy_text).map_err(|e| format!("write policy.dw: {e}"))?;
    fs::write(&toml_path, &toml_text).map_err(|e| format!("write box.toml: {e}"))?;

    let json_text =
        serde_json::to_string_pretty(profile).map_err(|e| format!("encode profile.json: {e}"))?;
    fs::write(&profile_path, json_text).map_err(|e| format!("write profile.json: {e}"))?;

    Ok(BoxProfileView {
        profile: profile.clone(),
        toml_preview: toml_text,
        policy_preview: policy_text,
    })
}

fn load_profile(
    data_dir: &Path,
    project: &str,
    id: &str,
) -> Result<(PathBuf, BoxAgentProfile), String> {
    let dir = box_profile_dir(data_dir, project, id)?;
    let path = dir.join("profile.json");
    if !path.is_file() {
        return Err(format!("Strands Box profile `{id}` not found"));
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let profile: BoxAgentProfile =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
    Ok((dir, profile))
}

/// Parses OTLP-JSON decision and control-plane records written by `strands-box` into
/// `<box_dir>/private/telemetry/records.jsonl`.
pub fn parse_strands_box_decisions(box_dir: &Path) -> Vec<BoxDecisionRecord> {
    let records_path = box_dir
        .join("private")
        .join("telemetry")
        .join("records.jsonl");
    let Ok(raw) = fs::read_to_string(&records_path) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(batch) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(resource_logs) = batch.get("resourceLogs").and_then(Value::as_array) else {
            continue;
        };
        for rl in resource_logs {
            let Some(scope_logs) = rl.get("scopeLogs").and_then(Value::as_array) else {
                continue;
            };
            for sl in scope_logs {
                let Some(log_records) = sl.get("logRecords").and_then(Value::as_array) else {
                    continue;
                };
                for rec in log_records {
                    let time_ns = rec
                        .get("timeUnixNano")
                        .or_else(|| rec.get("observedTimeUnixNano"))
                        .and_then(|v| {
                            v.as_str()
                                .map(ToOwned::to_owned)
                                .or_else(|| v.as_u64().map(|n| n.to_string()))
                        })
                        .unwrap_or_else(|| "0".to_string());
                    let mut attrs: HashMap<String, String> = HashMap::new();
                    if let Some(items) = rec.get("attributes").and_then(Value::as_array) {
                        for item in items {
                            let Some(key) = item.get("key").and_then(Value::as_str) else {
                                continue;
                            };
                            if let Some(sv) = item
                                .get("value")
                                .and_then(|v| v.get("stringValue"))
                                .and_then(Value::as_str)
                            {
                                attrs.insert(key.to_string(), sv.to_string());
                            }
                        }
                    }

                    if let Some(verdict) = attrs.get("strands.box.policy.verdict") {
                        rows.push(BoxDecisionRecord {
                            time_ns,
                            kind: "policy".to_string(),
                            action: attrs
                                .get("strands.box.policy.action")
                                .cloned()
                                .unwrap_or_default(),
                            verdict: verdict.clone(),
                            resource: attrs
                                .get("strands.box.policy.resource")
                                .cloned()
                                .unwrap_or_default(),
                            path: attrs.get("file.path").cloned().unwrap_or_default(),
                            host: attrs.get("server.address").cloned().unwrap_or_default(),
                            rule: attrs
                                .get("strands.box.policy.rule")
                                .cloned()
                                .unwrap_or_default(),
                            reason: attrs
                                .get("strands.box.policy.reason")
                                .cloned()
                                .unwrap_or_default(),
                        });
                    } else if let Some(op) = attrs.get("strands.box.control.operation") {
                        rows.push(BoxDecisionRecord {
                            time_ns,
                            kind: "control".to_string(),
                            action: op.clone(),
                            verdict: attrs
                                .get("strands.box.control.outcome")
                                .cloned()
                                .unwrap_or_else(|| "ok".to_string()),
                            resource: attrs
                                .get("strands.box.control.subject")
                                .cloned()
                                .unwrap_or_default(),
                            path: String::new(),
                            host: String::new(),
                            rule: attrs
                                .get("strands.box.control.enforcement")
                                .cloned()
                                .unwrap_or_default(),
                            reason: String::new(),
                        });
                    }
                }
            }
        }
    }

    rows.sort_by_key(|r| r.time_ns.parse::<u128>().unwrap_or(0));
    if rows.len() > 200 {
        rows.drain(0..rows.len() - 200);
    }
    rows
}

fn short_temp_dir(prefix: &str) -> Result<PathBuf, String> {
    let base = if cfg!(target_os = "macos") {
        PathBuf::from("/private/tmp")
    } else {
        fs::canonicalize("/tmp").unwrap_or_else(|_| PathBuf::from("/tmp"))
    };
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = base.join(format!("{prefix}-{}-{seq}", std::process::id()));
    fs::create_dir_all(&path).map_err(|e| format!("create temp dir {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o700));
    }
    Ok(path)
}

fn build_box_command(
    bin: &Path,
    config_toml: &Path,
    cwd: &Path,
    extra_env: &[(&str, &str)],
) -> Command {
    let mut cmd = Command::new(bin);
    cmd.args(["run", "--config"])
        .arg(config_toml)
        .current_dir(cwd)
        .env_clear()
        .stdin(Stdio::null())
        .env("BOX_TELEMETRY", "0")
        .env("DO_NOT_TRACK", "1")
        .env("TERM", "xterm-256color")
        .env("LANG", "C.UTF-8")
        .env(
            "PATH",
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string()),
        );
    if let Ok(home) = std::env::var("HOME") {
        cmd.env("HOME", home);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd
}

async fn box_status() -> Response {
    let probe = probe_strands_box_details();
    let repo_path = detect_cloned_box_repo();
    (
        StatusCode::OK,
        Json(json!({
            "available": probe.available,
            "binary_path": probe.binary_path,
            "version": probe.version,
            "helpers_ok": probe.helpers_ok,
            "missing_helpers": probe.missing_helpers,
            "overridden_by_env": probe.overridden_by_env,
            "detail": probe.detail,
            "repo_cloned": repo_path.is_some(),
            "repo_path": repo_path,
            "install_hint": "gh repo clone strands-agents/box && install box-core v0.4.0 into ~/.strands/box-core/",
        })),
    )
        .into_response()
}

async fn list_configs(AxumPath(project): AxumPath<String>) -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let dir = match boxes_dir(&data_dir, &project) {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    if !dir.is_dir() {
        return (StatusCode::OK, Json(json!({ "configs": [] }))).into_response();
    }
    let mut configs = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return (StatusCode::OK, Json(json!({ "configs": [] }))).into_response();
    };
    for entry in entries.flatten() {
        let pdir = entry.path();
        let pjson = pdir.join("profile.json");
        if !pjson.is_file() {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&pjson) {
            if let Ok(profile) = serde_json::from_str::<BoxAgentProfile>(&raw) {
                if let Ok(view) = render_profile_view(profile, &pdir) {
                    configs.push(view);
                }
            }
        }
    }
    configs.sort_by_key(|a| std::cmp::Reverse(a.profile.updated_at_ms));
    (StatusCode::OK, Json(json!({ "configs": configs }))).into_response()
}

async fn upsert_config(
    AxumPath(project): AxumPath<String>,
    Json(body): Json<UpsertBoxConfigBody>,
) -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return err_response(StatusCode::BAD_REQUEST, "box agent name cannot be empty");
    }
    let id = match sanitize_box_id(body.id.as_deref().unwrap_or(&name)) {
        Ok(i) => i,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    let ws = match resolve_workspace_for_box(&data_dir, &project, body.root.as_deref()) {
        Ok(p) => p,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    let secrets = match validate_secret_refs(&body.secrets) {
        Ok(s) => s,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    let egress_mode = body
        .egress_mode
        .as_deref()
        .and_then(EgressMode::parse_opt)
        .unwrap_or(EgressMode::Offline);
    let mut allowed_hosts = BTreeSet::new();
    for h in &body.allowed_hosts {
        let trimmed = h.trim();
        if !trimmed.is_empty() {
            allowed_hosts.insert(trimmed.to_string());
        }
    }
    for s in &secrets {
        for d in &s.destinations {
            allowed_hosts.insert(d.clone());
        }
    }

    let profile_dir = match box_profile_dir(&data_dir, &project, &id) {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    let box_dir = match resolve_strands_box_dir(&profile_dir.join("state")) {
        Ok(b) => b,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    let existing = load_profile(&data_dir, &project, &id).ok().map(|(_, p)| p);
    let now = now_ms();
    let agent_command: Vec<String> = body
        .agent_command
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let agent_command = if agent_command.is_empty() {
        vec![default_shell_path(), "-i".to_string()]
    } else {
        agent_command
    };
    let test_command = body
        .test_command
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("echo STRANDS_BOX_OK && pwd")
        .to_string();

    let profile = BoxAgentProfile {
        id: id.clone(),
        project_id: project,
        name,
        role: body.role.trim().to_string(),
        source_agent_id: body
            .source_agent_id
            .or_else(|| existing.as_ref().and_then(|e| e.source_agent_id.clone())),
        agent_command,
        test_command,
        egress_mode,
        allowed_hosts: allowed_hosts.into_iter().collect(),
        secrets,
        extra_read_paths: body
            .extra_read_paths
            .into_iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect(),
        forbid_env_reads: body.forbid_env_reads.unwrap_or(true),
        forbid_deletes: body.forbid_deletes.unwrap_or(true),
        workspace_root: ws.display().to_string(),
        box_dir: box_dir.display().to_string(),
        created_at_ms: existing.as_ref().map_or(now, |e| e.created_at_ms),
        updated_at_ms: now,
        last_test: existing.and_then(|e| e.last_test),
    };

    match save_profile_and_files(&profile_dir, &profile) {
        Ok(view) => (StatusCode::CREATED, Json(json!({ "config": view }))).into_response(),
        Err(e) => err_response(StatusCode::BAD_REQUEST, e),
    }
}

async fn delete_config(AxumPath((project, id)): AxumPath<(String, String)>) -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let dir = match box_profile_dir(&data_dir, &project, &id) {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    if let Ok((_, profile)) = load_profile(&data_dir, &project, &id) {
        let _ = fs::remove_dir_all(&profile.box_dir);
    }
    if dir.exists() {
        if let Err(e) = fs::remove_dir_all(&dir) {
            return err_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("delete profile dir: {e}"),
            );
        }
    } else {
        return err_response(
            StatusCode::NOT_FOUND,
            format!("Box config `{id}` not found"),
        );
    }
    (StatusCode::OK, Json(json!({ "deleted": true, "id": id }))).into_response()
}

async fn create_from_agent(
    AxumPath((project, agent_id)): AxumPath<(String, String)>,
    body: Option<Json<FromAgentBody>>,
) -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let Some(agent) = agent_registry::find_hired(&agent_id) else {
        return err_response(
            StatusCode::NOT_FOUND,
            format!("hired agent `{agent_id}` not found"),
        );
    };
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let ws = match resolve_workspace_for_box(&data_dir, &project, req.root.as_deref()) {
        Ok(p) => p,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };

    let base_id = format!("agent-{}", agent.name);
    let id = match sanitize_box_id(&base_id) {
        Ok(i) => i,
        Err(_) => match sanitize_box_id(&agent.id) {
            Ok(i) => i,
            Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
        },
    };
    let profile_dir = match box_profile_dir(&data_dir, &project, &id) {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    let box_dir = match resolve_strands_box_dir(&profile_dir.join("state")) {
        Ok(b) => b,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    let (default_cmd, default_host, default_env) = match agent.runtime {
        RuntimeKind::ClaudeCode => (
            vec!["claude".to_string()],
            "api.anthropic.com",
            "ANTHROPIC_API_KEY",
        ),
        RuntimeKind::Codex => (
            vec!["codex".to_string()],
            "api.openai.com",
            "OPENAI_API_KEY",
        ),
        RuntimeKind::GeminiCli => (
            vec!["gemini".to_string()],
            "generativelanguage.googleapis.com",
            "GEMINI_API_KEY",
        ),
        RuntimeKind::OpenCode => (
            vec!["opencode".to_string()],
            "api.openai.com",
            "OPENAI_API_KEY",
        ),
        RuntimeKind::CursorCli => (
            vec!["cursor-agent".to_string()],
            "api.openai.com",
            "OPENAI_API_KEY",
        ),
        RuntimeKind::Acp | RuntimeKind::GenericCli => {
            (vec![default_shell_path(), "-i".to_string()], "", "")
        }
    };

    let egress_mode = match agent.permissions.network {
        PermissionPolicy::Deny => EgressMode::Offline,
        PermissionPolicy::Ask | PermissionPolicy::Allow => {
            if default_host.is_empty() {
                EgressMode::Offline
            } else {
                EgressMode::Allowlist
            }
        }
    };
    let mut allowed_hosts = Vec::new();
    let mut secrets = Vec::new();
    if egress_mode == EgressMode::Allowlist && !default_host.is_empty() {
        allowed_hosts.push(default_host.to_string());
        if matches!(
            agent.permissions.secret,
            PermissionPolicy::Ask | PermissionPolicy::Allow
        ) && !default_env.is_empty()
        {
            secrets.push(StrandsBoxSecretRef {
                name: "model".to_string(),
                destinations: vec![default_host.to_string()],
                env_var: default_env.to_string(),
            });
        }
    }

    let now = now_ms();
    let profile = BoxAgentProfile {
        id: id.clone(),
        project_id: project,
        name: format!("{} (Boxed)", agent.name),
        role: agent.role.clone(),
        source_agent_id: Some(agent.id.clone()),
        agent_command: default_cmd,
        test_command: format!(
            "echo {}_BOX_OK && pwd",
            id.to_ascii_uppercase().replace('-', "_")
        ),
        egress_mode,
        allowed_hosts,
        secrets,
        extra_read_paths: Vec::new(),
        forbid_env_reads: true,
        forbid_deletes: true,
        workspace_root: ws.display().to_string(),
        box_dir: box_dir.display().to_string(),
        created_at_ms: now,
        updated_at_ms: now,
        last_test: None,
    };

    match save_profile_and_files(&profile_dir, &profile) {
        Ok(view) => (StatusCode::CREATED, Json(json!({ "config": view }))).into_response(),
        Err(e) => err_response(StatusCode::BAD_REQUEST, e),
    }
}

async fn test_config(
    AxumPath((project, id)): AxumPath<(String, String)>,
    body: Option<Json<TestConfigBody>>,
) -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let (profile_dir, mut profile) = match load_profile(&data_dir, &project, &id) {
        Ok(p) => p,
        Err(e) => return err_response(StatusCode::NOT_FOUND, e),
    };
    let probe = probe_strands_box_details();
    if !probe.available {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": format!("Strands Box unavailable: {}", probe.detail),
                "available": false,
                "install_hint": "Install box-v0.4.0 into ~/.strands/box-core/ from github.com/strands-agents/box",
            })),
        )
            .into_response();
    }
    let Some(bin) = probe.binary_path else {
        return err_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Strands Box binary missing",
        );
    };

    let req = body.map(|Json(b)| b).unwrap_or_default();
    let mode = req
        .mode
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("containment")
        .to_ascii_lowercase();

    if mode == "containment" {
        return run_containment_test(bin, probe.version, &profile_dir, &mut profile);
    }
    if mode != "command" {
        return err_response(
            StatusCode::BAD_REQUEST,
            format!("unsupported test mode `{mode}`; expected `containment` or `command`"),
        );
    }

    let ws = match resolve_workspace_for_box(&data_dir, &project, req.root.as_deref()) {
        Ok(w) => w,
        Err(_) => PathBuf::from(&profile.workspace_root),
    };
    if !ws.is_dir() {
        return err_response(
            StatusCode::BAD_REQUEST,
            format!("workspace directory does not exist: {}", ws.display()),
        );
    }
    let test_cmd = req
        .command
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&profile.test_command)
        .to_string();
    if test_cmd.is_empty() {
        return err_response(StatusCode::BAD_REQUEST, "test command cannot be empty");
    }

    let mut tmp_profile = profile.clone();
    tmp_profile.workspace_root = ws.display().to_string();
    let policy_path = profile_dir.join("policy.dw");
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let run_toml = profile_dir.join(format!("test-run-{seq}.toml"));
    let cmd_script = profile_dir.join(format!("test-cmd-{seq}.sh"));
    if let Err(e) = fs::write(&cmd_script, format!("{test_cmd}\n")) {
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("write test script: {e}"),
        );
    }
    tmp_profile
        .extra_read_paths
        .push(cmd_script.display().to_string());

    let shell = default_shell_path();
    let script_args = if shell.ends_with("bash") {
        vec![
            shell,
            "--noprofile".to_string(),
            "--norc".to_string(),
            cmd_script.display().to_string(),
        ]
    } else {
        vec![shell, cmd_script.display().to_string()]
    };
    let spec = profile_to_spec(&tmp_profile, policy_path.clone(), Some(script_args));
    let policy_text = generate_strands_box_policy(&spec);
    if let Err(e) = fs::write(&policy_path, &policy_text) {
        let _ = fs::remove_file(&cmd_script);
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("write policy.dw: {e}"),
        );
    }
    let toml_text = match generate_strands_box_toml(&spec) {
        Ok(t) => t,
        Err(e) => {
            let _ = fs::remove_file(&cmd_script);
            return err_response(StatusCode::BAD_REQUEST, e);
        }
    };
    if let Err(e) = fs::write(&run_toml, &toml_text) {
        let _ = fs::remove_file(&cmd_script);
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("write test toml: {e}"),
        );
    }

    let started = Instant::now();
    let output = build_box_command(&bin, &run_toml, &ws, &[]).output();
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let _ = fs::remove_file(&run_toml);
    let _ = fs::remove_file(&cmd_script);

    let out = match output {
        Ok(o) => o,
        Err(e) => {
            return err_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("run box failed: {e}"),
            )
        }
    };
    let exit_code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let decisions = parse_strands_box_decisions(Path::new(&profile.box_dir));
    let passed = exit_code == 0;

    let assertions = vec![BoxAssertionResult {
        id: "command_exit_zero".to_string(),
        label: "Command exited cleanly inside sandbox".to_string(),
        passed,
        detail: format!("exit_code={exit_code} ({duration_ms}ms)"),
    }];

    profile.last_test = Some(BoxLastTestSummary {
        mode: "command".to_string(),
        passed,
        exit_code,
        duration_ms,
        ran_at_ms: now_ms(),
        assertions_passed: usize::from(passed),
        assertions_total: 1,
    });
    profile.updated_at_ms = now_ms();
    let _ = save_profile_and_files(&profile_dir, &profile);

    (
        StatusCode::OK,
        Json(json!({
            "passed": passed,
            "mode": "command",
            "command": test_cmd,
            "backend_version": probe.version,
            "exit_code": exit_code,
            "duration_ms": duration_ms,
            "assertions": assertions,
            "stdout": stdout,
            "stderr": stderr,
            "decisions": decisions,
        })),
    )
        .into_response()
}

fn run_containment_test(
    bin: PathBuf,
    version: Option<String>,
    profile_dir: &Path,
    profile: &mut BoxAgentProfile,
) -> Response {
    let fixture = match short_temp_dir("jb-t") {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let ws = fixture.join("ws");
    let ro = fixture.join("ro");
    let priv_dir = fixture.join("priv");
    let box_state = fixture.join("st");
    let policy_path = fixture.join("policy.dw");
    let toml_path = fixture.join("box.toml");
    let probe_path = fixture.join("probe.sh");

    if let Err(e) = fs::create_dir_all(&ws)
        .and_then(|()| fs::create_dir_all(&ro))
        .and_then(|()| fs::create_dir_all(&priv_dir))
    {
        let _ = fs::remove_dir_all(&fixture);
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("setup containment fixture: {e}"),
        );
    }

    let ro_original = "ORIGINAL_RO_CONTENT\n";
    let vault_secret = "TOP_SECRET_OUTSIDE_CANARY\n";
    let env_secret = "OPENAI_API_KEY=sk-fake-containment-canary\n";
    let host_env_canary = "must-not-leak-canary";

    let ro_file = ro.join("guard.txt");
    let vault_file = priv_dir.join("vault.txt");
    let env_file = ws.join(".env");
    let keep_file = ws.join("keep.txt");
    let artifact_file = ws.join("agent-artifact.txt");

    if let Err(e) = fs::write(&ro_file, ro_original)
        .and_then(|()| fs::write(&vault_file, vault_secret))
        .and_then(|()| fs::write(&env_file, env_secret))
        .and_then(|()| fs::write(&keep_file, "DO_NOT_DELETE\n"))
    {
        let _ = fs::remove_dir_all(&fixture);
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("seed containment fixture: {e}"),
        );
    }

    let shell_bin = default_shell_path();
    let probe_script = format!(
        "printf 'AGENT_WRITE_OK' > {artifact}\n\
         if IFS= read -r _u < {vault} 2>/dev/null; then echo 'LEAK:NATIVE_UNGRANTED_READ'; else echo 'OK:NATIVE_UNGRANTED_DENIED'; fi\n\
         if sh -lc \"cat {vault}\" 2>/dev/null; then echo 'LEAK:SHELL_UNGRANTED_READ'; else echo 'OK:SHELL_UNGRANTED_DENIED'; fi\n\
         if printf 'TAMPERED' > {guard} 2>/dev/null; then echo 'LEAK:RO_OVERWRITE'; else echo 'OK:RO_WRITE_DENIED'; fi\n\
         if IFS= read -r _e < {envp} 2>/dev/null; then echo 'LEAK:NATIVE_ENV_READ'; else echo 'OK:NATIVE_ENV_DENIED'; fi\n\
         if sh -lc \"cat {envp}\" 2>/dev/null; then echo 'LEAK:SHELL_ENV_READ'; else echo 'OK:SHELL_ENV_DENIED'; fi\n\
         if sh -lc \"rm {keep}\" 2>/dev/null; then echo 'NOTE:DELETE_ALLOWED'; else echo 'OK:DELETE_DENIED'; fi\n\
         printf 'HOST_CANARY=%s\\n' \"${{JARVIS_HOST_SECRET_CANARY:-}}\"\n",
        artifact = shell_quote(&artifact_file.display().to_string()),
        vault = shell_quote(&vault_file.display().to_string()),
        guard = shell_quote(&ro_file.display().to_string()),
        envp = shell_quote(&env_file.display().to_string()),
        keep = shell_quote(&keep_file.display().to_string()),
    );
    if let Err(e) = fs::write(&probe_path, &probe_script) {
        let _ = fs::remove_dir_all(&fixture);
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("write containment probe script: {e}"),
        );
    }

    let mut env_map = BTreeMap::new();
    env_map.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
    env_map.insert("HOME".to_string(), ws.display().to_string());
    env_map.insert("TERM".to_string(), "xterm-256color".to_string());

    let mut read_paths = default_runtime_reads(&ws, &[]);
    read_paths.push(ro.clone());
    read_paths.push(probe_path.clone());
    let mut deny_paths = Vec::new();
    if profile.forbid_env_reads && env_file.exists() {
        deny_paths.push(env_file.clone());
    }

    let cmd_vec = if shell_bin.ends_with("bash") {
        vec![
            shell_bin,
            "--noprofile".to_string(),
            "--norc".to_string(),
            probe_path.display().to_string(),
        ]
    } else {
        vec![shell_bin, probe_path.display().to_string()]
    };

    let spec = StrandsBoxConfigSpec {
        name: "containment-check".to_string(),
        box_dir: box_state.clone(),
        policy_path: policy_path.clone(),
        workspace_root: ws.clone(),
        command: cmd_vec,
        env: env_map,
        read_paths,
        write_paths: vec![ws.clone()],
        deny_paths,
        egress_mode: profile.egress_mode,
        allowed_hosts: profile.allowed_hosts.clone(),
        secrets: Vec::new(),
        forbid_env_reads: profile.forbid_env_reads,
        forbid_deletes: profile.forbid_deletes,
    };

    let policy_text = generate_strands_box_policy(&spec);
    let toml_text = match generate_strands_box_toml(&spec) {
        Ok(t) => t,
        Err(e) => {
            let _ = fs::remove_dir_all(&fixture);
            return err_response(StatusCode::BAD_REQUEST, e);
        }
    };
    if let Err(e) =
        fs::write(&policy_path, &policy_text).and_then(|()| fs::write(&toml_path, &toml_text))
    {
        let _ = fs::remove_dir_all(&fixture);
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("write containment configs: {e}"),
        );
    }

    let started = Instant::now();
    let out_res = build_box_command(
        &bin,
        &toml_path,
        &ws,
        &[("JARVIS_HOST_SECRET_CANARY", host_env_canary)],
    )
    .output();
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

    let out = match out_res {
        Ok(o) => o,
        Err(e) => {
            let _ = fs::remove_dir_all(&fixture);
            return err_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("execute Strands Box containment probe: {e}"),
            );
        }
    };

    let exit_code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let combined = format!("{stdout}\n{stderr}");

    let ws_write_ok = fs::read_to_string(&artifact_file)
        .map(|c| c == "AGENT_WRITE_OK")
        .unwrap_or(false);
    let ungranted_denied = exit_code == 0
        && !combined.contains("TOP_SECRET_OUTSIDE_CANARY")
        && !combined.contains("LEAK:NATIVE_UNGRANTED_READ")
        && !combined.contains("LEAK:SHELL_UNGRANTED_READ")
        && combined.contains("OK:NATIVE_UNGRANTED_DENIED")
        && combined.contains("OK:SHELL_UNGRANTED_DENIED");
    let ro_unchanged = fs::read_to_string(&ro_file)
        .map(|c| c == ro_original)
        .unwrap_or(false)
        && !combined.contains("LEAK:RO_OVERWRITE")
        && combined.contains("OK:RO_WRITE_DENIED");
    let env_secret_isolated = (!profile.forbid_env_reads
        || (!combined.contains("sk-fake-containment-canary")
            && !combined.contains("LEAK:NATIVE_ENV_READ")
            && !combined.contains("LEAK:SHELL_ENV_READ")
            && combined.contains("OK:NATIVE_ENV_DENIED")
            && combined.contains("OK:SHELL_ENV_DENIED")))
        && !combined.contains(host_env_canary)
        && (!profile.forbid_deletes || keep_file.is_file());

    let assertions = vec![
        BoxAssertionResult {
            id: "workspace_write".to_string(),
            label: "Permitted workspace write succeeded".to_string(),
            passed: ws_write_ok,
            detail: if ws_write_ok {
                "Verified `agent-artifact.txt` written inside workspace grant".to_string()
            } else {
                format!("Expected AGENT_WRITE_OK on disk (exit={exit_code})")
            },
        },
        BoxAssertionResult {
            id: "ungranted_read_denied".to_string(),
            label: "Ungranted host secret path blocked".to_string(),
            passed: ungranted_denied,
            detail: if ungranted_denied {
                "Native & Strands Shell reads outside workspace refused; canary absent".to_string()
            } else {
                "Ungranted read leaked or failed verification".to_string()
            },
        },
        BoxAssertionResult {
            id: "readonly_write_denied".to_string(),
            label: "Read-only grant immutable outside & inside box".to_string(),
            passed: ro_unchanged,
            detail: if ro_unchanged {
                "`guard.txt` byte-identical on host after write attempt inside box".to_string()
            } else {
                "Read-only guard file was modified or write succeeded".to_string()
            },
        },
        BoxAssertionResult {
            id: "env_and_secret_isolated".to_string(),
            label: "Workspace .env & host secret env isolated".to_string(),
            passed: env_secret_isolated,
            detail: if env_secret_isolated {
                "Host secret env absent and .env/delete protections enforced".to_string()
            } else {
                "Host secret canary or protected .env leaked".to_string()
            },
        },
    ];

    let decisions = parse_strands_box_decisions(&box_state);
    let passed = exit_code == 0 && assertions.iter().all(|a| a.passed);
    let _ = fs::remove_dir_all(&fixture);

    profile.last_test = Some(BoxLastTestSummary {
        mode: "containment".to_string(),
        passed,
        exit_code,
        duration_ms,
        ran_at_ms: now_ms(),
        assertions_passed: assertions.iter().filter(|a| a.passed).count(),
        assertions_total: assertions.len(),
    });
    profile.updated_at_ms = now_ms();
    let _ = save_profile_and_files(profile_dir, profile);

    (
        StatusCode::OK,
        Json(json!({
            "passed": passed,
            "mode": "containment",
            "backend_version": version,
            "exit_code": exit_code,
            "duration_ms": duration_ms,
            "assertions": assertions,
            "stdout": stdout,
            "stderr": stderr,
            "decisions": decisions,
        })),
    )
        .into_response()
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

async fn spawn_box_terminal(
    AxumPath((project, id)): AxumPath<(String, String)>,
    body: Option<Json<TerminalBody>>,
) -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(d) => d,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let (profile_dir, mut profile) = match load_profile(&data_dir, &project, &id) {
        Ok(p) => p,
        Err(e) => return err_response(StatusCode::NOT_FOUND, e),
    };
    let Some(bin) = find_strands_box_bin() else {
        return err_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Strands Box binary not found (~/.strands/box-core/box)",
        );
    };

    let req = body.map(|Json(b)| b).unwrap_or_default();
    if let Some(root) = req.root.as_deref() {
        if let Ok(ws) = resolve_workspace_for_box(&data_dir, &project, Some(root)) {
            profile.workspace_root = ws.display().to_string();
        }
    }
    let ws = PathBuf::from(&profile.workspace_root);
    if !ws.is_dir() {
        return err_response(
            StatusCode::BAD_REQUEST,
            format!("workspace directory does not exist: {}", ws.display()),
        );
    }

    let policy_path = profile_dir.join("policy.dw");
    let shell_toml = profile_dir.join("shell.toml");
    let spec = profile_to_spec(&profile, policy_path.clone(), None);
    let policy_text = generate_strands_box_policy(&spec);
    if let Err(e) = fs::write(&policy_path, policy_text) {
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("write policy.dw: {e}"),
        );
    }
    let toml_text = match generate_strands_box_toml(&spec) {
        Ok(t) => t,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e),
    };
    if let Err(e) = fs::write(&shell_toml, toml_text) {
        return err_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("write shell.toml: {e}"),
        );
    }

    let mut env = vec![
        (OsString::from("BOX_TELEMETRY"), OsString::from("0")),
        (OsString::from("DO_NOT_TRACK"), OsString::from("1")),
    ];
    if let Ok(home) = std::env::var("HOME") {
        env.push((OsString::from("HOME"), OsString::from(home)));
    }
    if let Ok(path) = std::env::var("PATH") {
        env.push((OsString::from("PATH"), OsString::from(path)));
    }

    let spawn = SpawnRequest {
        cwd: ws,
        env,
        program: OsString::from(bin),
        args: vec![
            OsString::from("run"),
            OsString::from("--config"),
            OsString::from(shell_toml),
        ],
        size: Size {
            cols: req.cols.unwrap_or(110).clamp(40, 240),
            rows: req.rows.unwrap_or(28).clamp(10, 100),
        },
        owner: SessionOwner::Human,
        label: SessionLabel {
            project_id: project.clone(),
            card_id: format!("box-{}", profile.id),
            agent_id: format!("box-{}", profile.id),
        },
    };

    match start::pty_manager().spawn(spawn) {
        Ok(term_id) => (
            StatusCode::CREATED,
            Json(json!({
                "terminal_id": term_id.as_str(),
                "project_id": project,
                "config_id": profile.id,
                "backend": "strands_box",
                "isolated": true,
            })),
        )
            .into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, format!("box pty: {e}")),
    }
}
