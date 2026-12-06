//! Crash-report bundle export.
//!
//! `GET /v1/orgs/{org_id}/projects/{project_id}/crash-bundle` builds a JSON
//! file from the append-only event log and from daemon crash notes on disk.
//! Adapters do not write the bundle. A crash is a stored `blocked` event whose
//! reason is a non-zero process exit, a signal exit, or a crash word. Any
//! other `blocked` reason stays in the recent-event context and is not listed
//! as a crash. Secret-shaped text is replaced with `[redacted]` before the
//! file is returned. An empty log exports an empty crash list.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::Path as AxumPath;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use jarvis_events::{Envelope, EventKind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::board_route;

pub const BUNDLE_FORMAT: &str = "jarvis.crash_bundle.v1";
const REDACTED: &str = "[redacted]";
const RECENT_LIMIT: usize = 40;
const CRASH_LIMIT: usize = 500;
const NOTE_LIMIT: usize = 20;
const NOTE_DIR: &str = "crash-notes";

const SECRET_KEYS: &[&str] = &[
    "authorization",
    "refresh_token",
    "access_token",
    "client_secret",
    "private_key",
    "api_key",
    "api-key",
    "apikey",
    "password",
    "secret",
    "token",
];

/// One recorded crash, copied from a stored `blocked` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashEntry {
    pub event_id: String,
    pub card_id: String,
    pub seq: u64,
    pub ts_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub kind: String,
    pub reason: String,
}

/// A note the daemon wrote when it caught a panic. `mock` stays false for
/// those files. A file that is not `source: daemon` is left out of the bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonNote {
    pub source: String,
    #[serde(default)]
    pub mock: bool,
    pub ts_ms: i64,
    pub message: String,
    #[serde(default)]
    pub location: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redaction {
    pub applied: bool,
    pub replacement: String,
}

/// Downloadable crash report. `mock` is false: this document is the log, not a sample.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrashBundle {
    pub format: String,
    pub mock: bool,
    pub daemon_version: String,
    pub org_id: String,
    pub project_id: String,
    pub generated_at_ms: i64,
    pub crashes: Vec<CrashEntry>,
    pub crashes_omitted: u64,
    pub recent_events: Vec<Value>,
    pub recent_limit: u32,
    pub daemon_notes: Vec<DaemonNote>,
    pub redaction: Redaction,
}

/// Inputs for [`build_crash_bundle`]. Events outside `org_id` and `project_id` are dropped.
pub struct BundleSource<'a> {
    pub org_id: &'a str,
    pub project_id: &'a str,
    pub daemon_version: &'a str,
    pub generated_at_ms: i64,
    pub events: &'a [Envelope],
    pub notes: &'a [DaemonNote],
}

pub fn router() -> Router {
    Router::new().route(
        "/v1/orgs/{org_id}/projects/{project_id}/crash-bundle",
        get(get_crash_bundle),
    )
}

#[derive(Deserialize)]
struct CrashScope {
    org_id: String,
    project_id: String,
}

async fn get_crash_bundle(AxumPath(scope): AxumPath<CrashScope>) -> Response {
    if let Err(message) = validate_scope(&scope.org_id, &scope.project_id) {
        return json_error(StatusCode::BAD_REQUEST, &message);
    }
    let org_id = scope.org_id;
    let project_id = scope.project_id;
    let built = tokio::task::spawn_blocking(move || assemble(&org_id, &project_id)).await;
    match built {
        Ok(Ok(bundle)) => attachment(&bundle),
        Ok(Err(message)) => {
            eprintln!("crash bundle: {message}");
            json_error(StatusCode::INTERNAL_SERVER_ERROR, "crash bundle failed")
        }
        Err(_) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "crash bundle failed"),
    }
}

fn assemble(org_id: &str, project_id: &str) -> Result<CrashBundle, String> {
    let events = board_route::project_events(org_id, project_id)?;
    let dir = board_route::data_dir()?;
    let notes = read_daemon_notes(&dir)?;
    Ok(build_crash_bundle(BundleSource {
        org_id,
        project_id,
        daemon_version: env!("CARGO_PKG_VERSION"),
        generated_at_ms: now_ms(),
        events: &events,
        notes: &notes,
    }))
}

