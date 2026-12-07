//! Global search across the board projection and the event log.
//! Each test name states its criterion. Search reads the log; it does not append.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::Value;

struct Daemon {
    child: std::process::Child,
    port: u16,
}

impl Daemon {
    fn spawn(data: &Path) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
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
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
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

fn encode(query: &str) -> String {
    let mut out = String::new();
    for byte in query.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

const JARVIS_LOG: &str = r#"{"id":"s1","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"idea_captured","title":"Fix login form"}}
{"id":"s2","seq":2,"ts_ms":2,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"spec_approved","spec_ref":"openspec/changes/login","size":"s"}}
{"id":"s3","seq":3,"ts_ms":3,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"task_ready"}}
{"id":"s4","seq":4,"ts_ms":4,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"agent_started","family":"anthropic","workspace":{"kind":"worktree","path":"/tmp/wt"},"branch":"jarvis/login-card"}}
{"id":"s5","seq":5,"ts_ms":5,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"agent_needs_input","reason":"token only on the prompt"}}
{"id":"s6","seq":6,"ts_ms":6,"org_id":"amaris","project_id":"jarvis","card_id":"login-card","agent_id":"devon","kind":{"type":"gate_result","gate":"hidden","passed":true,"evidence":"evidence-token-zz9"}}
{"id":"u1","seq":1,"ts_ms":7,"org_id":"amaris","project_id":"jarvis","card_id":"unrelated-card","agent_id":"devon","kind":{"type":"idea_captured","title":"Unrelated notes"}}
"#;

const OTHER_LOG: &str = r#"{"id":"o1","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"other","card_id":"foreign-card","agent_id":"devon","kind":{"type":"idea_captured","title":"Foreign card zeta"}}
"#;

fn load() -> Daemon {
    let dir = std::env::temp_dir().join(format!(
        "jarvis-search-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let daemon = Daemon::spawn(&dir);
    let (status, body) = daemon.http("POST", "/v1/projects/jarvis/import", Some(JARVIS_LOG));
    assert_eq!(status, 200, "{body}");
    let (status, body) = daemon.http("POST", "/v1/projects/other/import", Some(OTHER_LOG));
    assert_eq!(status, 200, "{body}");
    daemon
}

fn search(daemon: &Daemon, path: &str) -> Value {
    let (status, body) = daemon.http("GET", path, None);
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"))
}

fn event_count(daemon: &Daemon) -> usize {
    let (status, body) = daemon.http(
        "GET",
        "/v1/cards/login-card/inspector?project_id=jarvis",
        None,
    );
    assert_eq!(status, 200, "{body}");
    let detail: Value = serde_json::from_str(&body).unwrap();
    detail["events"]
        .as_array()
        .map(|events| events.len())
        .unwrap_or(0)
}

fn hits(body: &Value) -> &[Value] {
    body["hits"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// GET /v1/search returns board hits and event hits from the log for one query.
#[test]
fn get_v1_search_returns_board_hits_and_event_hits_from_the_log() {
    let daemon = load();
    let body = search(
        &daemon,
        &format!("/v1/search?q={}&project=jarvis", encode("Fix login form")),
    );
    let found = hits(&body);
    assert!(found.iter().any(|hit| {
        hit["source"] == "board" && hit["card_id"] == "login-card" && hit["lane"] == "needs_you"
    }));
    assert!(found
        .iter()
        .any(|hit| hit["source"] == "event" && hit["event_id"] == "s1"));
}

/// GET /v1/projects/{id}/search omits other projects.
#[test]
fn get_v1_projects_search_omits_other_projects() {
    let daemon = load();
    let scoped = search(
        &daemon,
        &format!(
            "/v1/projects/jarvis/search?q={}",
            encode("Foreign card zeta")
        ),
    );
    assert!(hits(&scoped).is_empty(), "{scoped}");
    let global = search(
        &daemon,
        &format!("/v1/search?q={}", encode("Foreign card zeta")),
    );
    assert!(hits(&global).iter().any(|hit| {
        hit["project_id"] == "other" && hit["card_id"] == "foreign-card" && hit["source"] == "board"
    }));
}

/// An event field absent from the card is returned as an event hit by the route.
#[test]
fn get_v1_search_returns_an_event_hit_when_the_text_is_only_in_the_log() {
    let daemon = load();
    let body = search(
        &daemon,
        &format!(
            "/v1/projects/jarvis/search?q={}",
            encode("evidence-token-zz9")
        ),
    );
    let found = hits(&body);
    assert_eq!(found.len(), 1, "{body}");
    assert_eq!(found[0]["source"], "event");
    assert_eq!(found[0]["event_id"], "s6");
}

/// A blank query returns no hits from the route.
#[test]
fn get_v1_search_blank_query_returns_no_hits() {
    let daemon = load();
    let body = search(&daemon, "/v1/search?q=%20%20");
    assert!(hits(&body).is_empty(), "{body}");
    assert_eq!(body["truncated"], false);
}

/// Search does not append events.
#[test]
fn search_does_not_append_events() {
    let daemon = load();
    let before = event_count(&daemon);
    let _ = search(
        &daemon,
        &format!("/v1/search?q={}", encode("Fix login form")),
    );
    let _ = search(
        &daemon,
        &format!("/v1/projects/jarvis/search?q={}", encode("Needs you")),
    );
    let _ = search(&daemon, "/v1/search?q=");
    assert_eq!(event_count(&daemon), before);
}
