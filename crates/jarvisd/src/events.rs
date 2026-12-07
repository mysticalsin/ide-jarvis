//! `POST /v1/events` and `GET /v1/events/stream`.
//!
//! The body is validated against `schema/events.schema.json`. An accepted
//! event is applied to the daemon's shared project board and stored with
//! `jarvis_store::EventStore::append`, then returned as 201 so
//! `GET /v1/projects/{id}/board` reflects it immediately without a restart.
//! When the board returns `Err(Rejection)`, the response is 409 with the
//! rejection name and the event is not stored. The WebSocket pushes each
//! stored event and each rejection to current subscribers.
//!
//! `JARVIS_ORG_TOKENS` is a comma-separated list of `token=org_id` pairs.
//! The token is the `Authorization: Bearer` credential. A missing or unknown
//! token is 401. A known token whose org differs from the event is 404.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use jarvis_board::Rejection;
use jarvis_events::Envelope;
use serde_json::{json, Value};
use tokio::sync::broadcast;

static BUS: OnceLock<broadcast::Sender<String>> = OnceLock::new();

const ORG_TOKENS_ENV: &str = "JARVIS_ORG_TOKENS";

#[derive(Clone)]
struct AppState {
    bus: broadcast::Sender<String>,
    tokens: Arc<HashMap<String, String>>,
    schema: &'static jsonschema::Validator,
}

/// Push one stored event to `GET /v1/events/stream` subscribers.
pub(crate) fn publish(frame: &str) {
    if let Some(bus) = BUS.get() {
        let _ = bus.send(frame.to_owned());
    }
}

pub fn router() -> Router {
    let (bus, _) = broadcast::channel(1024);
    let _ = BUS.set(bus.clone());
    let state = AppState {
        bus,
        tokens: Arc::new(tokens_from_env()),
        schema: events_schema(),
    };
    Router::new()
        .route("/v1/events", post(post_event))
        .route("/v1/events/stream", get(stream))
        .with_state(state)
}

fn events_schema() -> &'static jsonschema::Validator {
    static SCHEMA: OnceLock<jsonschema::Validator> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        let raw = include_str!("../../../schema/events.schema.json");
        let schema: Value = serde_json::from_str(raw).expect("schema/events.schema.json is JSON");
        jsonschema::validator_for(&schema)
            .expect("schema/events.schema.json is a valid JSON Schema")
    })
}

fn tokens_from_env() -> HashMap<String, String> {
    let Ok(raw) = std::env::var(ORG_TOKENS_ENV) else {
        return HashMap::new();
    };
    let mut tokens = HashMap::new();
    for pair in raw.split(',') {
        let Some((token, org)) = pair.split_once('=') else {
            continue;
        };
        let token = token.trim();
        let org = org.trim();
        if token.is_empty() || org.is_empty() {
            continue;
        }
        tokens.insert(token.to_owned(), org.to_owned());
    }
    tokens
}

async fn post_event(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let Some(token) = bearer_token(&headers) else {
        return json_status(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"}));
    };
    let Some(org) = state.tokens.get(&token).cloned() else {
        return json_status(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"}));
    };
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(err) => {
            return json_status(StatusCode::BAD_REQUEST, json!({"error": err.to_string()}));
        }
    };
    if let Err(err) = state.schema.validate(&value) {
        return json_status(StatusCode::BAD_REQUEST, json!({"error": err.to_string()}));
    }
    if value.get("org_id").and_then(Value::as_str) != Some(org.as_str()) {
        return json_status(StatusCode::NOT_FOUND, json!({"error": "not found"}));
    }
    let event: Envelope = match serde_json::from_value(value) {
        Ok(event) => event,
        Err(err) => {
            return json_status(StatusCode::BAD_REQUEST, json!({"error": err.to_string()}));
        }
    };
    let frame = match serde_json::to_string(&event) {
        Ok(frame) => frame,
        Err(err) => {
            return json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": err.to_string()}),
            );
        }
    };
    let event_id = event.id.clone();

    match crate::board_route::apply_and_append_event(event) {
        Ok(Ok(id)) => {
            let _ = state.bus.send(frame);
            json_status(StatusCode::CREATED, json!({"id": id}))
        }
        Ok(Err(rejection)) => {
            let name = rejection_name(&rejection);
            let rej_frame = json!({"rejection": name, "id": event_id}).to_string();
            let _ = state.bus.send(rej_frame);
            json_status(StatusCode::CONFLICT, json!({"rejection": name}))
        }
        Err(err) => json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err})),
    }
}

fn rejection_name(rejection: &Rejection) -> &'static str {
    match rejection {
        Rejection::OutOfOrder { .. } => "OutOfOrder",
        Rejection::UnknownCard => "UnknownCard",
        Rejection::DuplicateIdea => "DuplicateIdea",
        Rejection::IllegalTransition { .. } => "IllegalTransition",
        Rejection::SameFamilyReview => "SameFamilyReview",
        Rejection::CiNotGreen => "CiNotGreen",
        Rejection::MergeWithoutApproval => "MergeWithoutApproval",
        Rejection::QaWithoutEvidence => "QaWithoutEvidence",
    }
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let mut parts = value.split_whitespace();
    let scheme = parts.next()?;
    let token = parts.next()?;
    if parts.next().is_some() || !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return None;
    }
    Some(token.to_owned())
}

async fn stream(State(state): State<AppState>, ws: WebSocketUpgrade) -> Response {
    let rx = state.bus.subscribe();
    ws.on_upgrade(|socket| push_stream(socket, rx))
}

async fn push_stream(socket: WebSocket, mut rx: broadcast::Receiver<String>) {
    let (mut sink, mut stream) = socket.split();
    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
            message = rx.recv() => {
                match message {
                    Ok(text) => {
                        if sink.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}
