//! `GET /v1/terminals/{id}/attach` — mounted later by `jarvisd`.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};

use crate::session::{Attached, PtyManager, SessionInner};

/// Router with the terminal attach socket.
///
/// Binary and text frames from the client are written to the PTY. The server
/// sends PTY output as binary frames: the scrollback replay first, then live
/// output. Unknown ids answer `404` and do not upgrade.
pub fn router(manager: PtyManager) -> Router {
    Router::new()
        .route("/v1/terminals/{id}/attach", get(attach))
        .with_state(manager)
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

/// `WebSocketUpgrade::on_upgrade` and `404` are both responses.
type Response = axum::response::Response;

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
