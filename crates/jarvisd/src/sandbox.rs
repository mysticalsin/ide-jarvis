//! HTTP control plane for real zero-bloat per-project VMs & OS sandboxes.
//!
//! Backed by `jarvis_workspace::ProjectVmSupervisor` (Apple native `container` microVMs,
//! Docker/Podman OCI, Linux `bwrap`/`unshare` namespaces, macOS `sandbox-exec`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use axum::extract::Path as AxumPath;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_pty::{SessionLabel, SessionOwner, Size, SpawnRequest};
use jarvis_workspace::{
    EgressMode, ProjectVmStartSpec, ProjectVmSupervisor, VmBackendKind, VmExecOutput,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{board_route, control_mx, start, workspace_code};

pub fn router() -> Router {
    Router::new()
        .route("/v1/vms", get(list_vms))
        .route("/v1/projects/{project}/vm", get(get_project_vm))
        .route("/v1/projects/{project}/vm/start", post(start_project_vm))
        .route("/v1/projects/{project}/vm/stop", post(stop_project_vm))
        .route("/v1/projects/{project}/vm/exec", post(exec_project_vm))
        .route(
            "/v1/projects/{project}/vm/snapshot",
            post(snapshot_project_vm),
        )
        .route(
            "/v1/projects/{project}/vm/restore",
            post(restore_project_vm),
        )
        .route(
            "/v1/projects/{project}/vm/terminal",
            post(spawn_vm_terminal),
        )
        .route(
            "/v1/projects/{project}/vm/egress-check",
            post(check_vm_egress),
        )
}

fn supervisor() -> Result<ProjectVmSupervisor, String> {
    let data_dir = board_route::data_dir()?;
    Ok(ProjectVmSupervisor::new(data_dir))
}

fn resolve_vm_root(project: &str, requested_root: Option<&str>) -> PathBuf {
    if let Some(raw) = requested_root {
        let p = PathBuf::from(raw.trim());
        if p.is_dir() {
            return p;
        }
    }
    workspace_code::resolve_project_root_for_sandbox(project)
}

fn detected_listening_ports() -> Vec<u16> {
    let tel = control_mx::measure_host_telemetry();
    tel.get("listening_ports")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_u64)
                .filter_map(|p| u16::try_from(p).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Crate-internal helper used by the autonomous Agent Loop to execute commands strictly inside
/// the project's isolated VM/sandbox (zero host secrets, isolated `/home`, enforced egress).
pub(crate) fn exec_in_project_vm(
    project: &str,
    workspace_root: &Path,
    command: &str,
) -> Result<VmExecOutput, String> {
    let sup = supervisor()?;
    sup.exec(project, workspace_root, command)
        .map_err(|e| e.to_string())
}

/// Streaming variant of [`exec_in_project_vm`]: `on_line(stream, line)` sees each
/// output line as the command writes it; `cancel()` returning true kills the command.
pub(crate) fn exec_in_project_vm_streaming(
    project: &str,
    workspace_root: &Path,
    command: &str,
    on_line: &mut dyn FnMut(jarvis_workspace::VmStream, &str),
    cancel: &dyn Fn() -> bool,
) -> Result<VmExecOutput, String> {
    let sup = supervisor()?;
    sup.exec_streaming(project, workspace_root, command, on_line, cancel)
        .map_err(|e| e.to_string())
}

/// Returns the active or recommended VM backend label for status display.
pub(crate) fn active_vm_backend_label(project: &str) -> String {
    if let Ok(sup) = supervisor() {
        if let Ok(Some(rec)) = sup.load(project) {
            return rec.backend.as_str().to_string();
        }
    }
    ProjectVmSupervisor::select_backend(None)
        .map(|b| b.as_str().to_string())
        .unwrap_or_else(|_| "unavailable".to_string())
}

fn err_response(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

async fn list_vms() -> Response {
    let probes = ProjectVmSupervisor::probe_backends();
    let vms = match supervisor().and_then(|s| s.list().map_err(|e| e.to_string())) {
        Ok(list) => list,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let recommended = probes.iter().find(|p| p.recommended).map(|p| p.id.clone());
    (
        StatusCode::OK,
        Json(json!({
            "host_os": std::env::consts::OS,
            "host_arch": std::env::consts::ARCH,
            "recommended_backend": recommended,
            "backends": probes,
            "vms": vms,
            "listening_ports": detected_listening_ports(),
        })),
    )
        .into_response()
}

async fn get_project_vm(AxumPath(project): AxumPath<String>) -> Response {
    let sup = match supervisor() {
        Ok(s) => s,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let vm = match sup.load(&project) {
        Ok(v) => v,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e.to_string()),
    };
    let probes = ProjectVmSupervisor::probe_backends();
    let recommended = probes.iter().find(|p| p.recommended).map(|p| p.id.clone());
    (
        StatusCode::OK,
        Json(json!({
            "project_id": project,
            "default_root": resolve_vm_root(&project, None).display().to_string(),
            "host_os": std::env::consts::OS,
            "host_arch": std::env::consts::ARCH,
            "recommended_backend": recommended,
            "backends": probes,
            "vm": vm,
            "listening_ports": detected_listening_ports(),
        })),
    )
        .into_response()
}

#[derive(Deserialize, Default)]
struct StartVmBody {
    #[serde(default)]
    backend: Option<String>,
    #[serde(default)]
    egress_mode: Option<String>,
    #[serde(default)]
    allowed_hosts: Option<Vec<String>>,
    #[serde(default)]
    memory_mb: Option<u32>,
    #[serde(default)]
    cpus: Option<u32>,
    #[serde(default)]
    image: Option<String>,
    #[serde(default)]
    root: Option<String>,
}

async fn start_project_vm(
    AxumPath(project): AxumPath<String>,
    body: Option<Json<StartVmBody>>,
) -> Response {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let sup = match supervisor() {
        Ok(s) => s,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let ws_root = resolve_vm_root(&project, req.root.as_deref());
    let mut spec = ProjectVmStartSpec::default_for(&project, ws_root);
    if let Some(b) = req.backend.as_deref() {
        let trimmed = b.trim();
        if !trimmed.is_empty() && trimmed != "auto" {
            match VmBackendKind::parse_opt(trimmed) {
                Some(parsed) => spec.preferred_backend = Some(parsed),
                None => {
                    return err_response(
                        StatusCode::BAD_REQUEST,
                        format!("unknown VM backend `{trimmed}`"),
                    );
                }
            }
        }
    }
    if let Some(m) = req.egress_mode.as_deref() {
        if let Some(parsed) = EgressMode::parse_opt(m) {
            spec.egress_mode = parsed;
        }
    }
    if let Some(hosts) = req.allowed_hosts {
        spec.allowed_hosts = hosts;
    }
    if let Some(mem) = req.memory_mb {
        spec.memory_mb = mem;
    }
    if let Some(cpus) = req.cpus {
        spec.cpus = cpus;
    }
    if let Some(img) = req.image {
        if !img.trim().is_empty() {
            spec.image = img.trim().to_string();
        }
    }

    match sup.start(&spec) {
        Ok(vm) => (
            StatusCode::OK,
            Json(json!({
                "vm": vm,
                "listening_ports": detected_listening_ports(),
            })),
        )
            .into_response(),
        Err(e) => err_response(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn stop_project_vm(AxumPath(project): AxumPath<String>) -> Response {
    let sup = match supervisor() {
        Ok(s) => s,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match sup.stop(&project) {
        Ok(vm) => (StatusCode::OK, Json(json!({ "vm": vm }))).into_response(),
        Err(e) => err_response(StatusCode::NOT_FOUND, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ExecVmBody {
    command: String,
    #[serde(default)]
    root: Option<String>,
}

async fn exec_project_vm(
    AxumPath(project): AxumPath<String>,
    Json(body): Json<ExecVmBody>,
) -> Response {
    let ws_root = resolve_vm_root(&project, body.root.as_deref());
    let project_owned = project.clone();
    let cmd = body.command.clone();
    let result =
        tokio::task::spawn_blocking(move || exec_in_project_vm(&project_owned, &ws_root, &cmd))
            .await;
    match result {
        Ok(Ok(out)) => (StatusCode::OK, Json(out)).into_response(),
        Ok(Err(e)) => err_response(StatusCode::BAD_REQUEST, e),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize, Default)]
struct SnapshotVmBody {
    #[serde(default)]
    label: String,
    #[serde(default)]
    root: Option<String>,
}

async fn snapshot_project_vm(
    AxumPath(project): AxumPath<String>,
    body: Option<Json<SnapshotVmBody>>,
) -> Response {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let sup = match supervisor() {
        Ok(s) => s,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let ws_root = resolve_vm_root(&project, req.root.as_deref());
    match sup.create_snapshot(&project, &ws_root, &req.label) {
        Ok(snapshot) => {
            let vm = sup.load(&project).ok().flatten();
            (
                StatusCode::CREATED,
                Json(json!({ "snapshot": snapshot, "vm": vm })),
            )
                .into_response()
        }
        Err(e) => err_response(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

#[derive(Deserialize)]
struct RestoreVmBody {
    snapshot_id: String,
}

async fn restore_project_vm(
    AxumPath(project): AxumPath<String>,
    Json(body): Json<RestoreVmBody>,
) -> Response {
    let sup = match supervisor() {
        Ok(s) => s,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match sup.restore_snapshot(&project, &body.snapshot_id) {
        Ok((vm, restored_files)) => (
            StatusCode::OK,
            Json(json!({
                "vm": vm,
                "restored_files": restored_files,
            })),
        )
            .into_response(),
        Err(e) => err_response(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

#[derive(Deserialize, Default)]
struct VmTerminalBody {
    #[serde(default)]
    root: Option<String>,
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
}

async fn spawn_vm_terminal(
    AxumPath(project): AxumPath<String>,
    body: Option<Json<VmTerminalBody>>,
) -> Response {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let sup = match supervisor() {
        Ok(s) => s,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let ws_root = resolve_vm_root(&project, req.root.as_deref());
    let shell_cmd = match sup.interactive_shell_command(&project, &ws_root) {
        Ok(c) => c,
        Err(e) => return err_response(StatusCode::BAD_REQUEST, e.to_string()),
    };

    let spawn = SpawnRequest {
        cwd: shell_cmd.cwd.clone(),
        env: shell_cmd
            .env
            .into_iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect(),
        program: OsString::from(shell_cmd.program),
        args: shell_cmd.args.into_iter().map(OsString::from).collect(),
        size: Size {
            cols: req.cols.unwrap_or(110).clamp(40, 240),
            rows: req.rows.unwrap_or(28).clamp(10, 100),
        },
        owner: SessionOwner::Human,
        label: SessionLabel {
            project_id: project.clone(),
            card_id: format!("vm-{}", shell_cmd.backend.as_str()),
            agent_id: "vm-shell".to_string(),
        },
    };

    match start::pty_manager().spawn(spawn) {
        Ok(id) => (
            StatusCode::CREATED,
            Json(json!({
                "terminal_id": id.as_str(),
                "project_id": project,
                "backend": shell_cmd.backend.as_str(),
                "isolated": true,
            })),
        )
            .into_response(),
        Err(e) => err_response(StatusCode::INTERNAL_SERVER_ERROR, format!("vm pty: {e}")),
    }
}

#[derive(Deserialize)]
struct EgressCheckBody {
    url: String,
}

async fn check_vm_egress(
    AxumPath(project): AxumPath<String>,
    Json(body): Json<EgressCheckBody>,
) -> Response {
    let sup = match supervisor() {
        Ok(s) => s,
        Err(e) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match sup.check_egress_url(&project, &body.url) {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => err_response(StatusCode::BAD_REQUEST, e.to_string()),
    }
}
