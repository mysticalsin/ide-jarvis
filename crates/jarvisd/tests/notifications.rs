//! Notification center stub.
//!
//! The list is the event-log projection. Dismiss answers 501 and leaves the
//! log's event count unchanged.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::Value;

struct Daemon {
    child: std::process::Child,
    port: u16,
}

impl Daemon {
    fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(std::env::temp_dir().join(format!("jarvis-notifications-{port}")))
            .env("JARVIS_ORG_TOKENS", "dev=amaris")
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

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
        let (code, text) = http(self.port, method, path, body).unwrap();
        let value = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or_else(|err| panic!("{err}: {text}"))
        };
        (code, value)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    let mut stream =
        std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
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

fn log() -> String {
    [
        r#"{"id":"e1","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"jarvis","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"idea_captured","title":"PTY pool"}}"#,
        r#"{"id":"e2","seq":2,"ts_ms":2,"org_id":"amaris","project_id":"jarvis","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"spec_approved","spec_ref":"openspec/changes/pty-pool","size":"m"}}"#,
        r#"{"id":"e3","seq":3,"ts_ms":3,"org_id":"amaris","project_id":"jarvis","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"task_ready"}}"#,
        r#"{"id":"e4","seq":4,"ts_ms":4,"org_id":"amaris","project_id":"jarvis","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_started","family":"anthropic","workspace":{"kind":"worktree","path":"/wt/x"},"branch":"jarvis/x"}}"#,
        r#"{"id":"e84","seq":5,"ts_ms":60600000,"org_id":"amaris","project_id":"jarvis","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_needs_input","reason":"permission: run docker compose up"}}"#,
    ]
    .join("\n")
}

/// Dismiss is a stub: 501, voice stays off, and the projection's event count does not change.
#[test]
fn dismiss_does_not_write_the_event_log() {
    let daemon = Daemon::spawn();
    let (code, imported) = daemon.http("POST", "/v1/projects/jarvis/import", Some(&log()));
    assert_eq!(code, 200, "{imported}");
    assert_eq!(imported["stored"], 5);

    let (code, before) = daemon.http("GET", "/v1/projects/jarvis/notifications", None);
    assert_eq!(code, 200, "{before}");
    assert_eq!(before["status"], "stub");
    assert_eq!(before["voice"], "off");
    assert_eq!(before["spoken"], false);
    assert_eq!(before["event_count"], 5);
    assert_eq!(before["notifications"].as_array().unwrap().len(), 1);
    assert_eq!(
        before["notifications"][0]["sentence"],
        "PTY pool needs you: devon-2 asks permission: run docker compose up."
    );
    let id = before["notifications"][0]["id"].as_str().unwrap();

    let (code, dismissed) = daemon.http(
        "POST",
        &format!("/v1/projects/jarvis/notifications/{id}/dismiss"),
        None,
    );
    assert_eq!(code, 501, "{dismissed}");
    assert_eq!(dismissed["status"], "stub");
    assert_eq!(dismissed["voice"], "off");
    assert_eq!(dismissed["spoken"], false);
    assert_eq!(dismissed["error"], "dismiss does not write the event log");

    let (code, after) = daemon.http("GET", "/v1/projects/jarvis/notifications", None);
    assert_eq!(code, 200, "{after}");
    assert_eq!(after["event_count"], before["event_count"]);
    assert_eq!(after["notifications"], before["notifications"]);
}
