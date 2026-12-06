//! Performance budget checks and the tree-hash gate cache.
//!
//! `GET /v1/speed/budgets` and `GET /v1/speed/checks` return the same report.
//! Samples live in this process. A restart drops them, so a restart cannot
//! keep a within_budget result that was not submitted again. These routes do
//! not append to the event log.

use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_speed::{
    parse_sample, CacheError, CacheHit, GateCache, Ledger, SpeedReport, StoredGate,
};
use serde::Deserialize;
use serde_json::{json, Value};

struct SpeedState {
    ledger: Ledger,
    cache: GateCache,
}

type Speed = Arc<Mutex<SpeedState>>;

pub fn router() -> Router {
    let state: Speed = Arc::new(Mutex::new(SpeedState {
        ledger: Ledger::new(),
        cache: GateCache::new(),
    }));
    Router::new()
        .route("/v1/speed/budgets", get(budgets))
        .route("/v1/speed/checks", get(budgets))
        .route("/v1/speed/samples", post(samples))
        .route("/v1/speed/gate-cache", get(read_cache).post(write_cache))
        .with_state(state)
}

fn lock(state: &Speed) -> std::sync::MutexGuard<'_, SpeedState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

async fn budgets(State(state): State<Speed>) -> Json<SpeedReport> {
    Json(lock(&state).ledger.report())
}

async fn samples(State(state): State<Speed>, Json(body): Json<Value>) -> impl IntoResponse {
    let (id, sample) = match parse_sample(&body) {
        Ok(parsed) => parsed,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": err.as_str()})),
            )
                .into_response();
        }
    };
    let mut guard = lock(&state);
    if let Err(err) = guard.ledger.record(id, sample) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.as_str()})),
        )
            .into_response();
    }
    let report = guard.ledger.report();
    let check = report
        .budgets
        .iter()
        .find(|budget| budget.id == id)
        .cloned();
    Json(json!({
        "cleared": report.cleared,
        "check": check,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct CacheQuery {
    tree_hash: String,
    gate_id: String,
}

async fn read_cache(State(state): State<Speed>, Query(query): Query<CacheQuery>) -> Json<CacheHit> {
    Json(lock(&state).cache.lookup(&query.tree_hash, &query.gate_id))
}

#[derive(Deserialize)]
struct CacheBody {
    tree_hash: String,
    gate_id: String,
    gate_passed: bool,
    evidence: String,
}

async fn write_cache(State(state): State<Speed>, Json(body): Json<CacheBody>) -> impl IntoResponse {
    let entry = StoredGate {
        tree_hash: body.tree_hash,
        gate_id: body.gate_id,
        gate_passed: body.gate_passed,
        evidence: body.evidence,
    };
    match lock(&state).cache.store(entry) {
        Ok(()) => StatusCode::OK.into_response(),
        Err(err) => cache_error(err).into_response(),
    }
}

fn cache_error(err: CacheError) -> (StatusCode, Json<Value>) {
    let status = match err {
        CacheError::VerdictConflict => StatusCode::CONFLICT,
        CacheError::EmptyKey | CacheError::EvidenceRequired => StatusCode::BAD_REQUEST,
    };
    (status, Json(json!({"error": err.as_str()})))
}
