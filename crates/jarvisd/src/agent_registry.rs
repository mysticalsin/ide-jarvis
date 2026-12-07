//! Hire agents and record runs (FR-4.3–FR-4.6).
//!
//! The registry log is append-only. This module is the only writer that turns
//! a hire, a permission request, or an unexpected exit into board events.
//! [`jarvis_agents::MockProcess`] is the stand-in for a live agent process:
//! nothing here spawns a runtime binary.

use std::sync::{Mutex, OnceLock};

use axum::body::Bytes;
use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use jarvis_agents::{
    ExitOutcome, HireRequest, MockProcess, Registry, RegistryError, RunSpec, OUTPUT_TAIL_LINES,
};
use jarvis_board::Lane;
use jarvis_events::{Correlation, Envelope, EventKind, RequestKind};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::board_route;

static REGISTRY: OnceLock<Mutex<Option<Registry>>> = OnceLock::new();

pub fn router() -> Router {
    Router::new()
        .route("/v1/registry/agents", post(hire).get(list_agents))
        .route("/v1/registry/agents/{id}/runs", post(begin_run))
        .route("/v1/registry/runs/{id}", get(get_run))
        .route("/v1/registry/runs/{id}/output", post(push_output))
        .route("/v1/registry/runs/{id}/permission", post(permission))
        .route("/v1/registry/runs/{id}/exit", post(exit_run))
        .route("/v1/registry/runs/{id}/restart", post(restart_run))
}

fn slot() -> &'static Mutex<Option<Registry>> {
    REGISTRY.get_or_init(|| Mutex::new(None))
}

fn with_registry<T>(
    f: impl FnOnce(&mut Registry) -> Result<T, RegistryError>,
) -> Result<T, RegistryError> {
    let mut guard = slot().lock().unwrap_or_else(|err| err.into_inner());
    if guard.is_none() {
        let dir = board_route::data_dir().map_err(|message| RegistryError::Io { message })?;
        *guard = Some(Registry::open(dir.join("registry.jsonl"))?);
    }
    let registry = guard.as_mut().ok_or_else(|| RegistryError::Io {
        message: "registry was not opened".to_owned(),
    })?;
    f(registry)
}

async fn hire(body: Bytes) -> Response {
    let request: HireRequest = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(err) => return error(StatusCode::BAD_REQUEST, err.to_string()),
    };
    let now = now_ms();
    match with_registry(|registry| registry.hire(request, now)) {
        Ok(agent) => json_status(StatusCode::CREATED, json!(agent)),
        Err(err) => error(status_for(&err), err.to_string()),
    }
}

#[derive(Deserialize)]
struct ScopeQuery {
    org_id: String,
    project_id: String,
}

pub(crate) fn list_hired(org_id: &str, project_id: &str) -> Vec<jarvis_agents::HiredAgent> {
    with_registry(|registry| Ok(registry.agents(org_id, project_id))).unwrap_or_default()
}

pub(crate) fn find_hired(agent_id: &str) -> Option<jarvis_agents::HiredAgent> {
    with_registry(|registry| Ok(registry.agent(agent_id).cloned()))
        .ok()
        .flatten()
}

async fn list_agents(Query(scope): Query<ScopeQuery>) -> Response {
    match with_registry(|registry| Ok(registry.agents(&scope.org_id, &scope.project_id))) {
        Ok(agents) => json_status(StatusCode::OK, json!({ "agents": agents })),
        Err(err) => error(status_for(&err), err.to_string()),
    }
}

async fn begin_run(Path(agent_id): Path<String>, body: Bytes) -> Response {
    let spec: RunSpec = match serde_json::from_slice(&body) {
        Ok(spec) => spec,
        Err(err) => return error(StatusCode::BAD_REQUEST, err.to_string()),
    };
    if let Err(response) = require_lane(&spec.project_id, &spec.card_id, |lane| {
        matches!(lane, Lane::Ready | Lane::Working)
    }) {
        return response;
    }
    let now = now_ms();
    let started = match with_registry(|registry| registry.begin_run(&agent_id, spec, now)) {
        Ok(started) => started,
        Err(err) => return error(status_for(&err), err.to_string()),
    };
    let (run, event) = started;
    match board_route::append_registry(event) {
        Ok(stored) => json_status(
            StatusCode::CREATED,
            json!({
                "run": run,
                "event_id": stored.id,
                "process": MockProcess::LABEL,
            }),
        ),
        Err(err) => error(StatusCode::CONFLICT, err),
    }
}

