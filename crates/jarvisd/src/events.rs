//! `POST /v1/events` and `GET /v1/events/stream`.
//!
//! The body is validated against `schema/events.schema.json`. An accepted
//! event is stored with `jarvis_store::EventStore::append` and applied with
//! `jarvis_board::Board::apply`, then returned as 201. When the board returns
//! `Err(Rejection)`, the response is 409 with the rejection name and the
//! event is not stored. The WebSocket pushes each stored event and each
//! rejection to current subscribers.
//!
//! `JARVIS_ORG_TOKENS` is a comma-separated list of `token=org_id` pairs.
//! The token is the `Authorization: Bearer` credential. A missing or unknown
//! token is 401. A known token whose org differs from the event is 404.
//!
//! `JARVIS_DATA_DIR` is the directory of the SQLite log (`events.sqlite`).
//! When it is unset, the log goes under the process temp directory.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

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
use jarvis_store::EventStore;
use serde_json::{json, Value};
use tokio::sync::broadcast;

static BUS: OnceLock<broadcast::Sender<String>> = OnceLock::new();

const EVENTS_DB: &str = "events.sqlite";
const DATA_DIR_ENV: &str = "JARVIS_DATA_DIR";
const ORG_TOKENS_ENV: &str = "JARVIS_ORG_TOKENS";

#[derive(Clone)]
struct AppState {
    inner: Arc<Mutex<Inner>>,
    bus: broadcast::Sender<String>,
    tokens: Arc<HashMap<String, String>>,
    schema: &'static jsonschema::Validator,
}

struct Inner {
    data_dir: PathBuf,
    store: Option<EventStore>,
    board: jarvis_board::Board,
}

enum Decision {
    Stored { id: String, frame: String },
    Rejected { name: &'static str, frame: String },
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
        inner: Arc::new(Mutex::new(Inner {
            data_dir: data_dir_from_env(),
            store: None,
            board: jarvis_board::Board::default(),
        })),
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

fn data_dir_from_env() -> PathBuf {
    match std::env::var(DATA_DIR_ENV) {
        Ok(value) if !value.is_empty() => PathBuf::from(value),
        _ => std::env::temp_dir().join(format!("jarvisd-{}", std::process::id())),
    }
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

    let decision = {
        let mut inner = state.inner.lock().unwrap_or_else(|err| err.into_inner());
        match inner.decide(event) {
            Ok(decision) => decision,
            Err(err) => {
                return json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": err}));
            }
        }
    };

    match decision {
        Decision::Stored { id, frame } => {
            let _ = state.bus.send(frame);
            json_status(StatusCode::CREATED, json!({"id": id}))
        }
        Decision::Rejected { name, frame } => {
            let _ = state.bus.send(frame);
            json_status(StatusCode::CONFLICT, json!({"rejection": name}))
        }
    }
}

impl Inner {
    /// Apply first. A rejection is broadcast by the caller and is not appended.
    fn decide(&mut self, event: Envelope) -> Result<Decision, String> {
        if let Err(rejection) = jarvis_board::Board::apply(&mut self.board, &event) {
            let name = rejection_name(&rejection);
            let frame = json!({"rejection": name, "id": event.id}).to_string();
            return Ok(Decision::Rejected { name, frame });
        }
        self.ensure_store()?;
        let store = self.store.as_ref().expect("store is open");
        jarvis_store::EventStore::append(store, &event).map_err(|err| err.to_string())?;
        let frame = serde_json::to_string(&event).map_err(|err| err.to_string())?;
        Ok(Decision::Stored {
            id: event.id,
            frame,
        })
    }

    fn ensure_store(&mut self) -> Result<(), String> {
        if self.store.is_some() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.data_dir).map_err(|err| err.to_string())?;
        let opened =
            EventStore::open(self.data_dir.join(EVENTS_DB)).map_err(|err| err.to_string())?;
        self.store = Some(opened);
        Ok(())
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