/// Project the log into a crash report. Does not invent crashes.
pub fn build_crash_bundle(source: BundleSource<'_>) -> CrashBundle {
    let mut scoped: Vec<&Envelope> = source
        .events
        .iter()
        .filter(|event| {
            event.corr.org_id == source.org_id && event.corr.project_id == source.project_id
        })
        .collect();
    scoped.sort_by(|left, right| event_order(left, right));

    let mut crashes: Vec<CrashEntry> = scoped
        .iter()
        .filter_map(|event| crash_entry(event))
        .collect();
    let crashes_omitted = crashes.len().saturating_sub(CRASH_LIMIT) as u64;
    if crashes.len() > CRASH_LIMIT {
        let skip = crashes.len() - CRASH_LIMIT;
        crashes = crashes.split_off(skip);
    }

    let recent_start = scoped.len().saturating_sub(RECENT_LIMIT);
    let mut recent_events = Vec::with_capacity(scoped.len() - recent_start);
    for event in &scoped[recent_start..] {
        let mut value = serde_json::to_value(event).unwrap_or(Value::Null);
        redact_json(&mut value);
        recent_events.push(value);
    }

    let mut daemon_notes: Vec<DaemonNote> = source
        .notes
        .iter()
        .filter(|note| note.source == "daemon")
        .cloned()
        .collect();
    daemon_notes.sort_by(|left, right| {
        left.ts_ms
            .cmp(&right.ts_ms)
            .then(left.message.cmp(&right.message))
    });
    if daemon_notes.len() > NOTE_LIMIT {
        let skip = daemon_notes.len() - NOTE_LIMIT;
        daemon_notes = daemon_notes.split_off(skip);
    }
    for note in &mut daemon_notes {
        note.message = truncate_chars(&redact_text(&note.message), 2000);
        note.location = truncate_chars(&redact_text(&note.location), 500);
    }

    CrashBundle {
        format: BUNDLE_FORMAT.to_owned(),
        mock: false,
        daemon_version: source.daemon_version.to_owned(),
        org_id: source.org_id.to_owned(),
        project_id: source.project_id.to_owned(),
        generated_at_ms: source.generated_at_ms,
        crashes,
        crashes_omitted,
        recent_events,
        recent_limit: u32::try_from(RECENT_LIMIT).unwrap_or(u32::MAX),
        daemon_notes,
        redaction: Redaction {
            applied: true,
            replacement: REDACTED.to_owned(),
        },
    }
}

fn crash_entry(event: &Envelope) -> Option<CrashEntry> {
    let EventKind::Blocked { reason } = &event.kind else {
        return None;
    };
    if !is_crash_reason(reason) {
        return None;
    }
    Some(CrashEntry {
        event_id: event.id.clone(),
        card_id: event.corr.card_id.clone(),
        seq: event.seq,
        ts_ms: event.ts_ms,
        agent_id: event.corr.agent_id.clone(),
        kind: "blocked".to_owned(),
        reason: redact_text(reason),
    })
}

/// `process exit 0` is a clean stop. Every other `process exit` reason, and
/// any reason that uses the word crash, crashed, or crashing, is a crash.
pub fn is_crash_reason(reason: &str) -> bool {
    let trimmed = reason.trim();
    if let Some(rest) = trimmed.strip_prefix("process exit ") {
        let code = rest.split_whitespace().next().unwrap_or("");
        return code != "0";
    }
    trimmed
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|word| {
            let word = word.to_ascii_lowercase();
            word == "crash" || word == "crashed" || word == "crashing"
        })
}

fn event_order(left: &Envelope, right: &Envelope) -> std::cmp::Ordering {
    left.ts_ms
        .cmp(&right.ts_ms)
        .then(left.corr.card_id.cmp(&right.corr.card_id))
        .then(left.seq.cmp(&right.seq))
        .then(left.id.cmp(&right.id))
}

