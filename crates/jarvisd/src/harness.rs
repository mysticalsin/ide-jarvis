//! Harness Studio routes.
//!
//! Adapters do not write the harness log. These handlers are the only writers:
//! they call `jarvis-harness`, which appends the log and serves the projection.
//! Promotion records an approval and does not deploy to a live agent.

use std::sync::Mutex;

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use jarvis_harness::{
    Actor, EvalCase, FailedRun, HarnessCatalog, HarnessFile, HarnessProfile, Reject, Studio,
    StudioError, TaskSelectionRequest, Trace,
};
use serde::Deserialize;
use serde::Serialize;
use serde_json::{json, Value};

use crate::board_route;

pub fn router() -> Router {
    Router::new()
        .route("/v1/projects/{project}/harness", get(snapshot))
        .route("/v1/projects/{project}/harness/versions", post(publish))
        .route("/v1/projects/{project}/harness/diff", get(diff))
        .route(
            "/v1/projects/{project}/harness/production/edit",
            post(production_edit),
        )
        .route(
            "/v1/projects/{project}/harness/eval-set/freeze",
            post(freeze_eval),
        )
        .route(
            "/v1/projects/{project}/harness/eval-set/edit",
            post(edit_eval),
        )
        .route(
            "/v1/projects/{project}/harness/regressions",
            post(offer_regression),
        )
        .route(
            "/v1/projects/{project}/harness/regressions/{offer}/accept",
            post(accept_regression),
        )
        .route("/v1/projects/{project}/harness/traces", post(record_trace))
        .route("/v1/projects/{project}/harness/replay", post(replay))
        .route(
            "/v1/projects/{project}/harness/rollout",
            post(start_rollout),
        )
        .route("/v1/projects/{project}/harness/rollout/assign", get(assign))
        .route("/v1/projects/{project}/harness/promote", post(promote))
        .route("/v1/projects/{project}/harness/rollback", post(rollback))
        .route(
            "/v1/projects/{project}/harness/profiles",
            get(list_profiles).post(save_profile),
        )
        .route(
            "/v1/projects/{project}/harness/profiles/{id}",
            delete(delete_profile),
        )
        .route(
            "/v1/projects/{project}/harness/auto-select",
            post(set_auto_select),
        )
        .route(
            "/v1/projects/{project}/harness/select",
            post(select_harness),
        )
        .route(
            "/v1/projects/{project}/harness/cards/{card_id}/assign",
            post(pin_card_harness),
        )
}

#[derive(Deserialize)]
struct PublishBody {
    actor: Actor,
    file: HarnessFile,
}

#[derive(Deserialize)]
struct ActorBody {
    actor: Actor,
}

#[derive(Deserialize)]
struct EvalBody {
    actor: Actor,
    cases: Vec<EvalCase>,
}

