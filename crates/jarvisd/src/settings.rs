//! `GET /v1/settings` is the Stage 2 settings projection.
//!
//! `POST /v1/settings/voice` checks a pipeline with `jarvis-voice` and returns
//! the resolved model. Neither route appends an event or stores a credential.

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use jarvis_rbac::{EnterpriseFlags, DEFAULT_ORG_ID};
use jarvis_settings::{stage2_document, EnterpriseView};
use serde::Serialize;

const MAX_VOICE_BODY: usize = 4096;

pub fn router() -> Router {
    Router::new()
        .route("/v1/settings", get(get_settings))
        .route("/v1/settings/voice", post(post_voice))
}

async fn get_settings() -> Response {
    let document = stage2_document(enterprise_view());
    match serde_json::to_string(&document) {
        Ok(body) => json_response(StatusCode::OK, body),
        Err(_) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"settings projection failed"}"#.to_string(),
        ),
    }
}

async fn post_voice(body: String) -> Response {
    if body.len() > MAX_VOICE_BODY {
        return voice_error(StatusCode::BAD_REQUEST, "voice settings body is too large");
    }
    match jarvis_voice::resolve_json(&body) {
        Ok(opened) => {
            let provider = opened.as_provider();
            let preview = VoicePreview {
                ok: true,
                persisted: false,
                writes_events: false,
                pipeline: provider.pipeline().as_str().to_string(),
                model: provider.model_id().to_string(),
                audio_leaves_machine: provider.audio_leaves_machine(),
            };
            match serde_json::to_string(&preview) {
                Ok(body) => json_response(StatusCode::OK, body),
                Err(_) => voice_error(StatusCode::INTERNAL_SERVER_ERROR, "voice preview failed"),
            }
        }
        Err(err) => voice_error(StatusCode::BAD_REQUEST, &err.to_string()),
    }
}

fn enterprise_view() -> EnterpriseView {
    let flags = EnterpriseFlags::from_env();
    EnterpriseView {
        multi_org_rbac: flags.multi_org_rbac,
        mode: flags.mode(),
        default_org_id: DEFAULT_ORG_ID,
        migration: crate::enterprise::migration_version(),
    }
}

fn voice_error(status: StatusCode, message: &str) -> Response {
    let body = VoiceError {
        ok: false,
        persisted: false,
        writes_events: false,
        error: message.to_string(),
    };
    match serde_json::to_string(&body) {
        Ok(body) => json_response(status, body),
        Err(_) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"ok":false,"persisted":false,"writes_events":false,"error":"voice preview failed"}"#
                .to_string(),
        ),
    }
}

fn json_response(status: StatusCode, body: String) -> Response {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

#[derive(Serialize)]
struct VoicePreview {
    ok: bool,
    persisted: bool,
    writes_events: bool,
    pipeline: String,
    model: String,
    audio_leaves_machine: bool,
}

#[derive(Serialize)]
struct VoiceError {
    ok: bool,
    persisted: bool,
    writes_events: bool,
    error: String,
}
