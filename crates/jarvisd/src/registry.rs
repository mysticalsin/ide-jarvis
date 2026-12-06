//! Runtime registry and marketplace routes.
//!
//! `GET /v1/marketplace` is discovery. `GET /v1/registry` is what is installed
//! and whether an admin approval has been recorded. Privileged entries return
//! 409 `needs_admin_approval` from enable until that approval exists.

use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_plugins::{RegistryEntry, RegistryError, RuntimeRegistry};
use serde::Deserialize;
use serde_json::{json, Value};

type Reg = Arc<Mutex<RuntimeRegistry>>;

pub fn router() -> Router {
    let state: Reg = Arc::new(Mutex::new(RuntimeRegistry::seeded()));
    Router::new()
        .route("/v1/marketplace", get(list_marketplace))
        .route("/v1/registry", get(list_registry))
        .route("/v1/registry/install", post(install))
        .route("/v1/registry/{id}/approval", post(approval))
        .route("/v1/registry/{id}/enable", post(enable_entry))
        .route("/v1/registry/{id}", axum::routing::delete(remove_entry))
        .with_state(state)
}

fn lock(state: &Reg) -> std::sync::MutexGuard<'_, RuntimeRegistry> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

async fn list_marketplace(State(state): State<Reg>) -> Json<Value> {
    let registry = lock(&state);
    Json(json!({ "entries": registry.catalog() }))
}

async fn list_registry(State(state): State<Reg>) -> Json<Value> {
    let registry = lock(&state);
    Json(json!({
        "entries": registry.entries(),
        "hook_log": registry.hook_log(),
    }))
}

#[derive(Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
enum InstallRequest {
    Catalog { id: String },
    Manifest { manifest: Value },
    SkillMd { skill_md: String },
}

async fn install(
    State(state): State<Reg>,
    Json(body): Json<InstallRequest>,
) -> axum::response::Response {
    let mut registry = lock(&state);
    let result = match body {
        InstallRequest::Catalog { id } => registry.install_catalog(&id),
        InstallRequest::Manifest { manifest } => match jarvis_plugins::parse_manifest(manifest) {
            Ok(manifest) => registry.install_manifest(manifest),
            Err(message) => Err(RegistryError::InvalidManifest(message)),
        },
        InstallRequest::SkillMd { skill_md } => registry.install_skill_md(&skill_md),
    };
    match result {
        Ok(entry) => created(entry),
        Err(err) => error_response(err),
    }
}

#[derive(Deserialize)]
struct ApprovalBody {
    decision: String,
    by: String,
}

async fn approval(
    State(state): State<Reg>,
    Path(id): Path<String>,
    Json(body): Json<ApprovalBody>,
) -> axum::response::Response {
    let mut registry = lock(&state);
    let result = match body.decision.as_str() {
        "approve" => registry.approve(&id, &body.by),
        "deny" => registry.deny(&id, &body.by),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "invalid_decision"})),
            )
                .into_response();
        }
    };
    match result {
        Ok(entry) => (StatusCode::OK, Json(entry)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn enable_entry(
    State(state): State<Reg>,
    Path(id): Path<String>,
) -> axum::response::Response {
    let mut registry = lock(&state);
    match registry.enable(&id) {
        Ok(entry) => (StatusCode::OK, Json(entry)).into_response(),
        Err(err) => error_response(err),
    }
}

async fn remove_entry(
    State(state): State<Reg>,
    Path(id): Path<String>,
) -> axum::response::Response {
    let mut registry = lock(&state);
    match registry.remove(&id) {
        Ok(record) => (
            StatusCode::OK,
            Json(json!({
                "removed": true,
                "id": record.id,
                "remove_hook": record.hook,
            })),
        )
            .into_response(),
        Err(err) => error_response(err),
    }
}

fn created(entry: RegistryEntry) -> axum::response::Response {
    (StatusCode::CREATED, Json(entry)).into_response()
}

fn error_response(err: RegistryError) -> axum::response::Response {
    let (status, code) = match err {
        RegistryError::InvalidManifest(_) => (StatusCode::BAD_REQUEST, "invalid_manifest"),
        RegistryError::NotFound | RegistryError::UnknownCatalogId => {
            (StatusCode::NOT_FOUND, "not_found")
        }
        RegistryError::AlreadyInstalled => (StatusCode::CONFLICT, "already_installed"),
        RegistryError::NeedsAdminApproval => (StatusCode::CONFLICT, "needs_admin_approval"),
        RegistryError::AdminRequired => (StatusCode::BAD_REQUEST, "admin_required"),
        RegistryError::NotPrivileged => (StatusCode::BAD_REQUEST, "not_privileged"),
    };
    let message = err.to_string();
    (status, Json(json!({"error": code, "message": message}))).into_response()
}