/// Replace secret-shaped text. The surrounding words stay so a crash reason is still readable.
pub fn redact_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut boundary = true;
    while !rest.is_empty() {
        if let Some((keep, secret_len)) = match_secret(rest, boundary) {
            out.push_str(&rest[..keep]);
            out.push_str(REDACTED);
            let consumed = keep + secret_len;
            boundary = false;
            rest = &rest[consumed..];
            continue;
        }
        let ch = rest.chars().next().expect("rest is not empty");
        out.push(ch);
        boundary = !ch.is_ascii_alphanumeric();
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// `(bytes to keep, bytes of secret to replace)`.
fn match_secret(rest: &str, boundary: bool) -> Option<(usize, usize)> {
    if !boundary {
        return None;
    }
    if let Some(span) = assignment_span(rest) {
        return Some(span);
    }
    if let Some(span) = bearer_span(rest) {
        return Some(span);
    }
    sk_span(rest)
}

fn assignment_span(rest: &str) -> Option<(usize, usize)> {
    for key in SECRET_KEYS {
        let matched = rest.len() >= key.len()
            && rest.as_bytes()[..key.len()].eq_ignore_ascii_case(key.as_bytes());
        if !matched {
            continue;
        }
        let after_key = &rest[key.len()..];
        let trimmed = after_key.trim_start_matches([' ', '\t']);
        let spaced = after_key.len() - trimmed.len();
        let mut chars = trimmed.chars();
        let Some(sep) = chars.next() else {
            continue;
        };
        if sep != '=' && sep != ':' {
            continue;
        }
        let after_sep = chars.as_str().trim_start_matches([' ', '\t']);
        let sep_span = trimmed.len() - chars.as_str().len();
        let value_len = secret_value_len(after_sep);
        if value_len == 0 {
            continue;
        }
        let keep = key.len() + spaced + sep_span + (trimmed.len() - sep_span - after_sep.len());
        return Some((keep, value_len));
    }
    None
}

fn secret_value_len(value: &str) -> usize {
    let mut len = 0;
    for ch in value.chars() {
        if ch.is_whitespace() {
            break;
        }
        len += ch.len_utf8();
    }
    len
}

fn bearer_span(rest: &str) -> Option<(usize, usize)> {
    const BEARER: &str = "bearer";
    if rest.len() < BEARER.len() + 2 {
        return None;
    }
    if !rest.as_bytes()[..BEARER.len()].eq_ignore_ascii_case(BEARER.as_bytes()) {
        return None;
    }
    let after = &rest[BEARER.len()..];
    let trimmed = after.trim_start_matches([' ', '\t']);
    if trimmed.len() == after.len() {
        return None;
    }
    let value_len = secret_value_len(trimmed);
    if value_len < 4 {
        return None;
    }
    let keep = rest.len() - trimmed.len();
    Some((keep, value_len))
}

fn sk_span(rest: &str) -> Option<(usize, usize)> {
    const PREFIX: &str = "sk-";
    if !rest.starts_with(PREFIX) {
        return None;
    }
    let tail = &rest[PREFIX.len()..];
    let mut extra = 0;
    for ch in tail.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            extra += ch.len_utf8();
        } else {
            break;
        }
    }
    if extra < 8 {
        return None;
    }
    Some((0, PREFIX.len() + extra))
}

fn redact_json(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if sensitive_key(key) {
                    *child = Value::String(REDACTED.to_owned());
                } else {
                    redact_json(child);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_json(item);
            }
        }
        Value::String(text) => {
            let redacted = redact_text(text);
            if redacted != *text {
                *text = redacted;
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn sensitive_key(key: &str) -> bool {
    let folded = key.to_ascii_lowercase();
    SECRET_KEYS.iter().any(|candidate| folded == *candidate)
}

pub fn validate_scope(org_id: &str, project_id: &str) -> Result<(), String> {
    if !valid_scope_part(org_id) {
        return Err("invalid org_id".to_owned());
    }
    if !valid_scope_part(project_id) {
        return Err("invalid project_id".to_owned());
    }
    Ok(())
}

fn valid_scope_part(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && !value.contains("..")
        && value.len() <= 128
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

/// Write one daemon crash note. The message stored on disk is already redacted.
pub fn write_daemon_note(
    data_dir: &Path,
    message: &str,
    location: &str,
) -> Result<PathBuf, String> {
    let dir = data_dir.join(NOTE_DIR);
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let note = DaemonNote {
        source: "daemon".to_owned(),
        mock: false,
        ts_ms: now_ms(),
        message: truncate_chars(&redact_text(message), 2000),
        location: truncate_chars(&redact_text(location), 500),
    };
    let body = serde_json::to_string_pretty(&note).map_err(|err| err.to_string())?;
    let path = dir.join(format!("{}-{}.json", note.ts_ms, std::process::id()));
    fs::write(&path, body).map_err(|err| err.to_string())?;
    Ok(path)
}

pub fn read_daemon_notes(data_dir: &Path) -> Result<Vec<DaemonNote>, String> {
    let dir = data_dir.join(NOTE_DIR);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(&dir).map_err(|err| err.to_string())?;
    let mut notes = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| err.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(note) = serde_json::from_str::<DaemonNote>(&text) else {
            continue;
        };
        if note.source != "daemon" {
            continue;
        }
        notes.push(note);
    }
    notes.sort_by(|left, right| {
        left.ts_ms
            .cmp(&right.ts_ms)
            .then(left.message.cmp(&right.message))
    });
    if notes.len() > NOTE_LIMIT {
        let skip = notes.len() - NOTE_LIMIT;
        notes = notes.split_off(skip);
    }
    Ok(notes)
}

/// Record a panic note under `data_dir` before the default panic hook runs.
pub fn install_crash_note_hook(data_dir: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = panic_message(info);
        let location = info
            .location()
            .map(|location| {
                format!(
                    "{}:{}:{}",
                    location.file(),
                    location.line(),
                    location.column()
                )
            })
            .unwrap_or_default();
        let _ = write_daemon_note(&data_dir, &message, &location);
        previous(info);
    }));
}