async fn get_run(Path(run_id): Path<String>) -> Response {
    let view = match with_registry(|registry| {
        registry
            .run(&run_id)
            .ok_or_else(|| RegistryError::UnknownRun { id: run_id.clone() })
    }) {
        Ok(view) => view,
        Err(err) => return error(status_for(&err), err.to_string()),
    };
    let mut body = serde_json::to_value(&view).unwrap_or_else(|_| json!({}));
    body["process"] = json!(MockProcess::LABEL);
    body["output_tail_limit"] = json!(OUTPUT_TAIL_LINES);
    json_status(StatusCode::OK, body)
}

#[derive(Deserialize)]
struct OutputBody {
    lines: Vec<String>,
}

async fn push_output(Path(run_id): Path<String>, body: Bytes) -> Response {
    let output: OutputBody = match serde_json::from_slice(&body) {
        Ok(output) => output,
        Err(err) => return error(StatusCode::BAD_REQUEST, err.to_string()),
    };
    match with_registry(|registry| registry.push_lines(&run_id, output.lines)) {
        Ok(()) => json_status(
            StatusCode::OK,
            json!({ "run_id": run_id, "process": MockProcess::LABEL }),
        ),
        Err(err) => error(status_for(&err), err.to_string()),
    }
}

#[derive(Deserialize)]
struct PermissionBody {
    text: String,
    request_kind: RequestKind,
}

async fn permission(Path(run_id): Path<String>, body: Bytes) -> Response {
    let request: PermissionBody = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(err) => return error(StatusCode::BAD_REQUEST, err.to_string()),
    };
    let project_id = match with_registry(|registry| {
        registry
            .run(&run_id)
            .map(|view| view.run.project_id)
            .ok_or_else(|| RegistryError::UnknownRun { id: run_id.clone() })
    }) {
        Ok(project_id) => project_id,
        Err(err) => return error(status_for(&err), err.to_string()),
    };
    let card_id = match with_registry(|registry| {
        registry
            .run(&run_id)
            .map(|view| view.run.card_id)
            .ok_or_else(|| RegistryError::UnknownRun { id: run_id.clone() })
    }) {
        Ok(card_id) => card_id,
        Err(err) => return error(status_for(&err), err.to_string()),
    };
    if let Err(response) = require_lane(&project_id, &card_id, |lane| {
        matches!(lane, Lane::Working | Lane::Review | Lane::Qa)
    }) {
        return response;
    }
    let recorded = match with_registry(|registry| {
        registry.permission(&run_id, &request.text, request.request_kind)
    }) {
        Ok(recorded) => recorded,
        Err(err) => return error(status_for(&err), err.to_string()),
    };
    let (notice, event) = recorded;
    match board_route::append_registry(event) {
        Ok(stored) => json_status(
            StatusCode::CREATED,
            json!({
                "text": notice.text,
                "request_kind": notice.request_kind,
                "event_id": stored.id,
                "reason": match &stored.kind {
                    EventKind::AgentNeedsInput { reason } => reason.clone(),
                    _ => String::new(),
                },
            }),
        ),
        Err(err) => error(StatusCode::CONFLICT, err),
    }
}

#[derive(Deserialize)]
struct ExitBody {
    code: Option<i32>,
    #[serde(default)]
    signal: bool,
}

async fn exit_run(Path(run_id): Path<String>, body: Bytes) -> Response {
    let request: ExitBody = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(err) => return error(StatusCode::BAD_REQUEST, err.to_string()),
    };
    let exit_code = match (request.signal, request.code) {
        (true, None) => None,
        (false, Some(code)) => Some(code),
        _ => {
            return error(
                StatusCode::BAD_REQUEST,
                "send code or signal, not both".to_owned(),
            );
        }
    };
    let (project_id, card_id) = match with_registry(|registry| {
        registry
            .run(&run_id)
            .map(|view| (view.run.project_id, view.run.card_id))
            .ok_or_else(|| RegistryError::UnknownRun { id: run_id.clone() })
    }) {
        Ok(pair) => pair,
        Err(err) => return error(status_for(&err), err.to_string()),
    };
    if let Err(response) = require_lane(&project_id, &card_id, |lane| {
        !matches!(lane, Lane::Learned | Lane::Dropped)
    }) {
        return response;
    }
    let outcome = match with_registry(|registry| registry.finish(&run_id, exit_code)) {
        Ok(outcome) => outcome,
        Err(err) => return error(status_for(&err), err.to_string()),
    };
    match outcome {
        ExitOutcome::Clean { run_id } => json_status(
            StatusCode::OK,
            json!({ "outcome": "clean", "run_id": run_id, "blocked": false }),
        ),
        ExitOutcome::Unexpected { exit, event } => match board_route::append_registry(*event) {
            Ok(stored) => json_status(
                StatusCode::OK,
                blocked_body(&stored, exit.output_tail_lines),
            ),
            Err(err) => error(StatusCode::CONFLICT, err),
        },
    }
}

