//! Workspace provider secret-name catalog.
//!
//! `GET /v1/workspace/secrets` returns names a provider may inject. The body
//! has no value field. `POST /v1/workspace/secrets` drops the request body and
//! refuses it. The handler does not log the body, write it, or copy it into
//! the response.

use axum::body::Bytes;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use jarvis_workspace::{workspace_secrets_document, WorkspaceSecretsDocument};
use serde_json::{json, Value};

pub fn router() -> Router {
    Router::new().route("/v1/workspace/secrets", get(get_secrets).post(reject_write))
}

async fn get_secrets() -> axum::response::Response {
    match workspace_secrets_document() {
        Ok(document) => catalog(document),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "catalog_invalid", "label": "MOCK"})),
        )
            .into_response(),
    }
}

fn catalog(document: WorkspaceSecretsDocument) -> axum::response::Response {
    (StatusCode::OK, Json(document)).into_response()
}

async fn reject_write(body: Bytes) -> axum::response::Response {
    drop(body);
    let payload: Value = json!({
        "error": "secret_values_not_stored",
        "label": "MOCK",
        "stores_values": false,
        "writes_git": false
    });
    (StatusCode::BAD_REQUEST, Json(payload)).into_response()
}
