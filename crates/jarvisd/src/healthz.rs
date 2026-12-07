//! `GET /healthz` readiness probe.
//!
//! `GET /v1/health` answers as soon as the process is serving. This route
//! answers 200 only when the event log, the enterprise directory, and the
//! memory stub are readable. A failed check is 503. The probe does not create
//! those files.

use std::path::Path;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use rusqlite::{Connection, OpenFlags};

/// One readiness check. `ok` checks omit `detail`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadinessCheck {
    pub name: &'static str,
    pub ok: bool,
    pub detail: Option<String>,
}

impl ReadinessCheck {
    fn ok(name: &'static str) -> Self {
        Self {
            name,
            ok: true,
            detail: None,
        }
    }

    fn fail(name: &'static str, detail: String) -> Self {
        Self {
            name,
            ok: false,
            detail: Some(detail),
        }
    }
}

/// Result of [`readiness`]. `ready` is true only when every check passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readiness {
    pub ready: bool,
    pub checks: Vec<ReadinessCheck>,
}

/// Read this process. Does not create the event log, enterprise directory, or memory stub.
pub fn readiness() -> Readiness {
    from_checks(vec![event_log_check(), enterprise_check(), memory_check()])
}

pub(crate) async fn handle() -> Response {
    render(&readiness())
}

fn from_checks(checks: Vec<ReadinessCheck>) -> Readiness {
    Readiness {
        ready: checks.iter().all(|check| check.ok),
        checks,
    }
}

fn event_log_check() -> ReadinessCheck {
    match crate::board_route::probe_event_log() {
        Ok(()) => ReadinessCheck::ok("event_log"),
        Err(detail) => ReadinessCheck::fail("event_log", detail),
    }
}

fn enterprise_check() -> ReadinessCheck {
    match crate::enterprise::probe() {
        Ok(()) => ReadinessCheck::ok("enterprise"),
        Err(detail) => ReadinessCheck::fail("enterprise", detail),
    }
}

fn memory_check() -> ReadinessCheck {
    let data_dir = match crate::board_route::data_dir() {
        Ok(dir) => dir,
        Err(detail) => return ReadinessCheck::fail("memory", detail),
    };
    match read_memory_stub(&data_dir.join(jarvis_memory::STUB_FILE)) {
        Ok(()) => ReadinessCheck::ok("memory"),
        Err(detail) => ReadinessCheck::fail("memory", detail),
    }
}

/// Read `effect_window` without creating or migrating the file.
fn read_memory_stub(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("memory stub is missing: {}", path.display()));
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| format!("memory stub cannot be read: {err}"))?;
    conn.busy_timeout(Duration::from_millis(200))
        .map_err(|err| format!("memory stub cannot be read: {err}"))?;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM effect_window WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .map_err(|err| format!("memory stub cannot be read: {err}"))?;
    if count != 1 {
        return Err(format!(
            "memory stub has no effect window: {}",
            path.display()
        ));
    }
    Ok(())
}

