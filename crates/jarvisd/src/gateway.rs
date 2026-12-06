//! Model gateway routes.
//!
//! `GET /v1/gateway` reports the loaded policy. `POST /v1/gateway/calls` runs
//! that policy through [`jarvis_gateway::Gateway::execute`]. The provider in
//! this process is MOCK. The keychain is the OS store ([`jarvis_gateway::OsKeychain`]),
//! not the in-memory MOCK. No secret is loaded at startup, so a call is not
//! sent until one has been stored in that keychain. `GET /v1/gateway/log` is
//! the scrubbed outbound log. `GET /v1/gateway/usage` is the provider-reported
//! ledger.
//!
//! When a call reaches a budget, this module appends `agent_needs_input` for
//! each affected card that is in Working, Review, or QA. The board moves those
//! cards to Needs you. The gateway crate does not write the event log.

use std::sync::{Mutex, OnceLock};

use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use jarvis_board::Lane;
use jarvis_events::{Envelope, EventKind};
use jarvis_gateway::{
    Call, CallMode, Gateway, GatewayError, MockProvider, ModelProvider, NeedsYou, OsKeychain,
    UsageFilter, COST_SOURCE,
};
use serde::Deserialize;
use serde_json::{json, Value};

static GATEWAY: OnceLock<Mutex<Gateway<MockProvider, OsKeychain>>> = OnceLock::new();

fn gateway() -> &'static Mutex<Gateway<MockProvider, OsKeychain>> {
    GATEWAY.get_or_init(|| {
        let raw = match std::env::var("JARVIS_GATEWAY_CONFIG") {
            Ok(path) if !path.is_empty() => std::fs::read_to_string(&path)
                .unwrap_or_else(|err| panic!("cannot read JARVIS_GATEWAY_CONFIG {path}: {err}")),
            _ => jarvis_gateway::embedded_config().to_owned(),
        };
        let gateway = Gateway::from_config_str(&raw, mock_provider(), OsKeychain::open())
            .unwrap_or_else(|err| panic!("gateway config: {err}"));
        Mutex::new(gateway)
    })
}

/// `JARVIS_GATEWAY_MOCK_USD_MICROS` sets the cost of an unscripted MOCK reply.
/// Unset or unparsable means zero. This does not apply to a real provider.
fn mock_provider() -> MockProvider {
    match std::env::var("JARVIS_GATEWAY_MOCK_USD_MICROS") {
        Ok(raw) => match raw.parse::<u64>() {
            Ok(usd_micros) => MockProvider::with_default_usd_micros(usd_micros),
            Err(_) => MockProvider::new(),
        },
        Err(_) => MockProvider::new(),
    }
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
    let org_id = body.org_id.clone();
    let project_id = body.project_id.clone();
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
    let executed = {
        let mut guard = lock();
        guard.execute(call)
    };
    match executed {
        Ok(outcome) => {
            let events = match record_budget(&org_id, &project_id, &outcome.needs_you) {
                Ok(events) => events,
                Err(err) => return event_log_error(&err),
            };
            json_status(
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
                    "events": events,
                }),
            )
        }
        Err(GatewayError::BudgetReached { budget, needs_you }) => {
            let events = match record_budget(&org_id, &project_id, &needs_you) {
                Ok(events) => events,
                Err(err) => return event_log_error(&err),
            };
            json_status(
                StatusCode::CONFLICT,
                json!({
                    "provider": "MOCK",
                    "sent": false,
                    "error": "budget_reached",
                    "message": format!("budget reached: {budget}"),
                    "budget": budget,
                    "needs_you": needs_you,
                    "events": events,
                }),
            )
        }
        Err(err) => error_response(err),
    }
}

/// Append one `agent_needs_input` per card that can legally enter Needs you.
///
/// Cards already in Needs you are left as they are. A card the board has never
/// seen is not invented. A card in Working, Review, or QA must be stored and
/// moved; a failure there is returned to the caller.
fn record_budget(org_id: &str, project_id: &str, items: &[NeedsYou]) -> Result<Vec<Value>, String> {
    let mut stored = Vec::new();
    for item in items {
        let Some(view) = crate::board_route::card_view(project_id, &item.card_id)? else {
            continue;
        };
        if !matches!(view.lane, Lane::Working | Lane::Review | Lane::Qa) {
            continue;
        }
        let event = crate::board_route::append_kind(
            "gateway",
            org_id,
            project_id,
            &item.card_id,
            EventKind::AgentNeedsInput {
                reason: item.reason.clone(),
            },
        )?;
        stored.push(event_value(&event));
    }
    Ok(stored)
}

fn event_value(event: &Envelope) -> Value {
    serde_json::to_value(event).unwrap_or_else(|_| json!({ "id": event.id }))
}

fn event_log_error(err: &str) -> Response {
    json_status(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({
            "provider": "MOCK",
            "sent": false,
            "error": "event_log",
            "message": err,
        }),
    )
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
    if let GatewayError::CredentialMissing { slot, keychain } = &err {
        body["slot"] = json!(slot);
        body["keychain"] = json!(keychain);
    }
    json_status(status, body)
}

fn lock() -> std::sync::MutexGuard<'static, Gateway<MockProvider, OsKeychain>> {
    gateway()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}