async fn restart_run(Path(run_id): Path<String>) -> Response {
    let (project_id, card_id) = match with_registry(|registry| {
        registry
            .run(&run_id)
            .map(|view| (view.run.project_id, view.run.card_id))
            .ok_or_else(|| RegistryError::UnknownRun { id: run_id.clone() })
    }) {
        Ok(pair) => pair,
        Err(err) => return error(status_for(&err), err.to_string()),
    };
    let lane = match board_route::card_lane(&project_id, &card_id) {
        Ok(Some(lane)) => lane,
        Ok(None) => return error(StatusCode::NOT_FOUND, "unknown card".to_owned()),
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    if !matches!(lane, Lane::Ready | Lane::Working | Lane::NeedsYou) {
        return error(
            StatusCode::CONFLICT,
            format!("card lane cannot restart a run: {lane:?}"),
        );
    }
    let now = now_ms();
    let restarted = match with_registry(|registry| registry.accept_restart(&run_id, now)) {
        Ok(restarted) => restarted,
        Err(err) => return error(status_for(&err), err.to_string()),
    };
    let (run, event) = restarted;
    if lane == Lane::NeedsYou {
        let resume = Envelope {
            id: String::new(),
            seq: 0,
            ts_ms: 0,
            corr: Correlation {
                org_id: run.org_id.clone(),
                project_id: run.project_id.clone(),
                card_id: run.card_id.clone(),
                agent_id: Some(run.agent_id.clone()),
                ..Correlation::default()
            },
            kind: EventKind::AgentResumed,
        };
        if let Err(err) = board_route::append_registry(resume) {
            return error(StatusCode::CONFLICT, err);
        }
    }
    match board_route::append_registry(event) {
        Ok(stored) => json_status(
            StatusCode::CREATED,
            json!({
                "run": run,
                "event_id": stored.id,
                "process": MockProcess::LABEL,
            }),
        ),
        Err(err) => error(StatusCode::CONFLICT, err),
    }
}

fn blocked_body(stored: &Envelope, output_tail_lines: usize) -> Value {
    json!({
        "outcome": "blocked",
        "event_id": stored.id,
        "reason": match &stored.kind {
            EventKind::Blocked { reason } => reason,
            _ => "",
        },
        "exit_code": stored.corr.exit_code,
        "output_tail": stored.corr.output_tail,
        "output_tail_lines": output_tail_lines,
        "restart_workspace_id": stored.corr.restart_workspace_id,
        "workspace_snapshot_id": stored.corr.workspace_snapshot_id,
        "harness_version": stored.corr.harness_version,
        "model_id": stored.corr.model_id,
        "adapter_version": stored.corr.adapter_version,
        "process": MockProcess::LABEL,
    })
}

fn require_lane(
    project_id: &str,
    card_id: &str,
    allow: impl Fn(Lane) -> bool,
) -> Result<(), Response> {
    match board_route::card_lane(project_id, card_id) {
        Ok(Some(lane)) if allow(lane) => Ok(()),
        Ok(Some(lane)) => Err(error(
            StatusCode::CONFLICT,
            format!("card lane does not allow this: {lane:?}"),
        )),
        Ok(None) => Err(error(StatusCode::NOT_FOUND, "unknown card".to_owned())),
        Err(err) => Err(error(StatusCode::INTERNAL_SERVER_ERROR, err)),
    }
}

fn status_for(err: &RegistryError) -> StatusCode {
    match err {
        RegistryError::UnknownAgent { .. } | RegistryError::UnknownRun { .. } => {
            StatusCode::NOT_FOUND
        }
        RegistryError::DuplicateName { .. }
        | RegistryError::NotRunning { .. }
        | RegistryError::NoRestartOffer { .. } => StatusCode::CONFLICT,
        RegistryError::Corrupt { .. } | RegistryError::Io { .. } => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
        RegistryError::Invalid { .. }
        | RegistryError::ModelNotHired { .. }
        | RegistryError::Budget { .. } => StatusCode::BAD_REQUEST,
    }
}

fn error(status: StatusCode, message: String) -> Response {
    json_status(status, json!({ "error": message }))
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, axum::Json(body)).into_response()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