#[derive(Deserialize)]
struct DiffQuery {
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct AssignQuery {
    card: String,
}

#[derive(Deserialize)]
struct ReplayBody {
    candidate: String,
}

#[derive(Deserialize)]
struct RolloutBody {
    candidate: String,
    #[serde(default)]
    share_percent: Option<u8>,
}

#[derive(Deserialize)]
struct ApprovalBody {
    actor: Actor,
    version: String,
    evidence: String,
}

#[derive(Serialize)]
struct Published {
    version: String,
    path: String,
}

async fn snapshot(Path(project): Path<String>) -> Response {
    json_result(
        StatusCode::OK,
        with_studio(&project, |studio| Ok(studio.snapshot(&project))),
    )
}

async fn publish(Path(project): Path<String>, Json(body): Json<PublishBody>) -> Response {
    let version = body.file.version.clone();
    json_result(
        StatusCode::CREATED,
        with_studio(&project, |studio| {
            studio.publish(body.actor, body.file)?;
            Ok(Published {
                path: format!("versions/{version}.json"),
                version,
            })
        }),
    )
}

async fn diff(Path(project): Path<String>, Query(query): Query<DiffQuery>) -> Response {
    json_result(
        StatusCode::OK,
        with_studio(&project, |studio| studio.diff(&query.from, &query.to)),
    )
}

async fn production_edit(Path(project): Path<String>, Json(body): Json<ActorBody>) -> Response {
    json_result(
        StatusCode::OK,
        with_studio(&project, |studio| studio.reject_production_edit(body.actor)),
    )
}

async fn freeze_eval(Path(project): Path<String>, Json(body): Json<EvalBody>) -> Response {
    json_result(
        StatusCode::CREATED,
        with_studio(&project, |studio| {
            studio.freeze_eval_set(body.actor, body.cases)?;
            Ok(studio.snapshot(&project))
        }),
    )
}

async fn edit_eval(Path(project): Path<String>, Json(body): Json<EvalBody>) -> Response {
    json_result(
        StatusCode::OK,
        with_studio(&project, |studio| {
            studio.edit_eval_set(body.actor, body.cases)
        }),
    )
}

async fn offer_regression(Path(project): Path<String>, Json(body): Json<FailedRun>) -> Response {
    json_result(
        StatusCode::CREATED,
        with_studio(&project, |studio| {
            let id = studio.offer_regression(body)?;
            Ok(json!({"id": id}))
        }),
    )
}

async fn accept_regression(
    Path((project, offer)): Path<(String, String)>,
    Json(body): Json<ActorBody>,
) -> Response {
    json_result(
        StatusCode::OK,
        with_studio(&project, |studio| {
            studio.accept_regression(body.actor, &offer)?;
            Ok(studio.snapshot(&project))
        }),
    )
}

async fn record_trace(Path(project): Path<String>, Json(body): Json<Trace>) -> Response {
    json_result(
        StatusCode::CREATED,
        with_studio(&project, |studio| {
            studio.record_trace(body)?;
            Ok(json!({"recorded": true}))
        }),
    )
}

async fn replay(Path(project): Path<String>, Json(body): Json<ReplayBody>) -> Response {
    json_result(
        StatusCode::OK,
        with_studio(&project, |studio| studio.replay(&body.candidate)),
    )
}

async fn start_rollout(Path(project): Path<String>, Json(body): Json<RolloutBody>) -> Response {
    json_result(
        StatusCode::CREATED,
        with_studio(&project, |studio| {
            studio.start_rollout(&body.candidate, body.share_percent)
        }),
    )
}

async fn assign(Path(project): Path<String>, Query(query): Query<AssignQuery>) -> Response {
    json_result(
        StatusCode::OK,
        with_studio(&project, |studio| studio.assign(&query.card)),
    )
}

async fn promote(Path(project): Path<String>, Json(body): Json<ApprovalBody>) -> Response {
    json_result(
        StatusCode::OK,
        with_studio(&project, |studio| {
            studio.promote(body.actor, &body.version, &body.evidence)
        }),
    )
}

async fn rollback(Path(project): Path<String>, Json(body): Json<ApprovalBody>) -> Response {
    json_result(
        StatusCode::OK,
        with_studio(&project, |studio| {
            studio.rollback(body.actor, &body.version, &body.evidence)
        }),
    )
}

#[derive(Deserialize)]
struct AutoSelectBody {
    enabled: bool,
}

#[derive(Deserialize)]
struct PinCardBody {
    #[serde(default)]
    harness_id: Option<String>,
}

async fn list_profiles(Path(project): Path<String>) -> Response {
    json_result(
        StatusCode::OK,
        with_catalog(&project, |catalog, _| Ok(catalog.snapshot(&project))),
    )
}

async fn save_profile(
    Path(project): Path<String>,
    Json(profile): Json<HarnessProfile>,
) -> Response {
    json_result(
        StatusCode::CREATED,
        with_catalog(&project, |catalog, _| catalog.save_profile(profile)),
    )
}

async fn delete_profile(Path((project, id)): Path<(String, String)>) -> Response {
    json_result(
        StatusCode::OK,
        with_catalog(&project, |catalog, _| {
            catalog.delete_or_reset_profile(&id)?;
            Ok(catalog.snapshot(&project))
        }),
    )
}

async fn set_auto_select(
    Path(project): Path<String>,
    Json(body): Json<AutoSelectBody>,
) -> Response {
    json_result(
        StatusCode::OK,
        with_catalog(&project, |catalog, _| {
            let enabled = catalog.set_auto_select(body.enabled)?;
            Ok(json!({ "auto_select_enabled": enabled }))
        }),
    )
}

async fn select_harness(
    Path(project): Path<String>,
    Json(body): Json<TaskSelectionRequest>,
) -> Response {
    json_result(
        StatusCode::OK,
        with_catalog(&project, |catalog, studio| {
            let rollout_version = body
                .card_id
                .as_deref()
                .and_then(|cid| studio.assign(cid).ok())
                .map(|assignment| assignment.version);
            catalog.select_for_task(&body, rollout_version)
        }),
    )
}

async fn pin_card_harness(
    Path((project, card_id)): Path<(String, String)>,
    Json(body): Json<PinCardBody>,
) -> Response {
    json_result(
        StatusCode::OK,
        with_catalog(&project, |catalog, _| {
            let pinned = catalog.pin_card(&card_id, body.harness_id.as_deref())?;
            Ok(json!({
                "card_id": card_id,
                "harness_id": pinned,
                "mode": if pinned.is_some() { "manual_override" } else { "auto" },
            }))
        }),
    )
}

fn with_studio<T>(
    project: &str,
    f: impl FnOnce(&mut Studio) -> Result<T, StudioError>,
) -> Result<T, StudioError> {
    let _guard = lock();
    safe_project(project)?;
    let data = board_route::data_dir().map_err(StudioError::Store)?;
    let root = data.join("harness").join(project);
    let mut studio = Studio::open(root)?;
    f(&mut studio)
}

fn with_catalog<T>(
    project: &str,
    f: impl FnOnce(&mut HarnessCatalog, &mut Studio) -> Result<T, StudioError>,
) -> Result<T, StudioError> {
    let _guard = lock();
    safe_project(project)?;
    let data = board_route::data_dir().map_err(StudioError::Store)?;
    let root = data.join("harness").join(project);
    let mut catalog = HarnessCatalog::open(&root)?;
    let mut studio = Studio::open(&root)?;
    f(&mut catalog, &mut studio)
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn safe_project(project: &str) -> Result<(), StudioError> {
    if project.is_empty()
        || project.len() > 128
        || !project
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Err(Reject::InvalidId("project".into()).into())
    } else {
        Ok(())
    }
}

fn json_result(status: StatusCode, result: Result<impl Serialize, StudioError>) -> Response {
    match result {
        Ok(value) => match serde_json::to_value(value) {
            Ok(body) => json_status(status, body),
            Err(err) => json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": err.to_string()}),
            ),
        },
        Err(err) => error_response(err),
    }
}

fn error_response(err: StudioError) -> Response {
    match err {
        StudioError::Store(message) => {
            json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": message}))
        }
        StudioError::Reject(reject) => {
            let status = status_for(&reject);
            json_status(
                status,
                json!({
                    "rejection": reject.code(),
                    "message": reject.message(),
                    "recorded": reject.recorded(),
                }),
            )
        }
    }
}

fn status_for(reject: &Reject) -> StatusCode {
    match reject {
        Reject::InvalidVersion(_)
        | Reject::InvalidId(_)
        | Reject::EmptyActor
        | Reject::EmptyInput
        | Reject::DuplicateCase
        | Reject::RunDidNotFail
        | Reject::ShareOutOfRange
        | Reject::MissingEvidence => StatusCode::BAD_REQUEST,
        Reject::UnknownVersion(_) | Reject::UnknownOffer | Reject::UnknownCase => {
            StatusCode::NOT_FOUND
        }
        _ => StatusCode::CONFLICT,
    }
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}
