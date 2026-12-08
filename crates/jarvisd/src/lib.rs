//! Listen address and HTTP routes for the `jarvisd` binary.
//!
//! The daemon binds `127.0.0.1` only. The default port is [`DEFAULT_PORT`];
//! the binary's `--port` flag passes another port into [`listen_addr`].

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;

mod agent_loop;
mod agent_registry;
mod board_route;
mod code_intel;
mod commands;
mod control;
mod control_mx;
mod crash_bundle;
mod ensure;
mod enterprise;
mod events;
mod factory;
mod fleet;
mod gates;
mod gateway;
mod git_graph;
mod harness;
mod healthz;
mod hunks;
mod inspector;
mod lessons;
mod llm;
mod llm_stream;
mod lsp_bridge;
mod memory;
mod merge_pr;
mod mobile;
mod needs_input;
mod onboarding;
mod projects;
mod qa;
mod rate_limit;
mod registry;
mod review;
mod roster;
mod sandbox;
mod search;
mod secrets;
mod sessions;
mod settings;
mod sidecar;
mod start;
mod strands_box;
mod workflow;
mod workflow_http;
mod workspace_code;
mod worktree_lifecycle;

use axum::body::Body;
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::get;
use axum::{extract::Request, Router};

pub use crash_bundle::install_crash_note_hook;
pub use ensure::{default_port, ensure_daemon, DaemonSession};
pub use healthz::{readiness, Readiness, ReadinessCheck};
pub use qa::{events_from_qa_observations, map_qa_signal};
pub use rate_limit::{
    RateLimitPolicy, DEFAULT_LIMIT, DEFAULT_WINDOW_SECS, POLICY_NAME, RATE_LIMIT_ENV,
    RATE_LIMIT_WINDOW_ENV,
};
pub use sidecar::spawn_t4;

/// Open the event log and the Control Room state under `data_dir`.
///
/// Call this before [`router`]. A second call fails; the directories stay as
/// the first call opened them.
pub fn init(data_dir: PathBuf) -> Result<(), String> {
    board_route::init(data_dir.clone())?;
    control::init(&data_dir)
}

/// Default TCP port when `--port` is omitted.
pub const DEFAULT_PORT: u16 = 7341;

/// `127.0.0.1` and `port`, or [`DEFAULT_PORT`] when `port` is `None`.
pub fn listen_addr(port: Option<u16>) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port.unwrap_or(DEFAULT_PORT)))
}

/// Routes served by the daemon with the default quota.
///
/// Health, readiness, the command catalog, events, search, the enterprise audit
/// read, the board, card start, terminals, lessons, mobile pairing, the plugin
/// registry, the hired-agent registry, live roster, the model gateway, the
/// harness studio, workflow graph edits, the secrets-vault flag, project
/// settings, worktree lifecycle, and crash-report export. The binary passes
/// [`router_with_rate_limit`] so `JARVIS_RATE_LIMIT` and
/// `JARVIS_RATE_LIMIT_WINDOW_ENV` apply.
pub fn router() -> Router {
    router_with_rate_limit(RateLimitPolicy::default())
}

/// [`router`] with an explicit quota.
///
/// The rate-limit layer is inside the CORS layer, so a `429` still carries
/// the desktop webview headers. `OPTIONS` is answered by CORS and does not
/// spend quota.
pub fn router_with_rate_limit(policy: RateLimitPolicy) -> Router {
    let limiter = rate_limit::RateLimiter::new(policy);
    Router::new()
        .route("/v1/health", get(health))
        .route("/healthz", get(healthz::handle))
        .merge(commands::router())
        .merge(events::router())
        .merge(enterprise::router())
        .merge(secrets::router())
        .merge(projects::router())
        .merge(board_route::router())
        .merge(search::router())
        .merge(mobile::router())
        .merge(start::router())
        .merge(review::router())
        .merge(roster::router())
        .merge(merge_pr::router())
        .merge(inspector::router())
        .merge(factory::router())
        .merge(memory::router())
        .merge(registry::router())
        .merge(control::router())
        .merge(control_mx::router())
        .merge(fleet::router())
        .merge(workflow::router())
        .merge(workflow_http::router())
        .merge(agent_registry::router())
        .merge(gateway::router())
        .merge(llm::router())
        .merge(harness::router())
        .merge(lessons::router())
        .merge(settings::router())
        .merge(onboarding::router())
        .merge(workspace_code::router())
        .merge(code_intel::router())
        .merge(git_graph::router())
        .merge(agent_loop::router())
        .merge(sandbox::router())
        .merge(strands_box::router())
        .merge(worktree_lifecycle::router())
        .merge(crash_bundle::router())
        .merge(jarvis_pty::router(start::pty_manager()))
        .layer(middleware::from_fn_with_state(limiter, rate_limit::apply))
        .layer(middleware::from_fn(allow_desktop_webview))
}

/// The desktop webview is a different origin from the localhost daemon.
async fn allow_desktop_webview(request: Request, next: Next) -> Response {
    if request.method() == Method::OPTIONS {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NO_CONTENT;
        add_cors(&mut response);
        return response;
    }
    let mut response = next.run(request).await;
    add_cors(&mut response);
    response
}

fn add_cors(response: &mut Response) {
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("content-type, authorization"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static(rate_limit::EXPOSE_HEADERS),
    );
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
