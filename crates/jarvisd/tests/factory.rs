//! Acceptance tests for US-025. Each test name states its criterion.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

struct Daemon {
    child: std::process::Child,
    port: u16,
}

impl Daemon {
    fn spawn(data: &Path, factory: Option<&Path>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
            .env("JARVIS_ORG_TOKENS", "dev=amaris");
        if let Some(factory) = factory {
            command.env("JARVIS_FACTORY_ROOT", factory);
            command.env("FACTORY_STATE", factory.join("state"));
        }
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self { child, port };
        daemon.wait_ready();
        daemon
    }

    fn wait_ready(&self) {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if http(self.port, "GET", "/v1/health", None).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("jarvisd did not become ready");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        http(self.port, method, path, body).unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|err| err.to_string())?;
    let body = body.unwrap_or("");
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !body.is_empty() {
        head.push_str("Content-Type: application/json\r\n");
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    stream
        .write_all(body.as_bytes())
        .map_err(|err| err.to_string())?;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("bad response {text}"))?;
    let code = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or("missing status")?;
    Ok((code, rest.to_owned()))
}

fn write_factory(root: &Path, version: &str) {
    write_factory_status(root, version, "wanted");
}

fn write_factory_status(root: &Path, version: &str, status: &str) {
    fs::create_dir_all(root.join("code")).unwrap();
    fs::create_dir_all(root.join("state")).unwrap();
    fs::write(
        root.join("code/apps.py"),
        r#"import json, os
from pathlib import Path
STATE = Path(os.environ["FACTORY_STATE"])

def roadmap_items():
    return json.loads((STATE / "items.json").read_text())

def roadmap_update(ticket_id, version, status):
    data = json.loads((STATE / "state.json").read_text())
    data.setdefault("calls", []).append({"id": ticket_id, "version": version, "status": status})
    current = data["versions"].get(ticket_id)
    if version != current:
        (STATE / "state.json").write_text(json.dumps(data))
        return {"ok": False, "error": "changed elsewhere, reload"}
    data["versions"][ticket_id] = version + ".1"
    data.setdefault("statuses", {})[ticket_id] = status
    (STATE / "state.json").write_text(json.dumps(data))
    return {"ok": True, "version": data["versions"][ticket_id]}
"#,
    )
    .unwrap();
    fs::write(
        root.join("state/items.json"),
        json!([{
            "id": "RM-9",
            "title": "Fix login",
            "version": version,
            "status": status,
            "log": ["opened", "noted the repro"]
        }])
        .to_string(),
    )
    .unwrap();
    fs::write(
        root.join("state/state.json"),
        json!({"versions": {"RM-9": version}, "calls": [], "statuses": {}}).to_string(),
    )
    .unwrap();
    fs::write(root.join("RM-9.md"), "original ticket\n").unwrap();
}

