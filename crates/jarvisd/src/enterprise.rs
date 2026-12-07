//! `GET /v1/enterprise` reports whether this process is the single-org release.
//! `GET /v1/enterprise/audit` lists RBAC audit rows already stored in
//! `enterprise.sqlite`.
//!
//! Startup applies the `jarvis-rbac` migration in the data directory. The routes
//! do not take an actor from the client and do not call
//! [`jarvis_rbac::Directory::authorize`]. The audit route is a read of
//! `audit_entries`. It does not append rows. Cross-org and role decisions stay
//! in `authorize` until a later E9 route calls them. Stage 1 event tokens are
//! unchanged.

use std::path::Path;
use std::sync::{Mutex, OnceLock};

use axum::body::Body;
use axum::extract::Query;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use jarvis_rbac::{
    AuditEntry, Directory, EnterpriseFlags, RbacError, DEFAULT_ORG_ID, MIGRATION_ID,
};
use serde::Deserialize;
use serde::Serialize;

/// On-screen and JSON label. The table is real; this route is the E9 stub view.
const AUDIT_LABEL: &str = "MOCK";

/// What this route is willing to claim. Other security classes stay out until
/// jarvisd writes those rows.
const AUDIT_NOTE: &str = "MOCK. This view lists audit_entries already stored for the org. The daemon seed writes org_created. Role checks stay off on this route. Approval, merge, deploy, secret access, and plugin install rows appear here only after jarvisd stores them.";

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

/// The installed directory is readable and its migration is current.
///
/// A missing database file stays missing. This does not open or create one.
pub(crate) fn probe() -> Result<(), String> {
    let directory = DIRECTORY
        .get()
        .ok_or_else(|| "enterprise directory was not initialized".to_owned())?;
    let data_dir = crate::board_route::data_dir()?;
    let path = data_dir.join(Directory::file_name());
    if !path.is_file() {
        return Err(format!(
            "enterprise directory is missing: {}",
            path.display()
        ));
    }
    let guard = directory.lock().unwrap_or_else(|err| err.into_inner());
    let version = guard.user_version().map_err(|err| err.to_string())?;
    require_migration(version)
}

pub(crate) fn require_migration(version: i64) -> Result<(), String> {
    if version < MIGRATION_ID {
        return Err(format!(
            "enterprise migration {version} is below {MIGRATION_ID}"
        ));
    }
    Ok(())
}

pub fn router() -> Router {
    Router::new()
        .route("/v1/enterprise", get(get_enterprise))
        .route("/v1/enterprise/audit", get(get_audit))
}

/// Failure from the process-wide enterprise directory.
pub(crate) enum DirectoryError {
    /// [`install`] has not run.
    Unavailable,
    /// The directory rejected the call.
    Failed(RbacError),
}

/// Run `f` on the directory opened at startup.
pub(crate) fn with_directory<T>(
    f: impl FnOnce(&Directory) -> Result<T, RbacError>,
) -> Result<T, DirectoryError> {
    let Some(directory) = DIRECTORY.get() else {
        return Err(DirectoryError::Unavailable);
    };
    let guard = directory.lock().unwrap_or_else(|err| err.into_inner());
    f(&guard).map_err(DirectoryError::Failed)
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

#[derive(Deserialize, Default)]
struct AuditQuery {
    #[serde(default)]
    org_id: Option<String>,
}

#[derive(Serialize)]
struct AuditBody {
    label: &'static str,
    source: &'static str,
    coverage: &'static str,
    checks_applied: bool,
    multi_org_rbac: bool,
    org_id: String,
    note: &'static str,
    entries: Vec<AuditRow>,
}

#[derive(Serialize)]
struct AuditRow {
    id: String,
    org_id: String,
    ts_ms: i64,
    actor_kind: String,
    actor_id: String,
    action: String,
    body: String,
}

/// Read stored `audit_entries` for one org.
///
/// With the enterprise flag unset, any org other than `local` is 404. With the
/// flag set, an org id that is not in the directory is 404. The handler never
/// inserts a row.
async fn get_audit(Query(query): Query<AuditQuery>) -> Response {
    let flags = EnterpriseFlags::from_env();
    let org_id = query
        .org_id
        .as_deref()
        .map(str::trim)
        .filter(|org_id| !org_id.is_empty())
        .unwrap_or(DEFAULT_ORG_ID);
    if !flags.multi_org_rbac && org_id != DEFAULT_ORG_ID {
        return not_found();
    }
    let Some(directory) = DIRECTORY.get() else {
        return json_status(
            StatusCode::SERVICE_UNAVAILABLE,
            r#"{"error":"enterprise directory is not open"}"#.to_owned(),
        );
    };
    let guard = directory.lock().unwrap_or_else(|err| err.into_inner());
    if flags.multi_org_rbac {
        match guard.org_ids() {
            Ok(ids) if ids.iter().any(|id| id == org_id) => {}
            Ok(_) => return not_found(),
            Err(err) => {
                return json_status(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!(r#"{{"error":"{}"}}"#, json_escape(&err.to_string())),
                );
            }
        }
    }
    match guard.audit_entries(org_id) {
        Ok(entries) => match serde_json::to_string(&audit_body(flags, org_id, &entries)) {
            Ok(body) => json_status(StatusCode::OK, body),
            Err(err) => json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!(r#"{{"error":"{}"}}"#, json_escape(&err.to_string())),
            ),
        },
        Err(err) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(r#"{{"error":"{}"}}"#, json_escape(&err.to_string())),
        ),
    }
}

fn audit_body(flags: EnterpriseFlags, org_id: &str, entries: &[AuditEntry]) -> AuditBody {
    AuditBody {
        label: AUDIT_LABEL,
        source: "audit_entries",
        coverage: "stored_rows_only",
        checks_applied: false,
        multi_org_rbac: flags.multi_org_rbac,
        org_id: org_id.to_owned(),
        note: AUDIT_NOTE,
        entries: entries
            .iter()
            .map(|entry| AuditRow {
                id: entry.id.clone(),
                org_id: entry.org_id.clone(),
                ts_ms: entry.ts_ms,
                actor_kind: entry.actor_kind.clone(),
                actor_id: entry.actor_id.clone(),
                action: entry.action.clone(),
                body: entry.body.clone(),
            })
            .collect(),
    }
}

fn not_found() -> Response {
    json_status(StatusCode::NOT_FOUND, r#"{"error":"not_found"}"#.to_owned())
}

fn json_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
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
