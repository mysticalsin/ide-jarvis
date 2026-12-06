//! `GET /v1/secrets` reports whether the MOCK vault is open.
//!
//! The body is status only. It has no secret names and no secret values.
//! Startup creates `secrets-vault.sqlite` only when `JARVIS_SECRETS_VAULT=1`.

use std::path::Path;

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use jarvis_secrets::{Vault, VaultFlags, VaultStatus, VAULT_FILE};

/// Open the MOCK store when the flag is on. A disabled flag does not create a file.
pub fn install(data_dir: &Path) -> Result<(), String> {
    let flags = VaultFlags::from_env();
    if !flags.enabled {
        return Ok(());
    }
    let path = data_dir.join(VAULT_FILE);
    Vault::open(&path, flags).map_err(|err| err.to_string())?;
    Ok(())
}

pub fn router() -> Router {
    Router::new().route("/v1/secrets", get(get_secrets))
}

async fn get_secrets() -> Response {
    let status = VaultStatus::from_flags(VaultFlags::from_env());
    json_status(StatusCode::OK, status.json())
}

fn json_status(status: StatusCode, body: String) -> Response {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}
