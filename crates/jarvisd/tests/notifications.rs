//! Notification list is a projection of the event log.
//!
//! Unread is not asserted here: the log has no read bit. The feed says
//! `read_state` is `browser`.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

struct Daemon {
    child: std::process::Child,
    port: u16,
    data: PathBuf,
}

impl Daemon {
    fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let data = std::env::temp_dir().join(format!("jarvis-notify-{port}-{nanos}"));
        let _ = fs::remove_dir_all(&data);
        fs::create_dir_all(&data).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(&data)
            .env("JARVIS_ORG_TOKENS", "dev=amaris")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self { child, port, data };
        daemon.wait_ready();
        daemon
    }

    fn wait_ready(&self) {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if matches!(self.http("GET", "/v1/health", None), Ok((200, _))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("jarvisd did not become ready");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", self.port))
            .map_err(|err| err.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|err| err.to_string())?;
        let body = body.unwrap_or("");
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
            self.port,
            body.len()
        );
        stream
            .write_all(head.as_bytes())
            .map_err(|err| err.to_string())?;
        stream
            .write_all(body.as_bytes())
            .map_err(|err| err.to_string())?;
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .map_err(|err| err.to_string())?;
        let text = String::from_utf8_lossy(&raw);
        let (head, rest) = text
            .split_once("\r\n\r\n")
            .ok_or_else(|| format!("bad response {text}"))?;
        let code = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse().ok())
            .ok_or_else(|| format!("missing status in {head}"))?;
        Ok((code, rest.to_owned()))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.data);
    }
}

fn line(id: &str, card: &str, project: &str, seq: u64, ts: i64, kind: Value) -> String {
    json!({
        "id": id,
        "seq": seq,
        "ts_ms": ts,
        "org_id": "amaris",
        "project_id": project,
        "card_id": card,
        "kind": kind,
    })
    .to_string()
}

fn started(id: &str, card: &str, project: &str, seq: u64, ts: i64) -> String {
    line(
        id,
        card,
        project,
        seq,
        ts,
        json!({
            "type": "agent_started",
            "family": "anthropic",
            "workspace": {"kind": "worktree", "path": "/wt/x"},
            "branch": "jarvis/x"
        }),
    )
}

/// Given stored needs-input and a failed gate, When the list is requested,
/// Then those rows are returned newest first and routine events are absent.
/// The body says the list is the event log and unread is a browser concern.
#[test]
fn list_is_notifying_events_from_the_log_newest_first() {
    let daemon = Daemon::spawn();
    let log = [
        line(
            "n-idea",
            "wait-card",
            "jarvis",
            1,
            1,
            json!({"type": "idea_captured", "title": "Quiet idea"}),
        ),
        line(
            "n-spec",
            "wait-card",
            "jarvis",
            2,
            2,
            json!({"type": "spec_approved", "spec_ref": "openspec/changes/wait", "size": "s"}),
        ),
        line("n-ready", "wait-card", "jarvis", 3, 3, json!({"type": "task_ready"})),
        started("n-start", "wait-card", "jarvis", 4, 4),
        line(
            "n-needs",
            "wait-card",
            "jarvis",
            5,
            40,
            json!({"type": "agent_needs_input", "reason": "permission: run docker compose up"}),
        ),
        line(
            "n-note",
            "wait-card",
            "jarvis",
            6,
            41,
            json!({"type": "blocked", "reason": "no gates configured"}),
        ),
        line(
            "n-idea-g",
            "gate-card",
            "jarvis",
            1,
            10,
            json!({"type": "idea_captured", "title": "Quiet idea"}),
        ),
        line(
            "n-spec-g",
            "gate-card",
            "jarvis",
            2,
            11,
            json!({"type": "spec_approved", "spec_ref": "openspec/changes/gate", "size": "s"}),
        ),
        line(
            "n-ready-g",
            "gate-card",
            "jarvis",
            3,
            12,
            json!({"type": "task_ready"}),
        ),
        started("n-start-g", "gate-card", "jarvis", 4, 13),
        line(
            "n-gate",
            "gate-card",
            "jarvis",
            5,
            50,
            json!({"type": "gate_result", "gate": "cargo test", "passed": false, "evidence": "exit 1"}),
        ),
        line(
            "n-ci",
            "gate-card",
            "jarvis",
            6,
            51,
            json!({"type": "ci_result", "passed": true}),
        ),
    ]
    .join("\n");
    let (status, import_body) = daemon
        .http("POST", "/v1/projects/jarvis/import", Some(&log))
        .expect("import request");
    assert_eq!(status, 200, "{import_body}");

    let (status, raw) = daemon
        .http("GET", "/v1/projects/jarvis/notifications", None)
        .expect("notifications request");
    assert_eq!(status, 200, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["source"], "event_log");
    assert_eq!(body["read_state"], "browser");
    let notes = body["notifications"].as_array().unwrap();
    let ids: Vec<&str> = notes
        .iter()
        .map(|note| note["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["n-gate", "n-needs"]);
    assert_eq!(notes[0]["title"], "Gate failed");
    assert_eq!(notes[0]["detail"], "cargo test: exit 1");
    assert_eq!(notes[0]["tone"], "fail");
    assert_eq!(notes[0]["card_id"], "gate-card");
    assert_eq!(notes[1]["title"], "Needs you");
    assert_eq!(notes[1]["detail"], "permission: run docker compose up");
    assert_eq!(notes[1]["tone"], "action");
    assert_eq!(notes[1]["event_type"], "agent_needs_input");
}

/// Given an event stored for another project, When this project's list is requested,
/// Then that event is absent. An empty project returns an empty event-log feed.
#[test]
fn another_project_and_an_empty_project_do_not_share_the_list() {
    let daemon = Daemon::spawn();
    let log = [
        line(
            "o-idea",
            "other-card",
            "other",
            1,
            1,
            json!({"type": "idea_captured", "title": "Elsewhere"}),
        ),
        line(
            "o-spec",
            "other-card",
            "other",
            2,
            2,
            json!({"type": "spec_approved", "spec_ref": "openspec/changes/other", "size": "s"}),
        ),
        line(
            "o-ready",
            "other-card",
            "other",
            3,
            3,
            json!({"type": "task_ready"}),
        ),
        started("o-start", "other-card", "other", 4, 4),
        line(
            "o-needs",
            "other-card",
            "other",
            5,
            9,
            json!({"type": "agent_needs_input", "reason": "secret other project"}),
        ),
    ]
    .join("\n");
    let (status, import_body) = daemon
        .http("POST", "/v1/projects/other/import", Some(&log))
        .expect("import request");
    assert_eq!(status, 200, "{import_body}");

    let (status, raw) = daemon
        .http("GET", "/v1/projects/jarvis/notifications", None)
        .expect("notifications request");
    assert_eq!(status, 200, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["source"], "event_log");
    assert_eq!(body["notifications"].as_array().unwrap().len(), 0);

    let (status, raw) = daemon
        .http("GET", "/v1/projects/other/notifications", None)
        .expect("other notifications request");
    assert_eq!(status, 200, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap();
    let ids: Vec<&str> = body["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .map(|note| note["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["o-needs"]);
    assert_eq!(body["notifications"][0]["detail"], "secret other project");
}
