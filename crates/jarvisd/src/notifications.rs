//! Notification center routes.
//!
//! `GET /v1/projects/{id}/notifications` projects the event log. Dismiss is a
//! stub: it answers 501 and does not append an event, speak, or store a read.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

pub fn router() -> Router {
    Router::new()
        .route("/v1/projects/{id}/notifications", get(list_notifications))
        .route(
            "/v1/projects/{id}/notifications/{notification_id}/dismiss",
            post(dismiss_notification),
        )
}

async fn list_notifications(Path(project_id): Path<String>) -> Response {
    let events = match crate::board_route::project_events(&project_id) {
        Ok(events) => events,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": err })),
            )
                .into_response();
        }
    };
    let center = jarvis_board::notifications::project(&project_id, &events);
    match serde_json::to_value(center) {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn dismiss_notification(
    Path((_project_id, notification_id)): Path<(String, String)>,
) -> (StatusCode, Json<Value>) {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({
            "status": "stub",
            "voice": "off",
            "spoken": false,
            "notification_id": notification_id,
            "error": "dismiss does not write the event log"
        })),
    )
}
