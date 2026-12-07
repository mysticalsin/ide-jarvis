//! Workflow graph routes.
//!
//! Edits, validation, and recovery plans are JSON. They are not events.
//! Saving writes `.jarvis/workflows/{name}.json` when a repo is named, and
//! always writes a copy under the daemon data directory. A run is refused
//! when the graph is illegal, and is never executed: the response says MOCK.

use std::fs;
use std::path::{Path, PathBuf};

use axum::extract::{Path as UrlPath, Query};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_board::canvas::StageState;
use jarvis_board::workflow::{self, for_storage, plan_recovery, run_report, Fault, Op, Workflow};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::board_route;

pub(crate) fn router() -> Router {
    Router::new()
        .route("/v1/workflow-templates", get(list_templates))
        .route("/v1/workflow-templates/{id}", get(get_template))
        .route("/v1/node-library", get(library))
        .route("/v1/canvas-agents", get(agents))
        .route("/v1/workflow-ops", post(ops))
        .route("/v1/workflow-validate", post(validate))
        .route("/v1/workflow-run", post(run))
        .route("/v1/projects/{project_id}/workflows", get(list_workflows))
        .route(
            "/v1/projects/{project_id}/workflows/{name}",
            get(load_workflow).post(save_workflow),
        )
        .route(
            "/v1/projects/{project_id}/workflows/{name}/versions/{version}",
            get(load_version),
        )
        .route("/v1/projects/{project_id}/workflow-recover", post(recover))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: Option<String>,
}

#[derive(Deserialize)]
struct OpRequest {
    workflow: Workflow,
    action: Op,
}

#[derive(Deserialize)]
struct WorkflowBody {
    workflow: Workflow,
}

#[derive(Deserialize)]
struct SaveBody {
    workflow: Workflow,
    repo: Option<String>,
}

#[derive(Deserialize)]
struct RecoverBody {
    workflow: Workflow,
    action: String,
    node_id: String,
    to: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Meta {
    repo: Option<String>,
}

async fn list_templates() -> Json<Value> {
    let templates = workflow::templates()
        .iter()
        .map(|info| json!({ "id": info.id, "name": info.name }))
        .collect::<Vec<_>>();
    Json(json!({ "templates": templates }))
}

async fn get_template(UrlPath(id): UrlPath<String>) -> impl IntoResponse {
    match workflow::instantiate(&id, &id) {
        Ok(workflow) => (StatusCode::OK, Json(json!(workflow))).into_response(),
        Err(fault) => fault_response(StatusCode::NOT_FOUND, fault),
    }
}

async fn library(Query(query): Query<SearchQuery>) -> Json<Value> {
    let entries = workflow::search_library(query.q.as_deref().unwrap_or(""));
    Json(json!({ "entries": entries }))
}

#[derive(Deserialize)]
struct PaletteQuery {
    org_id: Option<String>,
    project_id: Option<String>,
}

async fn agents(Query(query): Query<PaletteQuery>) -> Json<Value> {
    let mut entries: Vec<Value> = workflow::palette()
        .iter()
        .map(|agent| {
            json!({
                "id": agent.id,
                "label": agent.label,
                "role_prompt": agent.role_prompt,
                "model": agent.model,
                "skills": agent.skills,
                "tools": agent.tools,
                "source": "builtin",
            })
        })
        .collect();
    if let Some(project_id) = query
        .project_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
    {
        let org_id = query.org_id.as_deref().unwrap_or("amaris");
        for hired in crate::agent_registry::list_hired(org_id, project_id) {
            entries.push(json!({
                "id": hired.id,
                "label": hired.name,
                "role_prompt": hired.role,
                "model": hired.model,
                "skills": hired.skills,
                "tools": hired.mcp_tools,
                "runtime": hired.runtime,
                "avatar": hired.avatar,
                "source": "hired",
            }));
        }
    }
    Json(json!({ "agents": entries }))
}

async fn ops(Json(body): Json<OpRequest>) -> impl IntoResponse {
    let action = match body.action {
        Op::PlaceAgent { agent_id, x, y }
            if !workflow::palette().iter().any(|agent| agent.id == agent_id) =>
        {
            match crate::agent_registry::find_hired(&agent_id) {
                Some(hired) => Op::PlaceCustomAgent {
                    agent_id: hired.id,
                    name: hired.name,
                    role_prompt: hired.role,
                    model: hired.model,
                    skills: hired.skills,
                    tools: hired.mcp_tools,
                    x,
                    y,
                },
                None => Op::PlaceAgent { agent_id, x, y },
            }
        }
        other => other,
    };
    match workflow::apply(&body.workflow, action) {
        Ok(output) => (StatusCode::OK, Json(output)).into_response(),
        Err(fault) => fault_response(StatusCode::BAD_REQUEST, fault),
    }
}

async fn validate(Json(body): Json<WorkflowBody>) -> Json<Value> {
    match workflow::validate(&body.workflow) {
        Ok(()) => Json(json!({ "ok": true, "faults": [] })),
        Err(faults) => Json(json!({ "ok": false, "faults": faults })),
    }
}

async fn run(Json(body): Json<WorkflowBody>) -> impl IntoResponse {
    let report = run_report(&body.workflow);
    let status = if report.faults.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::CONFLICT
    };
    (status, Json(report)).into_response()
}