fn render(report: &Readiness) -> Response {
    let status = if report.ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let mut response = Response::new(Body::from(body(report)));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn body(report: &Readiness) -> String {
    let status = if report.ready { "ok" } else { "not_ready" };
    let ready = if report.ready { "true" } else { "false" };
    let checks = report
        .checks
        .iter()
        .map(check_json)
        .collect::<Vec<_>>()
        .join(",");
    format!(r#"{{"status":"{status}","ready":{ready},"checks":[{checks}]}}"#)
}

fn check_json(check: &ReadinessCheck) -> String {
    let status = if check.ok { "ok" } else { "not_ready" };
    match &check.detail {
        Some(detail) if !check.ok => {
            format!(
                r#"{{"name":"{}","status":"{status}","detail":{}}}"#,
                check.name,
                json_string(detail)
            )
        }
        _ => format!(r#"{{"name":"{}","status":"{status}"}}"#, check.name),
    }
}

fn json_string(value: &str) -> String {
    serde_json::Value::String(value.to_owned()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY_BODY: &str = r#"{"status":"ok","ready":true,"checks":[{"name":"event_log","status":"ok"},{"name":"enterprise","status":"ok"},{"name":"memory","status":"ok"}]}"#;

    #[test]
    fn given_every_check_passes_when_the_probe_is_rendered_then_it_is_200_with_ready_true() {
        let report = from_checks(vec![
            ReadinessCheck::ok("event_log"),
            ReadinessCheck::ok("enterprise"),
            ReadinessCheck::ok("memory"),
        ]);
        assert!(report.ready);
        let response = render(&report);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/json")
        );
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(body(&report), READY_BODY);
        assert!(!READY_BODY.contains("MOCK"));
    }

    #[test]
    fn given_one_required_check_fails_when_the_probe_is_rendered_then_the_status_is_503_and_ready_is_false(
    ) {
        let report = from_checks(vec![
            ReadinessCheck::ok("event_log"),
            ReadinessCheck::fail(
                "enterprise",
                "enterprise directory is missing: /tmp/e".into(),
            ),
            ReadinessCheck::ok("memory"),
        ]);
        assert!(!report.ready);
        assert_eq!(render(&report).status(), StatusCode::SERVICE_UNAVAILABLE);
        let parsed: serde_json::Value = serde_json::from_str(&body(&report)).expect("json");
        assert_eq!(parsed["status"], "not_ready");
        assert_eq!(parsed["ready"], false);
        assert_eq!(parsed["checks"][1]["name"], "enterprise");
        assert_eq!(parsed["checks"][1]["status"], "not_ready");
        assert_eq!(parsed["checks"][0]["status"], "ok");
        assert_eq!(parsed["checks"][2]["status"], "ok");
        assert!(parsed["checks"][0].get("detail").is_none());
    }

    #[test]
    fn given_a_check_detail_contains_a_quote_when_the_body_is_rendered_then_the_detail_is_json_escaped(
    ) {
        let report = from_checks(vec![ReadinessCheck::fail(
            "event_log",
            "say \"no\"\\".to_owned(),
        )]);
        let parsed: serde_json::Value = serde_json::from_str(&body(&report)).expect("json");
        assert_eq!(parsed["checks"][0]["detail"], "say \"no\"\\");
    }

    #[test]
    fn given_the_enterprise_migration_is_below_the_required_version_when_the_check_runs_then_it_is_not_ready(
    ) {
        let err = crate::enterprise::require_migration(0).expect_err("version 0");
        assert_eq!(err, "enterprise migration 0 is below 1");
        assert!(crate::enterprise::require_migration(1).is_ok());
    }

    #[test]
    fn given_the_memory_stub_file_is_missing_when_the_memory_check_runs_then_it_does_not_create_the_file(
    ) {
        let dir = std::env::temp_dir().join(format!(
            "jarvis-healthz-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(jarvis_memory::STUB_FILE);
        let err = read_memory_stub(&path).expect_err("missing stub");
        assert!(err.contains("memory stub is missing"), "{err}");
        assert!(!path.exists(), "readiness probe created {}", path.display());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn given_the_memory_stub_is_not_a_database_when_the_memory_check_runs_then_it_is_not_ready_and_the_file_is_unchanged(
    ) {
        let dir = std::env::temp_dir().join(format!(
            "jarvis-healthz-garbage-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(jarvis_memory::STUB_FILE);
        let garbage = b"not a database";
        std::fs::write(&path, garbage).expect("write garbage");
        let err = read_memory_stub(&path).expect_err("garbage stub");
        assert!(err.contains("memory stub cannot be read"), "{err}");
        assert_eq!(std::fs::read(&path).expect("read back"), garbage);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn given_a_memory_stub_with_an_effect_window_when_the_memory_check_runs_then_it_is_ready() {
        let dir = std::env::temp_dir().join(format!(
            "jarvis-healthz-stub-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(jarvis_memory::STUB_FILE);
        jarvis_memory::StubStore::open(&path).expect("open stub");
        let before = std::fs::metadata(&path).expect("len").len();
        assert!(read_memory_stub(&path).is_ok());
        assert_eq!(std::fs::metadata(&path).expect("len").len(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
