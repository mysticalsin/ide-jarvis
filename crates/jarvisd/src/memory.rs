//! Brain-fold projection of the local memory stub.
//!
//! `GET /v1/orgs/{org_id}/projects/{project_id}/brain` reads `memory.sqlite`
//! in the daemon data directory. The body is the fold of rows that are
//! actually stored. An empty file returns empty lobes and neurons.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use jarvis_memory::{BrainFold, BrainFoldSource, MemoryError, StubStore};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::board_route;

pub fn router() -> Router {
    Router::new().route(
        "/v1/orgs/{org_id}/projects/{project_id}/brain",
        get(get_brain),
    )
}

#[derive(Deserialize)]
struct BrainPath {
    org_id: String,
    project_id: String,
}

async fn get_brain(
    Path(path): Path<BrainPath>,
) -> Result<Json<BrainFold>, (StatusCode, Json<Value>)> {
    let outcome =
        tokio::task::spawn_blocking(move || read_fold(&path.org_id, &path.project_id)).await;
    match outcome {
        Ok(result) => result,
        Err(_) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "memory stub failed"})),
        )),
    }
}

fn read_fold(org_id: &str, project_id: &str) -> Result<Json<BrainFold>, (StatusCode, Json<Value>)> {
    let data_dir = board_route::data_dir().map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "memory stub failed"})),
        )
    })?;
    let store = StubStore::open(data_dir.join(jarvis_memory::STUB_FILE)).map_err(|err| {
        jarvis_log::error("jarvis.memory", &format!("memory stub: {err}"));
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "memory stub failed"})),
        )
    })?;
    match store.brain_fold(org_id, project_id) {
        Ok(fold) => Ok(Json(fold)),
        Err(MemoryError::Invalid { reason }) => {
            Err((StatusCode::BAD_REQUEST, Json(json!({"error": reason}))))
        }
        Err(err) => {
            jarvis_log::error("jarvis.memory", &format!("memory stub: {err}"));
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "memory stub failed"})),
            ))
        }
    }
}
