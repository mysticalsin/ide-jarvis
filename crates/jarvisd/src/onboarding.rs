//! First-run onboarding: real host detection and a persisted completion marker.
//!
//! - `GET /v1/onboarding/status` is cheap: the completion marker plus the number of
//!   configured LLM providers. The web shell polls it once per page load to decide
//!   whether to show the non-blocking "Set up Jarvis" card.
//! - `GET /v1/onboarding/detect` probes the host for real: configured providers,
//!   provider API-key env vars that are *present* (names only, never values), local
//!   Ollama reachability on `127.0.0.1:11434` (override with `JARVIS_OLLAMA_ADDR`)
//!   with a short timeout, coding CLIs found on `PATH`, git repositories directly
//!   under the workspace root (shallow, depth 1), and the Project VM runtime tiers
//!   from [`ProjectVmSupervisor::probe_backends`].
//! - `POST /v1/onboarding/complete` writes `{data_dir}/onboarding.json`. Skipping the
//!   wizard is also a completion (`"skipped": true`).
//!
//! Nothing here appends events or reads secrets.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_workspace::ProjectVmSupervisor;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{board_route, llm, workspace_code};

const MARKER_FILE: &str = "onboarding.json";
const DEFAULT_OLLAMA_ADDR: &str = "127.0.0.1:11434";
const OLLAMA_ADDR_ENV: &str = "JARVIS_OLLAMA_ADDR";
const OLLAMA_CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
const OLLAMA_IO_TIMEOUT: Duration = Duration::from_millis(700);
const OLLAMA_MAX_BYTES: usize = 256 * 1024;
const MAX_REPOS: usize = 50;
const MAX_FIELD_LEN: usize = 512;

/// CLIs the wizard looks for on `PATH`, in display order.
pub(crate) const CLI_NAMES: &[&str] = &[
    "claude", "codex", "gemini", "ollama", "git", "gh", "rg", "bwrap", "podman", "docker",
];

const SKIP_DIRS: &[&str] = &["node_modules", "target", "dist", "build", "vendor"];

