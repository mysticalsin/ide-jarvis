//! Read factory roadmap tickets through the Python sidecar.
//!
//! The checkout is `JARVIS_FACTORY_ROOT`. This module never opens `RM-*.md`
//! files. New tickets become `idea_captured`. Each new log line becomes one
//! `lesson_captured` on that same card (the contract has no log-line kind, and
//! this one appends without moving an idea). Status writes call
//! `apps.roadmap_update` with the version token.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use jarvis_board::factory::lane_for;
use jarvis_events::EventKind;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::board_route;

const DISCONNECTED: &str = "factory not connected";

static STATUS: Mutex<String> = Mutex::new(String::new());
static TICKETS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

pub fn tickets() -> Vec<Value> {
    TICKETS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

pub fn status_label() -> String {
    let guard = STATUS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !guard.is_empty() {
        return guard.clone();
    }
    // No sync has run. A missing checkout is a fact. A checkout that is
    // present has not been read yet, so it is not "factory not connected".
    if checkout_present() {
        "factory not checked".to_owned()
    } else {
        DISCONNECTED.to_owned()
    }
}

fn checkout_present() -> bool {
    let Ok(root) = std::env::var("JARVIS_FACTORY_ROOT") else {
        return false;
    };
    let root = std::path::Path::new(root.trim());
    if root.as_os_str().is_empty() {
        return false;
    }
    root.is_dir() && (root.join("code").join("apps.py").is_file() || root.join("apps.py").is_file())
}

fn set_status(label: &str) {
    *STATUS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = label.to_owned();
    if label == DISCONNECTED {
        *TICKETS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Vec::new();
    }
}

pub fn router() -> Router {
    Router::new()
        .route("/v1/factory/sync", post(sync))
        .route("/v1/factory/tickets/{id}/status", post(update_status))
}

#[derive(Deserialize)]
struct Scope {
    org_id: String,
    project_id: String,
}

#[derive(Deserialize)]
struct StatusBody {
    org_id: String,
    project_id: String,
    version: String,
    status: String,
}

async fn sync(Json(scope): Json<Scope>) -> axum::response::Response {
    let outcome =
        tokio::task::spawn_blocking(move || sync_blocking(&scope.org_id, &scope.project_id)).await;
    match outcome {
        Ok(Ok(body)) => json_status(StatusCode::OK, body),
        Ok(Err(message)) => json_status(StatusCode::BAD_GATEWAY, json!({"error": message})),
        Err(err) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": err.to_string()}),
        ),
    }
}

async fn update_status(
    Path(ticket_id): Path<String>,
    Json(body): Json<StatusBody>,
) -> axum::response::Response {
    let command = json!({
        "cmd": "update",
        "id": &ticket_id,
        "version": &body.version,
        "status": &body.status,
    });
    let result = tokio::task::spawn_blocking(move || call_sidecar(&command)).await;
    let payload = match result {
        Ok(Ok(payload)) => payload,
        Ok(Err(message)) => {
            return json_status(StatusCode::BAD_GATEWAY, json!({"error": message}));
        }
        Err(err) => {
            return json_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": err.to_string()}),
            );
        }
    };
    if payload.get("connected") != Some(&Value::Bool(true)) {
        set_status(DISCONNECTED);
        return json_status(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error": DISCONNECTED}),
        );
    }
    if payload.get("ok") != Some(&Value::Bool(true)) {
        let error = payload
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("changed elsewhere, reload");
        return json_status(StatusCode::CONFLICT, json!({"error": error}));
    }
    let _ = observe_roadmap(&body.org_id, &body.project_id, &ticket_id, &body.status);
    json_status(StatusCode::OK, json!({"ok": true}))
}

fn sync_blocking(org_id: &str, project_id: &str) -> Result<Value, String> {
    let payload = call_sidecar(&json!({"cmd": "items"}))?;
    if payload.get("connected") != Some(&Value::Bool(true)) {
        set_status(DISCONNECTED);
        return Ok(json!({"connected": false, "error": DISCONNECTED, "imported": 0}));
    }
    let items = payload
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut imported = 0usize;
    for item in &items {
        imported += import_item(org_id, project_id, item)?;
    }
    let remembered = items
        .iter()
        .filter_map(|item| {
            Some(json!({
                "id": item.get("id")?.as_str()?,
                "version": item.get("version").and_then(Value::as_str).unwrap_or(""),
                "status": item.get("status").and_then(Value::as_str).unwrap_or(""),
            }))
        })
        .collect();
    *TICKETS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = remembered;
    set_status("connected");
    Ok(json!({"connected": true, "imported": imported}))
}

