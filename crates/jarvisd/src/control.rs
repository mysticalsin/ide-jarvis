//! Control Room HTTP API.
//!
//! Host records, process snapshots, port claims, and scrollback lines are
//! stored under `<data>/control`. SSH attach answers 501 with `connection:
//! MOCK` and does not open a socket. Agent shell placement is refused unless
//! the working directory is inside the card workspace.

use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::Path as UrlPath;
use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_control::{
    ControlError, ControlRoom, HostDraft, HostKind, InspectRequest, ShellOwner, ShellRequest,
};
use serde::Deserialize;
use serde::Serialize;
use serde_json::json;

use crate::board_route;

static ROOM: OnceLock<Mutex<ControlRoom>> = OnceLock::new();

pub fn init(data_dir: &Path) -> Result<(), String> {
    let room = ControlRoom::open(data_dir.join("control")).map_err(|err| err.to_string())?;
    ROOM.set(Mutex::new(room))
        .map_err(|_| "control room was already initialized".to_owned())
}

pub fn router() -> Router {
    Router::new()
        .route("/v1/control/summary", get(summary))
        .route("/v1/control/ssh/hosts", get(list_hosts).post(register_host))
        .route(
            "/v1/control/ssh/hosts/{id}",
            axum::routing::delete(remove_host),
        )
        .route("/v1/control/ssh/hosts/{id}/attach", post(attach_host))
        .route("/v1/control/shells", post(place_shell))
        .route("/v1/control/sessions/{id}/inspect", post(inspect_session))
        .route("/v1/control/sessions/{id}/exit", post(note_exit))
        .route("/v1/control/ports/claim", post(claim_port))
        .route("/v1/control/ports/release", post(release_port))
        .route("/v1/control/ports/conflicts", get(list_conflicts))
        .route(
            "/v1/control/scrollback/{session}",
            get(search_scrollback).post(retain_scrollback),
        )
}

fn with_room<T>(
    body: impl FnOnce(&mut ControlRoom) -> Result<T, ControlError>,
) -> Result<T, ControlError> {
    let room = ROOM
        .get()
        .expect("jarvisd::init must run before control routes are used");
    let mut guard = room.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    body(&mut guard)
}

async fn summary() -> axum::response::Response {
    match with_room(|room| Ok(room.summary())) {
        Ok(body) => json_status(StatusCode::OK, &body),
        Err(err) => fail(err),
    }
}