pub fn router() -> Router {
    Router::new()
        .route("/v1/onboarding/status", get(status))
        .route("/v1/onboarding/detect", get(detect))
        .route("/v1/onboarding/complete", post(complete))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Marker {
    pub(crate) completed: bool,
    #[serde(default)]
    pub(crate) skipped: bool,
    #[serde(default)]
    pub(crate) completed_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) repo: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct CompleteBody {
    #[serde(default)]
    skipped: bool,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    repo: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct CliProbe {
    pub(crate) name: String,
    pub(crate) found: bool,
    pub(crate) path: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct RepoEntry {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) branch: Option<String>,
    pub(crate) worktree: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct OllamaProbe {
    pub(crate) address: String,
    pub(crate) reachable: bool,
    pub(crate) models: Vec<String>,
    pub(crate) detail: String,
}

fn err(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

pub(crate) fn load_marker(data_dir: &Path) -> Marker {
    match fs::read_to_string(data_dir.join(MARKER_FILE)) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => Marker::default(),
    }
}

pub(crate) fn save_marker(data_dir: &Path, marker: &Marker) -> Result<(), String> {
    fs::create_dir_all(data_dir)
        .map_err(|e| format!("cannot create {}: {e}", data_dir.display()))?;
    let path = data_dir.join(MARKER_FILE);
    let tmp = data_dir.join(format!("{MARKER_FILE}.{}.tmp", std::process::id()));
    let mut bytes = serde_json::to_vec_pretty(marker).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    file.write_all(&bytes)
        .map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    file.sync_all()
        .map_err(|e| format!("cannot sync {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
}

fn clean_field(value: Option<String>) -> Option<String> {
    value
        .map(|raw| raw.trim().chars().take(MAX_FIELD_LEN).collect::<String>())
        .filter(|s| !s.is_empty())
}

async fn status() -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(message) => return err(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    let marker = load_marker(&data_dir);
    let providers = llm::providers_snapshot().len();
    (
        StatusCode::OK,
        Json(json!({
            "completed": marker.completed,
            "skipped": marker.skipped,
            "completed_at_ms": marker.completed_at_ms,
            "providers_configured": providers,
        })),
    )
        .into_response()
}

async fn detect() -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(message) => return err(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    match tokio::task::spawn_blocking(move || detect_blocking(&data_dir)).await {
        Ok(body) => (StatusCode::OK, Json(body)).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn detect_blocking(data_dir: &Path) -> Value {
    let marker = load_marker(data_dir);
    let providers = llm::providers_snapshot();
    let ollama_addr = std::env::var(OLLAMA_ADDR_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_OLLAMA_ADDR.to_string());
    let ollama = probe_ollama(&ollama_addr);
    let ollama_configured = providers
        .iter()
        .any(|p| p.get("protocol").and_then(Value::as_str) == Some("ollama"));

    let mut llms: Vec<Value> = providers
        .iter()
        .map(|p| {
            json!({
                "kind": "provider",
                "id": p.get("id").cloned().unwrap_or(Value::Null),
                "name": p.get("name").cloned().unwrap_or(Value::Null),
                "protocol": p.get("protocol").cloned().unwrap_or(Value::Null),
                "family": p.get("family").cloned().unwrap_or(Value::Null),
                "default_model": p.get("default_model").cloned().unwrap_or(Value::Null),
                "is_default": p.get("is_default").cloned().unwrap_or(Value::Bool(false)),
                "configured": true,
                "available": true,
            })
        })
        .collect();
    llms.push(json!({
        "kind": "ollama",
        "id": "ollama-local",
        "name": "Ollama (local)",
        "address": ollama.address,
        "available": ollama.reachable,
        "configured": ollama_configured,
        "models": ollama.models,
        "detail": ollama.detail,
    }));
    for env_key in llm::preset_env_keys_present() {
        llms.push(env_key);
    }

    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let clis: Vec<CliProbe> = CLI_NAMES
        .iter()
        .map(|name| probe_cli(name, &path_var))
        .collect();

    let root = workspace_code::primary_workspace_root();
    let repos = scan_repos(&root, MAX_REPOS);

    let vm_tiers = ProjectVmSupervisor::probe_backends();
    let recommended_vm = vm_tiers
        .iter()
        .find(|p| p.recommended)
        .map(|p| p.id.clone());

    json!({
        "completed": marker.completed,
        "skipped": marker.skipped,
        "completed_at_ms": marker.completed_at_ms,
        "providers_configured": providers.len(),
        "llms": llms,
        "clis": clis,
        "workspace_root": root.display().to_string(),
        "repos": repos,
        "vm_tiers": vm_tiers,
        "recommended_vm": recommended_vm,
        "host_os": std::env::consts::OS,
        "host_arch": std::env::consts::ARCH,
    })
}

async fn complete(body: Option<Json<CompleteBody>>) -> Response {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(message) => return err(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    let marker = Marker {
        completed: true,
        skipped: req.skipped,
        completed_at_ms: now_ms(),
        project: clean_field(req.project),
        repo: clean_field(req.repo),
    };
    match save_marker(&data_dir, &marker) {
        Ok(()) => (StatusCode::OK, Json(json!(marker))).into_response(),
        Err(message) => err(StatusCode::INTERNAL_SERVER_ERROR, message),
    }
}

/// Look `name` up on `path_var` the way a shell would (first executable hit wins).
pub(crate) fn probe_cli(name: &str, path_var: &std::ffi::OsStr) -> CliProbe {
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return CliProbe {
                name: name.to_string(),
                found: true,
                path: Some(candidate.display().to_string()),
            };
        }
    }
    CliProbe {
        name: name.to_string(),
        found: false,
        path: None,
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file() || path.with_extension("exe").is_file()
}

/// The root itself (if it is a repo) plus git repos one level below it.
pub(crate) fn scan_repos(root: &Path, limit: usize) -> Vec<RepoEntry> {
    let mut out = Vec::new();
    if let Some(entry) = repo_entry(root) {
        out.push(entry);
    }
    let Ok(read) = fs::read_dir(root) else {
        return out;
    };
    let mut children: Vec<PathBuf> = read
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            !name.starts_with('.') && !SKIP_DIRS.contains(&name)
        })
        .collect();
    children.sort();
    for child in children {
        if out.len() >= limit {
            break;
        }
        if let Some(entry) = repo_entry(&child) {
            out.push(entry);
        }
    }
    out
}

fn repo_entry(dir: &Path) -> Option<RepoEntry> {
    let git = dir.join(".git");
    let meta = fs::metadata(&git).ok()?;
    let worktree = meta.is_file();
    let head_path = if worktree {
        // `.git` file: `gitdir: /path/to/main/.git/worktrees/<name>`
        let raw = fs::read_to_string(&git).ok()?;
        let gitdir = raw.trim().strip_prefix("gitdir:")?.trim().to_string();
        let gitdir = PathBuf::from(gitdir);
        let gitdir = if gitdir.is_absolute() {
            gitdir
        } else {
            dir.join(gitdir)
        };
        gitdir.join("HEAD")
    } else {
        git.join("HEAD")
    };
    let branch = fs::read_to_string(head_path).ok().and_then(|head| {
        head.trim()
            .strip_prefix("ref: refs/heads/")
            .map(str::to_string)
    });
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo")
        .to_string();
    Some(RepoEntry {
        name,
        path: dir.display().to_string(),
        branch,
        worktree,
    })
}

/// TCP-connect to Ollama with a short timeout, then read `/api/tags` for model names.
pub(crate) fn probe_ollama(address: &str) -> OllamaProbe {
    let unreachable = |detail: String| OllamaProbe {
        address: address.to_string(),
        reachable: false,
        models: Vec::new(),
        detail,
    };
    let addrs: Vec<SocketAddr> = match address.to_socket_addrs() {
        Ok(iter) => iter.collect(),
        Err(e) => return unreachable(format!("bad address: {e}")),
    };
    let Some(addr) = addrs.first() else {
        return unreachable("bad address".to_string());
    };
    let mut stream = match TcpStream::connect_timeout(addr, OLLAMA_CONNECT_TIMEOUT) {
        Ok(s) => s,
        Err(e) => return unreachable(format!("not reachable: {e}")),
    };
    let _ = stream.set_read_timeout(Some(OLLAMA_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(OLLAMA_IO_TIMEOUT));
    let request = format!(
        "GET /api/tags HTTP/1.1\r\nHost: {address}\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return OllamaProbe {
            address: address.to_string(),
            reachable: true,
            models: Vec::new(),
            detail: "port open; /api/tags write failed".to_string(),
        };
    }
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() >= OLLAMA_MAX_BYTES {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let models = parse_ollama_tags(&text);
    let ok_status = text.starts_with("HTTP/1.1 200") || text.starts_with("HTTP/1.0 200");
    OllamaProbe {
        address: address.to_string(),
        reachable: true,
        detail: if ok_status {
            format!("Ollama answered /api/tags with {} model(s)", models.len())
        } else {
            "port open; /api/tags did not return 200".to_string()
        },
        models,
    }
}

/// Decode an HTTP/1.1 `Transfer-Encoding: chunked` body; `None` on malformed framing.
fn dechunk(body: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = body;
    loop {
        let (size_line, after) = rest.split_once("\r\n")?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).ok()?;
        if size == 0 {
            return Some(out);
        }
        let chunk = after.get(..size)?;
        out.push_str(chunk);
        rest = after.get(size..)?.strip_prefix("\r\n")?;
    }
}

fn parse_ollama_tags(response: &str) -> Vec<String> {
    let Some((head, raw_body)) = response.split_once("\r\n\r\n") else {
        return Vec::new();
    };
    let chunked = head.lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        lower.starts_with("transfer-encoding:") && lower.contains("chunked")
    });
    let body = if chunked {
        match dechunk(raw_body) {
            Some(decoded) => decoded,
            None => return Vec::new(),
        }
    } else {
        raw_body.to_string()
    };
    let Ok(parsed) = serde_json::from_str::<Value>(body.trim()) else {
        return Vec::new();
    };
    parsed
        .get("models")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("name").and_then(Value::as_str))
                .take(100)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "jarvis-onboarding-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// P0-1: the completion marker persists in the data dir and reads back identically.
    #[test]
    fn completion_marker_persists_in_the_data_dir() {
        let dir = temp_dir("marker");
        assert_eq!(load_marker(&dir), Marker::default());
        let marker = Marker {
            completed: true,
            skipped: true,
            completed_at_ms: 42,
            project: Some("jarvis".into()),
            repo: None,
        };
        save_marker(&dir, &marker).unwrap();
        assert!(dir.join(MARKER_FILE).is_file());
        assert_eq!(load_marker(&dir), marker);
        let _ = fs::remove_dir_all(&dir);
    }

    /// P0-1: CLI detection is a real PATH lookup that requires the executable bit.
    #[cfg(unix)]
    #[test]
    fn cli_detection_is_a_real_path_lookup() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("path");
        let exe = dir.join("claude");
        fs::write(&exe, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        let not_exe = dir.join("codex");
        fs::write(&not_exe, "plain file").unwrap();
        fs::set_permissions(&not_exe, fs::Permissions::from_mode(0o644)).unwrap();
        let path_var = std::env::join_paths([dir.clone()]).unwrap();

        let claude = probe_cli("claude", &path_var);
        assert!(claude.found);
        assert_eq!(
            claude.path.as_deref(),
            Some(exe.display().to_string().as_str())
        );
        assert!(
            !probe_cli("codex", &path_var).found,
            "non-executable is not a hit"
        );
        assert!(!probe_cli("gemini", &path_var).found);
        let _ = fs::remove_dir_all(&dir);
    }

    /// P0-1: repo scan finds the root and depth-1 git repos, reads the branch, skips noise.
    #[test]
    fn repo_scan_is_shallow_and_reads_branches() {
        let root = temp_dir("repos");
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        for name in ["alpha", "beta"] {
            fs::create_dir_all(root.join(name).join(".git")).unwrap();
            fs::write(
                root.join(name).join(".git/HEAD"),
                format!("ref: refs/heads/{name}-branch\n"),
            )
            .unwrap();
        }
        fs::create_dir_all(root.join("node_modules/pkg/.git")).unwrap();
        fs::create_dir_all(root.join("plain")).unwrap();
        fs::create_dir_all(root.join("deep/nested/.git")).unwrap();

        let repos = scan_repos(&root, 10);
        let names: Vec<&str> = repos.iter().map(|r| r.name.as_str()).collect();
        let root_name = root.file_name().unwrap().to_str().unwrap();
        assert_eq!(names, [root_name, "alpha", "beta"]);
        assert_eq!(repos[0].branch.as_deref(), Some("main"));
        assert_eq!(repos[1].branch.as_deref(), Some("alpha-branch"));
        assert_eq!(scan_repos(&root, 2).len(), 2, "limit is honoured");
        let _ = fs::remove_dir_all(&root);
    }

    /// P0-1: Ollama probe reports reachable + real model names from /api/tags.
    #[test]
    fn ollama_probe_reads_models_from_a_live_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            if let Some(Ok(mut stream)) = listener.incoming().next() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let body = r#"{"models":[{"name":"llama3.3:latest"},{"name":"qwen2.5-coder:7b"}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let probe = probe_ollama(&addr.to_string());
        assert!(probe.reachable, "{probe:?}");
        assert_eq!(probe.models, ["llama3.3:latest", "qwen2.5-coder:7b"]);
    }

    /// P0-1: an unreachable Ollama port is reported as not available, quickly.
    #[test]
    fn ollama_probe_reports_unreachable_quickly() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let started = std::time::Instant::now();
        let probe = probe_ollama(&addr.to_string());
        assert!(!probe.reachable);
        assert!(probe.models.is_empty());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// P0-1: a chunked `/api/tags` answer (as Go's net/http may send) still yields model names.
    #[test]
    fn ollama_tags_parse_handles_chunked_transfer_encoding() {
        let body = r#"{"models":[{"name":"llama3.3:latest"}]}"#;
        let (a, b) = body.split_at(10);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
            a.len(),
            b.len()
        );
        assert_eq!(parse_ollama_tags(&response), ["llama3.3:latest"]);
        assert!(parse_ollama_tags(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n{}\r\n0\r\n\r\n"
        )
        .is_empty());
    }
}