fn sync(daemon: &Daemon) -> Value {
    let (status, body) = daemon.http(
        "POST",
        "/v1/factory/sync",
        Some(r#"{"org_id":"amaris","project_id":"jarvis"}"#),
    );
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn board(daemon: &Daemon) -> Value {
    let (status, body) = daemon.http("GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn card_events(daemon: &Daemon) -> Vec<Value> {
    let (status, body) = daemon.http("GET", "/v1/cards/RM-9/inspector?project_id=jarvis", None);
    assert_eq!(status, 200, "{body}");
    let detail: Value = serde_json::from_str(&body).unwrap();
    detail["events"].as_array().cloned().unwrap_or_default()
}

/// A ticket adapter calls the factory's `apps.roadmap_items()` through the Python sidecar and emits `idea_captured` for each new ticket and one event per new log line, with the card id equal to the RM id.
#[test]
fn a_ticket_adapter_calls_roadmap_items_through_the_python_sidecar_and_emits_idea_captured_for_each_new_ticket_and_one_event_per_new_log_line(
) {
    let dir = tempfile();
    let factory = dir.join("factory");
    write_factory(&factory, "v1");
    let daemon = Daemon::spawn(&dir.join("data"), Some(&factory));
    let synced = sync(&daemon);
    assert_eq!(synced["imported"], 4, "{synced}");
    let events = card_events(&daemon);
    assert_eq!(events.len(), 4, "{events:?}");
    assert!(events.iter().all(|event| event["card_id"] == "RM-9"));
    assert_eq!(events[0]["kind"]["type"], "idea_captured");
    assert_eq!(events[0]["kind"]["title"], "Fix login");
    let lines: Vec<&str> = events
        .iter()
        .filter_map(|event| event["kind"]["lesson_id"].as_str())
        .collect();
    assert_eq!(lines, vec!["0:opened", "1:noted the repro"]);
    let observed: Vec<&Value> = events
        .iter()
        .filter(|event| event["kind"]["type"] == "factory_observed")
        .collect();
    assert_eq!(observed.len(), 1, "{events:?}");
    assert_eq!(observed[0]["kind"]["machine"], "ROADMAP");
    assert_eq!(observed[0]["kind"]["state"], "wanted");
    assert!(events
        .iter()
        .all(|event| event["kind"]["type"] != "gate_result"));
    let again = sync(&daemon);
    assert_eq!(
        again["imported"], 0,
        "a second sync must not repeat log lines"
    );
    assert_eq!(card_events(&daemon).len(), 4);
}

/// Status changes made in Jarvis go through `apps.roadmap_update` with the ticket's version token; Jarvis never writes ticket files directly.
#[test]
fn status_changes_go_through_roadmap_update_with_the_version_token_and_jarvis_never_writes_ticket_files(
) {
    let dir = tempfile();
    let factory = dir.join("factory");
    write_factory(&factory, "v1");
    let ticket = fs::read(factory.join("RM-9.md")).unwrap();
    let daemon = Daemon::spawn(&dir.join("data"), Some(&factory));
    sync(&daemon);
    let (status, body) = daemon.http(
        "POST",
        "/v1/factory/tickets/RM-9/status",
        Some(r#"{"org_id":"amaris","project_id":"jarvis","version":"v1","status":"ready"}"#),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(fs::read(factory.join("RM-9.md")).unwrap(), ticket);
    let state: Value =
        serde_json::from_str(&fs::read_to_string(factory.join("state/state.json")).unwrap())
            .unwrap();
    assert_eq!(state["calls"][0]["version"], "v1");
    assert_eq!(state["calls"][0]["status"], "ready");
    assert_eq!(state["statuses"]["RM-9"], "ready");
}

/// Given a stale version token, When Jarvis writes, Then the write is refused, the card shows "changed elsewhere, reload" and no event is emitted.
#[test]
fn given_a_stale_version_token_when_jarvis_writes_then_the_write_is_refused_and_no_event_is_emitted(
) {
    let dir = tempfile();
    let factory = dir.join("factory");
    write_factory(&factory, "v1");
    let daemon = Daemon::spawn(&dir.join("data"), Some(&factory));
    sync(&daemon);
    let before = card_events(&daemon).len();
    let mut state: Value =
        serde_json::from_str(&fs::read_to_string(factory.join("state/state.json")).unwrap())
            .unwrap();
    state["versions"]["RM-9"] = json!("v2");
    fs::write(
        factory.join("state/state.json"),
        serde_json::to_string(&state).unwrap(),
    )
    .unwrap();
    let (status, body) = daemon.http(
        "POST",
        "/v1/factory/tickets/RM-9/status",
        Some(r#"{"org_id":"amaris","project_id":"jarvis","version":"v1","status":"ready"}"#),
    );
    assert_eq!(status, 409, "{body}");
    let payload: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(payload["error"], "changed elsewhere, reload");
    assert_eq!(card_events(&daemon).len(), before);
    let board = board(&daemon);
    let card = board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|lane| lane["cards"].as_array().unwrap().clone())
        .find(|card| card["id"] == "RM-9")
        .unwrap();
    assert_eq!(card["id"], "RM-9");
}

/// When a factory ticket is synced, its ROADMAP status is mapped through lane_for onto the board.
#[test]
fn when_a_factory_ticket_is_synced_its_roadmap_status_is_mapped_through_lane_for_onto_the_board() {
    let dir = tempfile();
    let factory = dir.join("factory");
    write_factory_status(&factory, "v1", "review");
    let daemon = Daemon::spawn(&dir.join("data"), Some(&factory));
    sync(&daemon);
    let events = card_events(&daemon);
    assert!(events.iter().any(|event| {
        event["kind"]["type"] == "factory_observed"
            && event["kind"]["machine"] == "ROADMAP"
            && event["kind"]["state"] == "review"
    }));
    assert!(events.iter().all(
        |event| event["kind"]["type"] != "gate_result" && event["kind"]["type"] != "ci_result"
    ));
    assert!(events
        .iter()
        .all(|event| event["kind"]["type"] != "merge_approved"));
    let board = board(&daemon);
    let card = card_in(&board, "review", "RM-9");
    assert_eq!(card["factory_machine"], "ROADMAP");
    assert_eq!(card["factory_state"], "review");
    assert_eq!(card["factory_lane"], "review");
    assert!(card["ci_passed"].is_null(), "{card}");
    assert!(card["merge_approved_by"].is_null(), "{card}");
    assert_eq!(card["gate_failures"], 0);
}

/// An unmapped factory status does not move the card and does not emit a placement.
#[test]
fn an_unmapped_factory_status_does_not_move_the_card_and_does_not_emit_a_placement() {
    let dir = tempfile();
    let factory = dir.join("factory");
    write_factory_status(&factory, "v1", "wanted");
    let daemon = Daemon::spawn(&dir.join("data"), Some(&factory));
    sync(&daemon);
    let before = card_events(&daemon).len();
    let (status, body) = daemon.http(
        "POST",
        "/v1/factory/tickets/RM-9/status",
        Some(r#"{"org_id":"amaris","project_id":"jarvis","version":"v1","status":"nope"}"#),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(card_events(&daemon).len(), before);
    let board = board(&daemon);
    let card = card_in(&board, "ideas", "RM-9");
    assert_eq!(card["factory_state"], "wanted");
    assert!(card["ci_passed"].is_null());
}

fn card_in<'a>(board: &'a Value, lane: &str, id: &str) -> &'a Value {
    board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|column| column["lane"] == lane)
        .unwrap_or_else(|| panic!("{id} missing lane {lane}: {board}"))["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|card| card["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not in {lane}: {board}"))
}

/// Given the factory checkout is missing, Then the board shows "factory not connected" and keeps Jarvis-native cards working.
#[test]
fn given_the_factory_checkout_is_missing_then_the_board_shows_factory_not_connected_and_keeps_native_cards(
) {
    let dir = tempfile();
    let daemon = Daemon::spawn(&dir.join("data"), None);
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/jarvis/import",
        Some(
            r#"{"id":"e1","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"jarvis","card_id":"native","kind":{"type":"idea_captured","title":"Native idea"}}
"#,
        ),
    );
    assert_eq!(status, 200, "{body}");
    let board = board(&daemon);
    assert_eq!(board["factory_status"], "factory not connected");
    assert!(
        board["factory_tickets"]
            .as_array()
            .expect("tickets")
            .is_empty(),
        "a missing checkout must not look like an empty live roadmap: {board}"
    );
    let canvas = factory(&daemon);
    assert_eq!(canvas["factory_status"], "factory not connected");
    assert_eq!(canvas["source"], "event_log");
    let native = board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|lane| lane["cards"].as_array().unwrap().clone())
        .any(|card| card["id"] == "native" && card["title"] == "Native idea");
    assert!(native, "{board}");
}

/// Given a factory checkout is present and no sync has run, Then the board does not claim "factory not connected".
#[test]
fn given_a_factory_checkout_is_present_and_unsynced_then_the_board_does_not_claim_factory_not_connected(
) {
    let dir = tempfile();
    let factory_root = dir.join("factory");
    write_factory(&factory_root, "v1");
    let daemon = Daemon::spawn(&dir.join("data"), Some(&factory_root));
    let before = board(&daemon);
    assert_eq!(before["factory_status"], "factory not checked");
    assert!(before["factory_tickets"].as_array().unwrap().is_empty());
    assert_eq!(factory(&daemon)["factory_status"], "factory not checked");
    let synced = sync(&daemon);
    assert_eq!(synced["connected"].as_bool(), Some(true));
    let after = board(&daemon);
    assert_eq!(after["factory_status"], "connected");
    assert_eq!(after["factory_tickets"][0]["id"], "RM-9");
    assert_eq!(factory(&daemon)["factory_status"], "connected");
}

fn factory(daemon: &Daemon) -> Value {
    let (status, body) = daemon.http("GET", "/v1/projects/jarvis/factory", None);
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn tempfile() -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-factory-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}
