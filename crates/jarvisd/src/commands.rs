//! Command catalog routes.
//!
//! `GET /v1/commands` returns the palette catalog. `POST /v1/commands/resolve`
//! maps a spoken phrase to that catalog's command id. Neither route runs the
//! command or appends an event. Adapters never write events.

use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_commands::{catalog, resolve, ResolveError};
use serde::Deserialize;
use serde_json::json;

pub fn router() -> Router {
    Router::new()
        .route("/v1/commands", get(list_commands))
        .route("/v1/commands/resolve", post(resolve_command))
}

async fn list_commands() -> Json<jarvis_commands::Catalog> {
    Json(catalog().clone())
}

#[derive(Deserialize)]
struct PhraseBody {
    phrase: String,
}

async fn resolve_command(Json(body): Json<PhraseBody>) -> impl IntoResponse {
    match resolve(&body.phrase) {
        Ok(command) => (
            StatusCode::OK,
            Json(json!({
                "command_id": command.id,
                "one_way_door": command.one_way_door,
                "availability": command.availability,
                "effect": command.effect,
            })),
        )
            .into_response(),
        Err(ResolveError::Unknown) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "unknown command"})),
        )
            .into_response(),
        Err(ResolveError::Ambiguous { ids }) => (
            StatusCode::CONFLICT,
            Json(json!({"error": "ambiguous command", "command_ids": ids})),
        )
            .into_response(),
    }
}
