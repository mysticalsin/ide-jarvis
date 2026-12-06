//! MOCK voice channel routes.
//!
//! `GET /v1/voice` reports the selected pipeline and `live: false`.
//! `GET /v1/projects/{id}/voice` reads the board projection and announces
//! Needs-you cards. `POST /v1/projects/{id}/voice` maps text onto the palette.
//! These routes do not append events and do not open an audio session.

use std::sync::{Mutex, OnceLock};

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use jarvis_voice::channel::{BoardSnapshot, HearResult, VoiceCard, VoiceChannel, MOCK_LABEL};
use jarvis_voice::{resolve, VoiceConfig, VoiceConfigError, VoicePipeline, VoiceProvider};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::board_route;

static CHANNEL: OnceLock<Mutex<VoiceChannel<jarvis_voice::channel::StubControl>>> = OnceLock::new();

fn channel() -> std::sync::MutexGuard<'static, VoiceChannel<jarvis_voice::channel::StubControl>> {
    CHANNEL
        .get_or_init(|| Mutex::new(VoiceChannel::open()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn router() -> Router {
    Router::new().route("/v1/voice", get(get_voice)).route(
        "/v1/projects/{id}/voice",
        get(get_project_voice).post(post_voice),
    )
}

#[derive(Deserialize)]
struct VoiceQuery {
    #[serde(default)]
    pipeline: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

#[derive(Deserialize)]
struct UtteranceBody {
    text: String,
}

async fn get_voice(Query(query): Query<VoiceQuery>) -> axum::response::Response {
    match session_value(&query) {
        Ok(session) => json_response(StatusCode::OK, &session),
        Err(err) => json_response(
            StatusCode::BAD_REQUEST,
            &json!({ "error": err.to_string() }),
        ),
    }
}

async fn get_project_voice(Path(project_id): Path<String>) -> axum::response::Response {
    let board = match board_snapshot(&project_id) {
        Ok(board) => board,
        Err(err) => {
            return json_response(StatusCode::INTERNAL_SERVER_ERROR, &json!({ "error": err }))
        }
    };
    let mut guard = channel();
    let announcements = guard.announce(&project_id, &board);
    json_response(
        StatusCode::OK,
        &body_from(&guard.status(), "board", false, announcements, None),
    )
}

async fn post_voice(
    Path(project_id): Path<String>,
    Json(body): Json<UtteranceBody>,
) -> axum::response::Response {
    if body.text.trim().is_empty() {
        return json_response(StatusCode::BAD_REQUEST, &json!({ "error": "missing text" }));
    }
    let board = match board_snapshot(&project_id) {
        Ok(board) => board,
        Err(err) => {
            return json_response(StatusCode::INTERNAL_SERVER_ERROR, &json!({ "error": err }))
        }
    };
    let mut guard = channel();
    let heard = guard.hear(&body.text, &board);
    let hook = heard.kind.hook();
    let executed = heard.executed();
    json_response(
        StatusCode::OK,
        &body_from(&guard.status(), hook, executed, Vec::new(), Some(heard)),
    )
}

fn board_snapshot(project_id: &str) -> Result<BoardSnapshot, String> {
    let document = board_route::board_document(project_id)?;
    let mut cards = Vec::new();
    let Some(lanes) = document.get("lanes").and_then(Value::as_array) else {
        return Ok(BoardSnapshot { cards });
    };
    for lane in lanes {
        let lane_name = lane
            .get("lane")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let Some(lane_cards) = lane.get("cards").and_then(Value::as_array) else {
            continue;
        };
        for card in lane_cards {
            let id = card
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if id.is_empty() {
                continue;
            }
            let title = card
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_owned();
            let agent_id = card
                .get("agent_id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let ask = card
                .get("needs_input")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            cards.push(VoiceCard {
                id,
                title,
                agent_id,
                lane: lane_name.clone(),
                ask,
            });
        }
    }
    Ok(BoardSnapshot { cards })
}

fn session_value(query: &VoiceQuery) -> Result<Value, VoiceConfigError> {
    let pipeline = match query.pipeline.as_deref() {
        None => VoicePipeline::Local,
        Some(text) => serde_json::from_value(Value::String(text.to_owned())).map_err(|err| {
            VoiceConfigError::InvalidConfig {
                message: err.to_string(),
            }
        })?,
    };
    let opened = resolve(&VoiceConfig {
        pipeline,
        model: query.model.clone(),
    })?;
    Ok(json!({
        "label": MOCK_LABEL,
        "live": false,
        "pipeline": opened.pipeline().as_str(),
        "model": opened.model_id(),
        "audio_leaves_machine": opened.audio_leaves_machine(),
    }))
}

fn body_from(
    status: &jarvis_voice::channel::ChannelStatus,
    hook: &str,
    executed: bool,
    announcements: Vec<String>,
    heard: Option<HearResult>,
) -> Value {
    json!({
        "label": status.label,
        "live": status.live,
        "executed": executed,
        "hook": hook,
        "notifications": status.notifications,
        "playing": status.playing,
        "announcements": announcements,
        "pending": status.pending,
        "transcript": status.transcript,
        "hear": heard.map(|heard| json!({
            "label": heard.label(),
            "live": heard.live(),
            "executed": heard.executed(),
            "hook": heard.kind.hook(),
            "kind": heard.kind,
        })),
    })
}

fn json_response(status: StatusCode, body: &Value) -> axum::response::Response {
    let bytes = serde_json::to_vec(body).expect("voice response json");
    axum::response::Response::builder()
        .status(status)
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(bytes))
        .expect("voice response")
}