async fn list_workflows(UrlPath(project_id): UrlPath<String>) -> impl IntoResponse {
    if !safe_key(&project_id) {
        return error(StatusCode::BAD_REQUEST, "invalid project id");
    }
    let dir = match project_dir(&project_id) {
        Ok(dir) => dir,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    match list_dir(&dir) {
        Ok(workflows) => (StatusCode::OK, Json(json!({ "workflows": workflows }))).into_response(),
        Err(message) => error(StatusCode::INTERNAL_SERVER_ERROR, message),
    }
}

async fn load_workflow(
    UrlPath((project_id, name)): UrlPath<(String, String)>,
) -> impl IntoResponse {
    match load_stored(&project_id, &name, None) {
        Ok(body) => (StatusCode::OK, Json(body)).into_response(),
        Err(message) if message == "not found" => {
            error(StatusCode::NOT_FOUND, "workflow not found")
        }
        Err(message) if message.starts_with("invalid ") => error(StatusCode::BAD_REQUEST, message),
        Err(message) => error(StatusCode::INTERNAL_SERVER_ERROR, message),
    }
}

async fn load_version(
    UrlPath((project_id, name, version)): UrlPath<(String, String, u64)>,
) -> impl IntoResponse {
    match load_stored(&project_id, &name, Some(version)) {
        Ok(body) => (StatusCode::OK, Json(body)).into_response(),
        Err(message) if message == "not found" => {
            error(StatusCode::NOT_FOUND, "workflow not found")
        }
        Err(message) if message.starts_with("invalid ") => error(StatusCode::BAD_REQUEST, message),
        Err(message) => error(StatusCode::INTERNAL_SERVER_ERROR, message),
    }
}

async fn save_workflow(
    UrlPath((project_id, name)): UrlPath<(String, String)>,
    Json(body): Json<SaveBody>,
) -> impl IntoResponse {
    if !safe_key(&project_id) || !safe_key(&name) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid project id or workflow name",
        );
    }
    let dir = match project_dir(&project_id) {
        Ok(dir) => dir,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    if let Err(message) = fs::create_dir_all(&dir) {
        return error(StatusCode::INTERNAL_SERVER_ERROR, message.to_string());
    }
    let latest = dir.join(format!("{name}.json"));
    let previous = if latest.is_file() {
        match read_workflow(&latest) {
            Ok(existing) => existing.version,
            Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
        }
    } else {
        0
    };
    let mut workflow = for_storage(body.workflow);
    workflow.name = name.clone();
    workflow.version = previous.saturating_add(1);
    let versioned = dir.join(format!("{name}.v{}.json", workflow.version));
    if let Err(message) = write_workflow(&latest, &workflow) {
        return error(StatusCode::INTERNAL_SERVER_ERROR, message);
    }
    if let Err(message) = write_workflow(&versioned, &workflow) {
        return error(StatusCode::INTERNAL_SERVER_ERROR, message);
    }
    let repo_path = match body.repo.as_deref() {
        None => None,
        Some(repo) => match write_repo(repo, &name, &workflow) {
            Ok(relative) => Some(relative),
            Err(message) => return error(StatusCode::BAD_REQUEST, message),
        },
    };
    let meta = Meta {
        repo: body.repo.clone(),
    };
    if let Err(message) = write_meta(&dir.join(format!("{name}.meta.json")), &meta) {
        return error(StatusCode::INTERNAL_SERVER_ERROR, message);
    }
    (
        StatusCode::OK,
        Json(json!({
            "workflow": workflow,
            "path": format!("workflows/{project_id}/{name}.json"),
            "repo_path": repo_path,
            "version": workflow.version,
        })),
    )
        .into_response()
}

async fn recover(
    UrlPath(project_id): UrlPath<String>,
    Json(body): Json<RecoverBody>,
) -> impl IntoResponse {
    if !safe_key(&project_id) {
        return error(StatusCode::BAD_REQUEST, "invalid project id");
    }
    let live_failed = node_failed(&project_id, &body.workflow, &body.node_id);
    match plan_recovery(
        &body.workflow,
        &body.action,
        &body.node_id,
        body.to.as_deref(),
        live_failed,
    ) {
        Ok(output) => (StatusCode::OK, Json(output)).into_response(),
        Err(fault) => fault_response(StatusCode::CONFLICT, fault),
    }
}

