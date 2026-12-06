//! `POST /v1/projects/{id}/telemetry/usage`
//!
//! The route is available only while `JARVIS_COST_TELEMETRY=1`. It maps a
//! sample labeled `MOCK` onto `usage_recorded`. It does not call a provider.

use axum::extract::Path;
use axum::http::{header, HeaderValue, StatusCode};
use axum::routing::post;
use axum::Json;
use jarvis_events::{
    collect_usage, UsageCollectError, UsageSample, COST_TELEMETRY_ENV, MOCK_LABEL,
};
use serde::Deserialize;

use crate::board_route::{self, MappedAppendError};

pub fn router() -> axum::Router {
    axum::Router::new().route("/v1/projects/{id}/telemetry/usage", post(post_usage))
}

#[derive(Deserialize)]
struct UsageBody {
    label: String,
    call_id: String,
    org_id: String,
    card_id: String,
    #[serde(default)]
    agent_id: Option<String>,
    #[serde(default)]
    model: String,
    input_tokens: u64,
    output_tokens: u64,
    cost_micro_usd: u64,
}

async fn post_usage(
    Path(project_id): Path<String>,
    Json(body): Json<UsageBody>,
) -> axum::response::Response {
    if project_id.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "project id is empty");
    }
    let UsageBody {
        label,
        call_id,
        org_id,
        card_id,
        agent_id,
        model,
        input_tokens,
        output_tokens,
        cost_micro_usd,
    } = body;
    let agent_id = agent_id.filter(|id| !id.trim().is_empty());
    let sample = UsageSample {
        label,
        call_id,
        card_id,
        org_id,
        model,
        input_tokens,
        output_tokens,
        cost_micro_usd,
    };
    let flag = std::env::var(COST_TELEMETRY_ENV).ok();
    let kind = match collect_usage(flag.as_deref(), &sample) {
        Ok(kind) => kind,
        Err(UsageCollectError::FlagOff) => {
            return json_error(StatusCode::NOT_FOUND, "cost telemetry flag is off");
        }
        Err(UsageCollectError::MockLabelRequired) => {
            return json_error(StatusCode::UNPROCESSABLE_ENTITY, "usage label must be MOCK");
        }
        Err(UsageCollectError::EmptyCallId) => {
            return json_error(StatusCode::BAD_REQUEST, "call_id is empty");
        }
        Err(UsageCollectError::EmptyCardId) => {
            return json_error(StatusCode::BAD_REQUEST, "card_id is empty");
        }
        Err(UsageCollectError::EmptyOrgId) => {
            return json_error(StatusCode::BAD_REQUEST, "org_id is empty");
        }
    };
    match board_route::append_mapped_event(
        &sample.org_id,
        &project_id,
        &sample.card_id,
        agent_id,
        kind,
    ) {
        Ok(event) => json_status(
            StatusCode::CREATED,
            serde_json::json!({
                "id": event.id,
                "card_id": event.corr.card_id,
                "type": "usage_recorded",
                "label": MOCK_LABEL,
            }),
        ),
        Err(MappedAppendError::Rejected(rejection)) => {
            json_error(StatusCode::CONFLICT, format!("{rejection:?}"))
        }
        Err(MappedAppendError::Store(message) | MappedAppendError::Unavailable(message)) => {
            json_error(StatusCode::INTERNAL_SERVER_ERROR, message)
        }
    }
}

fn json_error(status: StatusCode, message: impl Into<String>) -> axum::response::Response {
    json_status(status, serde_json::json!({ "error": message.into() }))
}

fn json_status(status: StatusCode, body: serde_json::Value) -> axum::response::Response {
    let bytes = serde_json::to_vec(&body).expect("response json");
    let mut response = axum::response::Response::new(axum::body::Body::from(bytes));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}