fn panic_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    if let Some(message) = info.payload().downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = info.payload().downcast_ref::<String>() {
        message.clone()
    } else {
        "panic".to_owned()
    }
}

fn attachment(bundle: &CrashBundle) -> Response {
    let body = serde_json::to_vec(bundle).unwrap_or_else(|_| b"{}".to_vec());
    let filename = format!(
        "jarvis-crash-bundle-{}.json",
        safe_filename(&bundle.project_id)
    );
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    let disposition = format!("attachment; filename=\"{filename}\"");
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    response
}

fn safe_filename(project_id: &str) -> String {
    let cleaned: String = project_id
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        .collect();
    if cleaned.is_empty() {
        "project".to_owned()
    } else {
        cleaned
    }
}

fn json_error(status: StatusCode, message: &str) -> Response {
    let mut response = Response::new(Body::from(json!({"error": message}).to_string()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn truncate_chars(input: &str, max: usize) -> String {
    if input.chars().count() <= max {
        input.to_owned()
    } else {
        input.chars().take(max).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_events::{Correlation, EventKind};

    const SECRET_TOKEN: &str = "crash-bundle-test-token";
    const SECRET_SK: &str = "sk-crashbundletestonly0001";

    fn event(
        id: &str,
        org: &str,
        project: &str,
        card: &str,
        seq: u64,
        ts_ms: i64,
        kind: EventKind,
    ) -> Envelope {
        Envelope {
            id: id.to_owned(),
            seq,
            ts_ms,
            corr: Correlation {
                org_id: org.to_owned(),
                project_id: project.to_owned(),
                card_id: card.to_owned(),
                agent_id: Some("agent-1".to_owned()),
                ..Correlation::default()
            },
            kind,
        }
    }

    fn source<'a>(events: &'a [Envelope], notes: &'a [DaemonNote]) -> BundleSource<'a> {
        BundleSource {
            org_id: "amaris",
            project_id: "jarvis",
            daemon_version: "0.1.0-test",
            generated_at_ms: 50,
            events,
            notes,
        }
    }

    #[test]
    fn given_a_blocked_process_exit_when_the_crash_bundle_is_exported_then_it_lists_that_card_seq_timestamp_and_reason(
    ) {
        let events = vec![
            event(
                "idea-1",
                "amaris",
                "jarvis",
                "crash-card",
                1,
                10,
                EventKind::IdeaCaptured {
                    title: "Crash card".into(),
                },
            ),
            event(
                "exit-1",
                "amaris",
                "jarvis",
                "crash-card",
                2,
                20,
                EventKind::Blocked {
                    reason: "process exit 9".into(),
                },
            ),
            event(
                "signal-1",
                "amaris",
                "jarvis",
                "signal-card",
                2,
                30,
                EventKind::Blocked {
                    reason: "process exit signal".into(),
                },
            ),
        ];
        let bundle = build_crash_bundle(source(&events, &[]));
        assert!(!bundle.mock);
        assert_eq!(bundle.format, BUNDLE_FORMAT);
        assert_eq!(bundle.crashes.len(), 2);
        assert_eq!(bundle.crashes[0].event_id, "exit-1");
        assert_eq!(bundle.crashes[0].card_id, "crash-card");
        assert_eq!(bundle.crashes[0].seq, 2);
        assert_eq!(bundle.crashes[0].ts_ms, 20);
        assert_eq!(bundle.crashes[0].agent_id.as_deref(), Some("agent-1"));
        assert_eq!(bundle.crashes[0].kind, "blocked");
        assert_eq!(bundle.crashes[0].reason, "process exit 9");
        assert_eq!(bundle.crashes[1].card_id, "signal-card");
        assert_eq!(bundle.crashes[1].reason, "process exit signal");
        assert_eq!(bundle.crashes_omitted, 0);
    }

    #[test]
    fn given_a_clean_log_when_the_crash_bundle_is_exported_then_crashes_is_empty_and_no_crash_is_invented(
    ) {
        let events = vec![event(
            "idea-1",
            "amaris",
            "jarvis",
            "quiet-card",
            1,
            10,
            EventKind::IdeaCaptured {
                title: "Quiet card".into(),
            },
        )];
        let bundle = build_crash_bundle(source(&events, &[]));
        assert!(bundle.crashes.is_empty());
        assert_eq!(bundle.crashes_omitted, 0);
        assert!(!bundle.mock);
        assert_eq!(bundle.recent_events.len(), 1);
        let rendered = serde_json::to_string(&bundle).expect("bundle json");
        assert!(!rendered.contains("process exit"));
        assert!(!rendered.contains("invented"));
    }

    #[test]
    fn given_a_blocked_reason_that_is_not_a_crash_when_the_crash_bundle_is_exported_then_it_is_not_listed_as_a_crash(
    ) {
        let events = vec![event(
            "blocked-1",
            "amaris",
            "jarvis",
            "quiet-card",
            2,
            15,
            EventKind::Blocked {
                reason: "no gates configured".into(),
            },
        )];
        let bundle = build_crash_bundle(source(&events, &[]));
        assert!(bundle.crashes.is_empty());
        assert!(!is_crash_reason("process exit 0"));
        assert!(is_crash_reason("sidecar crashed"));
    }

    #[test]
    fn given_a_secret_in_an_event_when_the_crash_bundle_is_exported_then_the_secret_is_redacted() {
        let events = vec![
            event(
                "idea-1",
                "amaris",
                "jarvis",
                "crash-card",
                1,
                10,
                EventKind::IdeaCaptured {
                    title: format!("leaked {SECRET_SK}"),
                },
            ),
            event(
                "exit-1",
                "amaris",
                "jarvis",
                "crash-card",
                2,
                20,
                EventKind::Blocked {
                    reason: format!("process exit 1 token={SECRET_TOKEN}"),
                },
            ),
        ];
        let bundle = build_crash_bundle(source(&events, &[]));
        let rendered = serde_json::to_string(&bundle).expect("bundle json");
        assert!(!rendered.contains(SECRET_TOKEN), "token leaked");
        assert!(!rendered.contains(SECRET_SK), "sk token leaked");
        assert!(rendered.contains(REDACTED));
        assert_eq!(bundle.crashes.len(), 1);
        assert_eq!(
            bundle.crashes[0].reason,
            format!("process exit 1 token={REDACTED}")
        );
        assert!(bundle.redaction.applied);
    }

    #[test]
    fn given_events_for_another_org_when_the_crash_bundle_is_exported_then_those_events_are_omitted(
    ) {
        let events = vec![event(
            "other-exit",
            "other-org",
            "jarvis",
            "foreign-card",
            2,
            20,
            EventKind::Blocked {
                reason: "process exit 1".into(),
            },
        )];
        let bundle = build_crash_bundle(source(&events, &[]));
        assert!(bundle.crashes.is_empty());
        assert!(bundle.recent_events.is_empty());
        let rendered = serde_json::to_string(&bundle).expect("bundle json");
        assert!(!rendered.contains("foreign-card"));
        assert!(!rendered.contains("other-exit"));
    }

    #[test]
    fn given_a_daemon_crash_note_when_the_crash_bundle_is_exported_then_the_note_is_included_and_marked_not_mock(
    ) {
        let dir = std::env::temp_dir().join(format!(
            "jarvis-crash-note-{}-{}",
            std::process::id(),
            now_ms()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        let path = write_daemon_note(
            &dir,
            &format!("panic token={SECRET_TOKEN}"),
            "src/main.rs:1:1",
        )
        .expect("write note");
        let stored = fs::read_to_string(&path).expect("read note");
        assert!(!stored.contains(SECRET_TOKEN), "note file kept the token");
        assert!(stored.contains("\"mock\": false"));

        fs::write(
            dir.join("crash-notes").join("stray.json"),
            r#"{"source":"adapter","mock":true,"ts_ms":1,"message":"adapter wrote this","location":""}"#,
        )
        .expect("stray");
        let notes = read_daemon_notes(&dir).expect("read notes");
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].source, "daemon");

        let bundle = build_crash_bundle(source(&[], &notes));
        assert!(!bundle.mock);
        assert_eq!(bundle.daemon_notes.len(), 1);
        assert!(!bundle.daemon_notes[0].mock);
        assert!(bundle.daemon_notes[0].message.contains(REDACTED));
        assert!(!bundle.daemon_notes[0].message.contains(SECRET_TOKEN));
        let _ = fs::remove_dir_all(&dir);
    }
}
