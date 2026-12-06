//! Terminal routes mounted by `jarvisd`.
//!
//! `GET /v1/terminals` lists sessions. `GET /v1/terminals/{id}` is the process
//! inspector. `GET /v1/terminals/{id}/scrollback?q=` searches the in-memory
//! window. `GET /v1/terminals/{id}/scrollback/archive?q=` searches the
//! seven-day file, including lines the window has dropped.
//! `GET /v1/terminals/{id}/attach` is the live socket.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Json;
use axum::Router;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::session::{
    ArchiveSearch, Attached, ProcessSnapshot, PtyError, PtyManager, ScrollSearch, SessionId,
    SessionInner,
};

/// `WebSocketUpgrade::on_upgrade`, JSON, and `404` are all responses.
type Response = axum::response::Response;

/// Router with the terminal wall, process inspector, scrollback search, and attach socket.
///
/// Binary and text frames from the client are written to the PTY. The server
/// sends PTY output as binary frames: the scrollback replay first, then live
/// output. Unknown ids answer `404` and do not upgrade.
pub fn router(manager: PtyManager) -> Router {
    Router::new()
        .route("/v1/terminals", get(list_terminals))
        .route("/v1/terminals/{id}", get(inspect_terminal))
        .route("/v1/terminals/{id}/scrollback", get(search_scrollback))
        .route("/v1/terminals/{id}/scrollback/archive", get(search_archive))
        .route("/v1/terminals/{id}/attach", get(attach))
        .with_state(manager)
}

#[derive(Deserialize)]
struct ScrollQuery {
    #[serde(default)]
    q: String,
}

async fn list_terminals(State(manager): State<PtyManager>) -> Json<Value> {
    let terminals: Vec<Value> = manager.list().iter().map(snapshot_json).collect();
    Json(json!({ "terminals": terminals }))
}

async fn inspect_terminal(State(manager): State<PtyManager>, Path(id): Path<String>) -> Response {
    match manager.inspect(&SessionId::new(id)) {
        Ok(snapshot) => Json(snapshot_json(&snapshot)).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err.to_string()),
    }
}

async fn search_scrollback(
    State(manager): State<PtyManager>,
    Path(id): Path<String>,
    Query(query): Query<ScrollQuery>,
) -> Response {
    match manager.search_scrollback(&SessionId::new(id), &query.q) {
        Ok(search) => Json(search_json(&query.q, &search)).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err.to_string()),
    }
}

async fn search_archive(
    State(manager): State<PtyManager>,
    Path(id): Path<String>,
    Query(query): Query<ScrollQuery>,
) -> Response {
    match manager.search_archive(&SessionId::new(id), &query.q) {
        Ok(search) => Json(archive_json(&query.q, &search)).into_response(),
        Err(err) => archive_error(err),
    }
}

fn snapshot_json(snap: &ProcessSnapshot) -> Value {
    json!({
        "id": snap.id,
        "project_id": snap.project_id,
        "card_id": snap.card_id,
        "agent_id": snap.agent_id,
        "owner": snap.owner.as_str(),
        "program": snap.program,
        "args": snap.args,
        "cwd": snap.cwd,
        "pid": snap.pid,
        "running": snap.running,
        "needs_input": snap.needs_input,
        "cols": snap.cols,
        "rows": snap.rows,
        "exit_code": snap.exit_code,
        "archived": snap.archived,
    })
}

fn search_json(query: &str, search: &ScrollSearch) -> Value {
    let hits: Vec<Value> = search
        .hits
        .iter()
        .map(|hit| json!({ "line": hit.line, "text": hit.text }))
        .collect();
    json!({
        "query": query,
        "hits": hits,
        "truncated": search.truncated,
    })
}

fn archive_json(query: &str, search: &ArchiveSearch) -> Value {
    let hits: Vec<Value> = search
        .hits
        .iter()
        .map(|hit| json!({ "line": hit.line, "text": hit.text, "ts_ms": hit.ts_ms }))
        .collect();
    json!({
        "query": query,
        "source": "archive",
        "retention_days": search.retention_days,
        "hits": hits,
        "truncated": search.truncated,
        "error": search.error,
    })
}

fn archive_error(err: PtyError) -> Response {
    let status = match err {
        PtyError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        PtyError::NotFound(_) | PtyError::NotArchived(_) | PtyError::NotPersisted => {
            StatusCode::NOT_FOUND
        }
        PtyError::Spawn(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error(status, err.to_string())
}

fn error(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn attach(
    State(manager): State<PtyManager>,
    Path(id): Path<String>,
    ws: WebSocketUpgrade,
) -> Response {
    match manager.attach(&id) {
        Ok(attached) => ws.on_upgrade(move |socket| session_socket(socket, attached)),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn session_socket(mut socket: WebSocket, mut attached: Attached) {
    let session = std::sync::Arc::clone(&attached.session);
    let _guard = SubGuard {
        session: &session,
        id: attached.sub_id.take(),
    };
    if !send_bytes(&mut socket, &attached.replay).await {
        return;
    }
    let (mut sink, mut stream) = socket.split();
    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(message)) => {
                        if !write_client_message(&session, message) {
                            break;
                        }
                    }
                    _ => break,
                }
            }
            chunk = attached.rx.recv() => {
                match chunk {
                    Some(bytes) => {
                        if sink.send(Message::Binary(bytes)).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
        }
    }
    let _ = sink.send(Message::Close(None)).await;
}

struct SubGuard<'a> {
    session: &'a SessionInner,
    id: Option<u64>,
}

impl Drop for SubGuard<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.session.unsubscribe(id);
        }
    }
}

async fn send_bytes(socket: &mut WebSocket, data: &Bytes) -> bool {
    const FRAME: usize = 16 * 1024;
    if data.is_empty() {
        return true;
    }
    let mut offset = 0;
    while offset < data.len() {
        let end = (offset + FRAME).min(data.len());
        if socket
            .send(Message::Binary(data.slice(offset..end)))
            .await
            .is_err()
        {
            return false;
        }
        offset = end;
    }
    true
}

fn write_client_message(session: &SessionInner, message: Message) -> bool {
    match message {
        Message::Binary(data) => session.write_all(&data).is_ok(),
        Message::Text(text) => session.write_all(text.as_bytes()).is_ok(),
        Message::Ping(_) | Message::Pong(_) => true,
        Message::Close(_) => false,
    }
}