async fn list_hosts() -> axum::response::Response {
    match with_room(|room| Ok(room.summary())) {
        Ok(body) => json_status(StatusCode::OK, &json!({ "hosts": body.hosts })),
        Err(err) => fail(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterBody {
    #[serde(default)]
    id: Option<String>,
    label: String,
    user: String,
    hostname: String,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    identity_path: Option<String>,
    #[serde(default)]
    kind: Option<HostKind>,
    #[serde(default)]
    card_id: Option<String>,
}

async fn register_host(Json(body): Json<RegisterBody>) -> axum::response::Response {
    let draft = HostDraft {
        id: body.id,
        label: body.label,
        user: body.user,
        hostname: body.hostname,
        port: body.port,
        identity_path: body.identity_path,
        kind: body.kind.unwrap_or(HostKind::Ssh),
        card_id: body.card_id,
    };
    match with_room(|room| room.register_host(draft)) {
        Ok(host) => json_status(StatusCode::CREATED, &host_view(&host)),
        Err(err) => fail(err),
    }
}

async fn remove_host(UrlPath(id): UrlPath<String>) -> axum::response::Response {
    match with_room(|room| room.remove_host(&id)) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => fail(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachBody {
    owner: ShellOwner,
    card_id: String,
}

async fn attach_host(
    UrlPath(id): UrlPath<String>,
    Json(body): Json<AttachBody>,
) -> axum::response::Response {
    match with_room(|room| room.attach(&id, body.owner, &body.card_id)) {
        Ok(result) => json_status(StatusCode::NOT_IMPLEMENTED, &result),
        Err(err) => fail(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceBody {
    owner: ShellOwner,
    card_id: String,
    project_id: String,
    cwd: String,
    workspace_root: String,
}

async fn place_shell(Json(body): Json<PlaceBody>) -> axum::response::Response {
    if body.owner == ShellOwner::Agent {
        if let Err(err) = require_card_workspace(
            &body.project_id,
            &body.card_id,
            Path::new(&body.workspace_root),
        ) {
            return fail(err);
        }
    }
    let request = ShellRequest {
        owner: body.owner,
        card_id: body.card_id,
        cwd: body.cwd.into(),
        workspace_root: body.workspace_root.into(),
    };
    match with_room(|room| room.place_shell(request)) {
        Ok(record) => json_status(StatusCode::CREATED, &record),
        Err(err) => fail(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InspectBody {
    pid: u32,
    workspace_root: String,
    card_id: String,
    project_id: String,
}

async fn inspect_session(
    UrlPath(id): UrlPath<String>,
    Json(body): Json<InspectBody>,
) -> axum::response::Response {
    if let Err(err) = require_card_workspace(
        &body.project_id,
        &body.card_id,
        Path::new(&body.workspace_root),
    ) {
        return fail(err);
    }
    let request = InspectRequest {
        session_id: id,
        pid: body.pid,
        workspace_root: body.workspace_root.into(),
        proc_root: Path::new("/proc").to_path_buf(),
    };
    match with_room(|room| room.inspect(request)) {
        Ok(inspected) => json_status(StatusCode::OK, &inspected),
        Err(err) => fail(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExitBody {
    code: Option<i32>,
}

async fn note_exit(
    UrlPath(id): UrlPath<String>,
    Json(body): Json<ExitBody>,
) -> axum::response::Response {
    match with_room(|room| room.note_exit(&id, body.code)) {
        Ok(process) => json_status(StatusCode::OK, &process),
        Err(err) => fail(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimBody {
    session_id: String,
    port: u16,
}

async fn claim_port(Json(body): Json<ClaimBody>) -> axum::response::Response {
    match with_room(|room| room.claim_port(&body.session_id, body.port)) {
        Ok(outcome) => json_status(StatusCode::OK, &outcome),
        Err(err) => fail(err),
    }
}

async fn release_port(Json(body): Json<ClaimBody>) -> axum::response::Response {
    match with_room(|room| room.release_port(&body.session_id, body.port)) {
        Ok(outcome) => json_status(StatusCode::OK, &outcome),
        Err(err) => fail(err),
    }
}

async fn list_conflicts() -> axum::response::Response {
    match with_room(|room| Ok(room.conflicts())) {
        Ok(conflicts) => json_status(StatusCode::OK, &json!({ "conflicts": conflicts })),
        Err(err) => fail(err),
    }
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    now_ms: Option<i64>,
}

async fn search_scrollback(
    UrlPath(session): UrlPath<String>,
    Query(query): Query<SearchQuery>,
) -> axum::response::Response {
    let now_ms = query.now_ms.unwrap_or_else(wall_ms);
    match with_room(|room| room.search(&session, &query.q, now_ms)) {
        Ok(page) => json_status(StatusCode::OK, &page),
        Err(err) => fail(err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RetainBody {
    text: String,
    #[serde(default)]
    ts_ms: Option<i64>,
    #[serde(default)]
    now_ms: Option<i64>,
}

async fn retain_scrollback(
    UrlPath(session): UrlPath<String>,
    Json(body): Json<RetainBody>,
) -> axum::response::Response {
    let now_ms = body.now_ms.unwrap_or_else(wall_ms);
    let ts_ms = body.ts_ms.unwrap_or(now_ms);
    match with_room(|room| retain_text(room, &session, &body.text, ts_ms, now_ms)) {
        Ok(()) => json_status(StatusCode::CREATED, &json!({ "stored": true })),
        Err(err) => fail(err),
    }
}

fn retain_text(
    room: &mut ControlRoom,
    session: &str,
    text: &str,
    ts_ms: i64,
    now_ms: i64,
) -> Result<(), ControlError> {
    let mut stored = false;
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        stored = true;
        room.retain_line(session, line, ts_ms, now_ms)?;
    }
    if stored {
        Ok(())
    } else {
        Err(ControlError::invalid(
            "scrollback line must be 1-8192 characters without control characters",
        ))
    }
}

fn require_card_workspace(
    project_id: &str,
    card_id: &str,
    workspace_root: &Path,
) -> Result<(), ControlError> {
    let recorded = board_route::card_workspace(project_id, card_id).map_err(ControlError::Io)?;
    let Some(recorded) = recorded else {
        return Ok(());
    };
    let recorded_canon =
        std::fs::canonicalize(&recorded).map_err(|_| ControlError::HostShellForbidden)?;
    let requested =
        std::fs::canonicalize(workspace_root).map_err(|_| ControlError::HostShellForbidden)?;
    if recorded_canon != requested {
        return Err(ControlError::HostShellForbidden);
    }
    Ok(())
}

fn host_view(host: &jarvis_control::SshHost) -> serde_json::Value {
    json!({
        "id": host.id,
        "label": host.label,
        "user": host.user,
        "hostname": host.hostname,
        "port": host.port,
        "identity_path": host.identity_path,
        "kind": host.kind,
        "card_id": host.card_id,
        "connection": jarvis_control::CONNECTION_MOCK,
        "spawned": false,
    })
}

fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn json_status(status: StatusCode, body: &impl Serialize) -> axum::response::Response {
    (status, Json(body)).into_response()
}

fn fail(err: ControlError) -> axum::response::Response {
    let status = match &err {
        ControlError::Invalid(_) => StatusCode::BAD_REQUEST,
        ControlError::NotFound(_) => StatusCode::NOT_FOUND,
        ControlError::HostShellForbidden => StatusCode::FORBIDDEN,
        ControlError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": err.to_string() }))).into_response()
}
