//! `GET /v1/stage2/flags` lists the Stage 2 module switches.
//!
//! Every switch defaults off. `1` marks that one switch on. The body stays a
//! `MOCK` stub either way, and this route does not append to the event log.
//! `JARVIS_STAGE2_ENTERPRISE` does not change `JARVIS_ENTERPRISE_RBAC`.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use jarvis_flags::{
    evaluate, module_by_id, CatalogBody, ModuleFlag, MOCK_LABEL, OFF_ERROR, STUB_NOTE,
    UNKNOWN_ERROR,
};
use serde::Serialize;

pub fn router() -> Router {
    Router::new()
        .route("/v1/stage2/flags", get(list_flags))
        .route("/v1/stage2/flags/{id}", get(get_flag))
}

async fn list_flags() -> Json<CatalogBody> {
    Json(CatalogBody::current())
}

async fn get_flag(Path(id): Path<String>) -> Response {
    let Some(module) = module_by_id(&id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(UnknownBody {
                error: UNKNOWN_ERROR,
                id,
                stub: true,
                label: MOCK_LABEL,
            }),
        )
            .into_response();
    };
    let value = std::env::var(module.env).ok();
    let flag = evaluate(module, value.as_deref());
    if flag.enabled {
        (StatusCode::OK, Json(KnownBody::from_flag(flag, None))).into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(KnownBody::from_flag(flag, Some(OFF_ERROR))),
        )
            .into_response()
    }
}

#[derive(Debug, Serialize)]
struct KnownBody {
    id: &'static str,
    epic: &'static str,
    title: &'static str,
    env: &'static str,
    enabled: bool,
    stub: bool,
    label: &'static str,
    note: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
}

impl KnownBody {
    fn from_flag(flag: ModuleFlag, error: Option<&'static str>) -> Self {
        Self {
            id: flag.id,
            epic: flag.epic,
            title: flag.title,
            env: flag.env,
            enabled: flag.enabled,
            stub: flag.stub,
            label: flag.label,
            note: STUB_NOTE,
            error,
        }
    }
}

#[derive(Debug, Serialize)]
struct UnknownBody {
    error: &'static str,
    id: String,
    stub: bool,
    label: &'static str,
}
