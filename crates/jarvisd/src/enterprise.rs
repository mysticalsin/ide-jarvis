//! `GET /v1/enterprise` reports whether this process is the single-org release.
//!
//! Startup applies the `jarvis-rbac` migration in the data directory. The route
//! does not take an actor from the client. Cross-org and role decisions stay in
//! [`jarvis_rbac::Directory::authorize`] until a later E9 route calls them.
//! Stage 1 event tokens are unchanged.

use std::path::Path;
use std::sync::{Mutex, OnceLock};

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use jarvis_rbac::{Directory, EnterpriseFlags, DEFAULT_ORG_ID};

static DIRECTORY: OnceLock<Mutex<Directory>> = OnceLock::new();

/// Open `enterprise.sqlite` and apply migration 1. A second call is a no-op.
pub fn install(data_dir: &Path) -> Result<(), String> {
    if DIRECTORY.get().is_some() {
        return Ok(());
    }
    let path = data_dir.join(Directory::file_name());
    let directory = Directory::open(&path).map_err(|err| err.to_string())?;
    // A second caller may have installed the directory while this one opened.
    // Dropping the extra connection leaves the first one in place.
    let _ = DIRECTORY.set(Mutex::new(directory));
    Ok(())
}

pub fn router() -> Router {
    Router::new().route("/v1/enterprise", get(get_enterprise))
}

async fn get_enterprise() -> Response {
    let flags = EnterpriseFlags::from_env();
    json_status(StatusCode::OK, status_body(flags, migration_version()))
}

fn migration_version() -> Option<i64> {
    let directory = DIRECTORY.get()?;
    let guard = directory.lock().unwrap_or_else(|err| err.into_inner());
    guard.user_version().ok()
}

/// Key order is fixed. `serde_json`'s map sorts keys, which would make the
/// body depend on the field name rather than this contract.
fn status_body(flags: EnterpriseFlags, migration: Option<i64>) -> String {
    let enabled = if flags.multi_org_rbac {
        "true"
    } else {
        "false"
    };
    let migration = match migration {
        Some(version) => version.to_string(),
        None => "null".to_owned(),
    };
    format!(
        r#"{{"multi_org_rbac":{enabled},"mode":"{}","default_org_id":"{DEFAULT_ORG_ID}","migration":{migration}}}"#,
        flags.mode()
    )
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
