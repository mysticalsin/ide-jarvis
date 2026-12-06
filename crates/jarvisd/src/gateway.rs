//! Model gateway routes.
//!
//! `GET /v1/gateway` reports the loaded policy. `POST /v1/gateway/calls` runs
//! that policy through [`jarvis_gateway::Gateway::execute`]. The provider and
//! the keychain in this process are MOCK. No secret is loaded at startup, so
//! a call is not sent. `GET /v1/gateway/log` is the scrubbed outbound log.
//! `GET /v1/gateway/usage` is the provider-reported ledger.

use std::sync::{Mutex, OnceLock};

use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_gateway::{
    Call, CallMode, Gateway, GatewayError, MemoryKeychain, MockProvider, ModelProvider,
    UsageFilter, COST_SOURCE,
};
use serde::Deserialize;
use serde_json::{json, Value};

static GATEWAY: OnceLock<Mutex<Gateway<MockProvider, MemoryKeychain>>> = OnceLock::new();

fn gateway() -> &'static Mutex<Gateway<MockProvider, MemoryKeychain>> {
    GATEWAY.get_or_init(|| {
        let raw = match std::env::var("JARVIS_GATEWAY_CONFIG") {
            Ok(path) if !path.is_empty() => std::fs::read_to_string(&path)
                .unwrap_or_else(|err| panic!("cannot read JARVIS_GATEWAY_CONFIG {path}: {err}")),
            _ => jarvis_gateway::embedded_config().to_owned(),
        };
        let gateway = Gateway::from_config_str(&raw, MockProvider::new(), MemoryKeychain::mock())
            .unwrap_or_else(|err| panic!("gateway config: {err}"));
        Mutex::new(gateway)
    })
}

pub fn router() -> Router {
    let _ = gateway();
    Router::new()
        .route("/v1/gateway", get(get_gateway))
        .route("/v1/gateway/calls", post(post_call))
        .route("/v1/gateway/log", get(get_log))
        .route("/v1/gateway/usage", get(get_usage))
}

async fn get_gateway() -> Response {
    let guard = lock();
    Json(guard.status()).into_response()
}

async fn get_log() -> Response {
    let guard = lock();
    Json(json!({
        "provider": guard.provider().label(),
        "entries": guard.log(),
    }))
    .into_response()
}

async fn get_usage(Query(filter): Query<UsageFilter>) -> Response {
    let guard = lock();
    let total = guard.usage(&filter);
    Json(json!({
        "provider": guard.provider().label(),
        "cost_source": COST_SOURCE,
        "total": total,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct CallBody {
    call_id: String,
    org_id: String,
    project_id: String,
    card_id: String,
    agent_id: String,
    day: String,
    phase: String,
    mode: String,
    #[serde(default)]
    subscription: Option<String>,
    prompt: String,
}

async fn post_call(Json(body): Json<CallBody>) -> Response {
    let mode = match body.mode.as_str() {
        "direct" => CallMode::Direct,
        "cli" => CallMode::Cli,
        other => {
            return json_status(
                StatusCode::BAD_REQUEST,
                json!({
                    "provider": "MOCK",
                    "sent": false,
                    "error": "unknown_mode",
                    "mode": other,
                }),
            );
        }
    };
    let call = Call {
        call_id: body.call_id,
        org_id: body.org_id,
        project_id: body.project_id,
        card_id: body.card_id,
        agent_id: body.agent_id,
        day: body.day,
        phase: body.phase,
        mode,
        subscription: body.subscription,
        prompt: body.prompt,
    };
    let mut guard = lock();
    match guard.execute(call) {
        Ok(outcome) => json_status(
            StatusCode::OK,
            json!({
                "provider": outcome.provider,
                "sent": true,
                "cost_source": outcome.cost_source,
                "call_id": outcome.call_id,
                "phase": outcome.phase,
                "tier": outcome.tier,
                "model": outcome.model,
                "credential_kind": outcome.credential_kind,
                "credential_slot": outcome.credential_slot,
                "text": outcome.text,
                "usage": outcome.usage,
                "needs_you": outcome.needs_you,
            }),
        ),
        Err(err) => error_response(err),
    }
}

fn error_response(err: GatewayError) -> Response {
    let status = match &err {
        GatewayError::CredentialMissing { .. } => StatusCode::FAILED_DEPENDENCY,
        GatewayError::BudgetReached { .. } => StatusCode::CONFLICT,
        GatewayError::Provider(_) => StatusCode::BAD_GATEWAY,
        _ => StatusCode::BAD_REQUEST,
    };
    let mut body = json!({
        "provider": "MOCK",
        "sent": false,
        "error": err.code(),
        "message": err.to_string(),
    });
    match &err {
        GatewayError::CredentialMissing { slot, keychain } => {
            body["slot"] = json!(slot);
            body["keychain"] = json!(keychain);
        }
        GatewayError::BudgetReached { budget, needs_you } => {
            body["budget"] = json!(budget);
            body["needs_you"] = json!(needs_you);
        }
        _ => {}
    }
    json_status(status, body)
}

fn lock() -> std::sync::MutexGuard<'static, Gateway<MockProvider, MemoryKeychain>> {
    gateway()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}