fn import_item(org_id: &str, project_id: &str, item: &Value) -> Result<usize, String> {
    let Some(card_id) = item.get("id").and_then(Value::as_str) else {
        return Ok(0);
    };
    let title = item.get("title").and_then(Value::as_str).unwrap_or(card_id);
    let log = item.get("log").and_then(Value::as_array);
    let existing = board_route::card_events(card_id)?;
    let mut count = 0usize;
    let has_idea = existing
        .iter()
        .any(|event| matches!(event.kind, EventKind::IdeaCaptured { .. }));
    if !has_idea {
        board_route::append_assigned_kind(
            org_id,
            project_id,
            card_id,
            EventKind::IdeaCaptured {
                title: title.to_owned(),
            },
        )?;
        count += 1;
    }
    let seen = existing
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::LessonCaptured { lesson_id } => Some(lesson_id.clone()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    if let Some(log) = log {
        for (index, line) in log.iter().enumerate() {
            let Some(text) = line.as_str() else {
                continue;
            };
            let lesson_id = format!("{index}:{text}");
            if seen.contains(&lesson_id) {
                continue;
            }
            board_route::append_assigned_kind(
                org_id,
                project_id,
                card_id,
                EventKind::LessonCaptured { lesson_id },
            )?;
            count += 1;
        }
    }
    if let Some(status) = item.get("status").and_then(Value::as_str) {
        if observe_roadmap(org_id, project_id, card_id, status) {
            count += 1;
        }
    }
    Ok(count)
}

/// Record a ROADMAP state the factory already reported.
///
/// Unmapped statuses are ignored. The placement does not invent a gate pass,
/// a green CI result, or a merge approval.
fn observe_roadmap(org_id: &str, project_id: &str, card_id: &str, status: &str) -> bool {
    if lane_for("ROADMAP", status).is_none() {
        return false;
    }
    let events = match board_route::card_events(card_id) {
        Ok(events) => events,
        Err(_) => return false,
    };
    let has_idea = events
        .iter()
        .any(|event| matches!(event.kind, EventKind::IdeaCaptured { .. }));
    if !has_idea {
        return false;
    }
    let latest = events.iter().rev().find_map(|event| match &event.kind {
        EventKind::FactoryObserved { machine, state } => Some((machine.as_str(), state.as_str())),
        _ => None,
    });
    if latest == Some(("ROADMAP", status)) {
        return false;
    }
    board_route::append_assigned_kind(
        org_id,
        project_id,
        card_id,
        EventKind::FactoryObserved {
            machine: "ROADMAP".into(),
            state: status.to_owned(),
        },
    )
    .is_ok()
}

fn call_sidecar(command: &Value) -> Result<Value, String> {
    let mut child = Command::new(python_program());
    child.arg(server_path());
    if let Some(root) = std::env::var_os("JARVIS_FACTORY_ROOT") {
        child.env("JARVIS_FACTORY_ROOT", root);
    }
    child
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = child.spawn().map_err(|err| err.to_string())?;
    let stdin = child.stdin.take().ok_or("factory sidecar has no stdin")?;
    let payload = serde_json::to_vec(command).map_err(|err| err.to_string())?;
    std::thread::spawn(move || {
        use std::io::Write;
        let mut stdin = stdin;
        let _ = stdin.write_all(&payload);
    });
    let finished = wait_child(&mut child, Duration::from_secs(5))?;
    if !finished.status.success() && finished.stdout.is_empty() {
        let err = String::from_utf8_lossy(&finished.stderr);
        return Err(if err.trim().is_empty() {
            DISCONNECTED.to_owned()
        } else {
            err.trim().to_owned()
        });
    }
    let text = String::from_utf8_lossy(&finished.stdout);
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    serde_json::from_str(line).map_err(|err| format!("{err}: {line}"))
}

struct Finished {
    status: std::process::ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn wait_child(child: &mut std::process::Child, limit: Duration) -> Result<Finished, String> {
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|err| err.to_string())? {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            if let Some(mut pipe) = child.stdout.take() {
                use std::io::Read;
                let _ = pipe.read_to_end(&mut stdout);
            }
            if let Some(mut pipe) = child.stderr.take() {
                use std::io::Read;
                let _ = pipe.read_to_end(&mut stderr);
            }
            return Ok(Finished {
                status,
                stdout,
                stderr,
            });
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            return Err("factory sidecar timed out".to_owned());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn python_program() -> String {
    std::env::var("JARVIS_FACTORY_PYTHON").unwrap_or_else(|_| "python3".to_owned())
}

fn server_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sidecars/factory/server")
}

fn json_status(status: StatusCode, body: Value) -> axum::response::Response {
    let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
    axum::response::Response::builder()
        .status(status)
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|_| axum::response::Response::new(axum::body::Body::empty()))
}
