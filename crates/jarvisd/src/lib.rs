//! Listen address and HTTP routes for the `jarvisd` binary.
//!
//! The daemon binds `127.0.0.1` only. The default port is [`DEFAULT_PORT`];
//! the binary's `--port` flag passes another port into [`listen_addr`].

use std::net::{Ipv4Addr, SocketAddr};

mod board_route;
mod events;
mod factory;
mod gates;
mod inspector;
mod merge_pr;
mod registry;
mod review;
mod sessions;
mod sidecar;
mod start;

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

pub use board_route::init;
pub use sidecar::spawn_t4;

/// Default TCP port when `--port` is omitted.
pub const DEFAULT_PORT: u16 = 7341;

/// `127.0.0.1` and `port`, or [`DEFAULT_PORT`] when `port` is `None`.
pub fn listen_addr(port: Option<u16>) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port.unwrap_or(DEFAULT_PORT)))
}

/// Routes served by the daemon: health, events, the board, card start, terminals, and the plugin registry.
pub fn router() -> Router {
    Router::new()
        .route("/v1/health", get(health))
        .merge(events::router())
        .merge(board_route::router())
        .merge(start::router())
        .merge(review::router())
        .merge(merge_pr::router())
        .merge(inspector::router())
        .merge(factory::router())
        .merge(registry::router())
        .merge(jarvis_pty::router(start::pty_manager()))
}

async fn health() -> Response {
    let version = env!("CARGO_PKG_VERSION");
    let body = format!(r#"{{"status":"ok","version":"{version}"}}"#);
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}
