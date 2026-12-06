//! Studio live metrics.
//!
//! `GET /v1/studio/live-metrics` returns the MOCK fixture from `jarvis-studio`.
//! The handler does not read the event log and does not report a measured pass
//! rate, cost, token count, duration, or rollout share.

use axum::routing::get;
use axum::{Json, Router};
use jarvis_studio::StudioLiveMetrics;

/// Route that serves the labeled fixture.
pub const LIVE_METRICS_PATH: &str = "/v1/studio/live-metrics";

pub fn router() -> Router {
    Router::new().route(LIVE_METRICS_PATH, get(get_live_metrics))
}

async fn get_live_metrics() -> Json<StudioLiveMetrics> {
    Json(jarvis_studio::live_metrics())
}