fn node_failed(project_id: &str, workflow: &Workflow, node_id: &str) -> bool {
    let Some(lane) = workflow
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .and_then(|node| node.lane)
    else {
        return false;
    };
    board_route::factory_canvas(project_id)
        .stages
        .iter()
        .any(|stage| stage.id == lane && stage.state == StageState::Failed)
}

fn load_stored(project_id: &str, name: &str, version: Option<u64>) -> Result<Value, String> {
    if !safe_key(project_id) || !safe_key(name) {
        return Err("invalid project id or workflow name".to_owned());
    }
    let dir = project_dir(project_id)?;
    let path = match version {
        Some(version) => dir.join(format!("{name}.v{version}.json")),
        None => dir.join(format!("{name}.json")),
    };
    if !path.is_file() {
        return Err("not found".to_owned());
    }
    let workflow = read_workflow(&path)?;
    let meta = read_meta(&dir.join(format!("{name}.meta.json"))).unwrap_or(Meta { repo: None });
    let repo_path = meta.repo.as_ref().and_then(|repo| {
        let file = PathBuf::from(repo)
            .join(".jarvis/workflows")
            .join(format!("{name}.json"));
        file.is_file()
            .then(|| format!(".jarvis/workflows/{name}.json"))
    });
    Ok(json!({
        "workflow": workflow,
        "path": format!("workflows/{project_id}/{name}.json"),
        "repo_path": repo_path,
        "version": workflow.version,
    }))
}

fn list_dir(dir: &Path) -> Result<Vec<Value>, String> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();
        let Some(stem) = file_name.strip_suffix(".json") else {
            continue;
        };
        if safe_key(stem) {
            names.push(stem.to_owned());
        }
    }
    names.sort();
    let mut workflows = Vec::new();
    for name in names {
        let workflow = read_workflow(&dir.join(format!("{name}.json")))?;
        workflows.push(json!({
            "name": workflow.name,
            "version": workflow.version,
            "template": workflow.template,
            "template_id": workflow.template_id,
        }));
    }
    Ok(workflows)
}

fn write_repo(repo: &str, name: &str, workflow: &Workflow) -> Result<String, String> {
    let root = PathBuf::from(repo);
    if !root.is_absolute() {
        return Err("repo must be an absolute path".to_owned());
    }
    let root = root
        .canonicalize()
        .map_err(|_| "repo is not a directory".to_owned())?;
    if !root.is_dir() {
        return Err("repo is not a directory".to_owned());
    }
    let relative = format!(".jarvis/workflows/{name}.json");
    let latest = root.join(&relative);
    let versioned = root.join(format!(
        ".jarvis/workflows/{name}.v{}.json",
        workflow.version
    ));
    write_workflow(&latest, workflow)?;
    write_workflow(&versioned, workflow)?;
    ensure_inside(&root, &latest)?;
    ensure_inside(&root, &versioned)?;
    Ok(relative)
}

fn ensure_inside(root: &Path, path: &Path) -> Result<(), String> {
    let file = path
        .canonicalize()
        .map_err(|err| format!("cannot resolve {}: {err}", path.display()))?;
    if file.starts_with(root) {
        Ok(())
    } else {
        let _ = fs::remove_file(path);
        Err("workflow path escaped the repo".to_owned())
    }
}

fn project_dir(project_id: &str) -> Result<PathBuf, String> {
    Ok(board_route::data_dir()?.join("workflows").join(project_id))
}

fn read_workflow(path: &Path) -> Result<Workflow, String> {
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    serde_json::from_str(&text).map_err(|err| format!("{path}: {err}", path = path.display()))
}

fn write_workflow(path: &Path, workflow: &Workflow) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let mut bytes = serde_json::to_vec_pretty(workflow).map_err(|err| err.to_string())?;
    bytes.push(b'\n');
    fs::write(path, bytes).map_err(|err| err.to_string())
}

fn write_meta(path: &Path, meta: &Meta) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(meta).map_err(|err| err.to_string())?;
    fs::write(path, bytes).map_err(|err| err.to_string())
}

fn read_meta(path: &Path) -> Result<Meta, String> {
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    serde_json::from_str(&text).map_err(|err| err.to_string())
}

fn safe_key(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

fn fault_response(status: StatusCode, fault: Fault) -> axum::response::Response {
    (
        status,
        Json(json!({ "error": fault.message, "fault": fault })),
    )
        .into_response()
}

fn error(status: StatusCode, message: impl Into<String>) -> axum::response::Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}
