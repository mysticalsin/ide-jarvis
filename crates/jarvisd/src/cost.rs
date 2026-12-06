//! `GET /v1/projects/{id}/cost` is the cost and token HUD.
//!
//! The body is a projection of `cost/{project}.jsonl`. A missing file is an
//! empty HUD labeled `MOCK` with `measured: false`. The route does not append
//! events and it does not invent a token count or a price.

use axum::body::Body;
use axum::extract::Path;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use jarvis_cost::{project, Ledger};

use crate::board_route;

pub fn router() -> Router {
    Router::new().route("/v1/projects/{id}/cost", get(get_cost))
}

async fn get_cost(Path(project_id): Path<String>) -> Response {
    let outcome = tokio::task::spawn_blocking(move || read_hud(project_id)).await;
    match outcome {
        Ok(result) => result,
        Err(_) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"cost hud failed"}"#,
        ),
    }
}

fn read_hud(project_id: String) -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(_) => {
            return json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"cost hud failed"}"#,
            );
        }
    };
    match hud_json(&data_dir, &project_id) {
        Ok(body) => json_status(StatusCode::OK, &body),
        Err(status) => json_status(status.0, &status.1),
    }
}

fn hud_json(data_dir: &std::path::Path, project_id: &str) -> Result<String, (StatusCode, String)> {
    let ledger = Ledger::open(data_dir, project_id).map_err(|err| {
        (
            StatusCode::BAD_REQUEST,
            format!(r#"{{"error":"{}"}}"#, escape(&err.to_string())),
        )
    })?;
    let lines = ledger.read().map_err(|err| {
        (
            StatusCode::BAD_REQUEST,
            format!(r#"{{"error":"{}"}}"#, escape(&err.to_string())),
        )
    })?;
    let hud = project(project_id, &lines).map_err(|err| {
        (
            StatusCode::BAD_REQUEST,
            format!(r#"{{"error":"{}"}}"#, escape(&err.to_string())),
        )
    })?;
    serde_json::to_string(&hud).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"cost hud failed"}"#.to_owned(),
        )
    })
}

fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
}

fn json_status(status: StatusCode, body: &str) -> Response {
    let mut response = Response::new(Body::from(body.to_owned()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}
