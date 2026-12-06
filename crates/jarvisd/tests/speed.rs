//! HTTP checks for the jarvisd performance budgets.
//!
//! The fresh daemon has no samples. Posting a sample does not append an event.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use jarvis_store::EventStore;
use serde_json::{json, Value};

struct Daemon {
    child: std::process::Child,
    port: u16,
    data_dir: std::path::PathBuf,
}

impl Daemon {
    fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let data_dir = std::env::temp_dir().join(format!("jarvis-speed-{port}"));
        let _ = std::fs::remove_dir_all(&data_dir);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(&data_dir)
            .env("JARVIS_ORG_TOKENS", "dev=amaris")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self {
            child,
            port,
            data_dir,
        };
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

    fn event_cards(&self) -> Vec<String> {
        let store = EventStore::open(self.data_dir.join("events.sqlite")).expect("open log");
        store.card_ids().expect("card ids")
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.data_dir);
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

/// GET /v1/speed/budgets on a fresh daemon is not cleared and does not say PASS.
#[test]
fn get_v1_speed_budgets_on_a_fresh_daemon_is_not_cleared() {
    let daemon = Daemon::spawn();
    let (code, body) = daemon.http("GET", "/v1/speed/budgets", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["cleared"], false);
    assert_eq!(body["source"], "docs/pack/RUST_AND_SPEED.md");
    let budgets = body["budgets"].as_array().expect("budgets");
    assert_eq!(budgets.len(), 6);
    assert!(budgets
        .iter()
        .all(|budget| budget["verdict"] == "not_measured"));
    let text = body.to_string();
    assert!(!text.contains("PASS"), "{text}");

    let (code, checks) = daemon.http("GET", "/v1/speed/checks", None);
    assert_eq!(code, 200, "{checks}");
    assert_eq!(checks, body);
    assert!(daemon.event_cards().is_empty());
}

/// POST /v1/speed/samples records one check and still does not clear the suite or the event log.
#[test]
fn post_v1_speed_samples_records_a_check_without_clearing_the_suite_or_appending_an_event() {
    let daemon = Daemon::spawn();
    let sample = json!({
        "id": "event_log_board_p95",
        "agent_count": 20,
        "update_ms": [10, 12, 11],
        "verdict": "within_budget"
    })
    .to_string();
    let (code, body) = daemon.http("POST", "/v1/speed/samples", Some(&sample));
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["cleared"], false);
    assert_eq!(body["check"]["id"], "event_log_board_p95");
    assert_eq!(body["check"]["verdict"], "within_budget");
    assert_eq!(
        body["check"]["detail"],
        "recorded p95 is 12 ms at 20 agents; target is < 250 ms"
    );
    assert!(!body.to_string().contains("PASS"));

    let (code, report) = daemon.http("GET", "/v1/speed/budgets", None);
    assert_eq!(code, 200, "{report}");
    assert_eq!(report["cleared"], false);
    let budgets = report["budgets"].as_array().unwrap();
    let board = budgets
        .iter()
        .find(|budget| budget["id"] == "event_log_board_p95")
        .unwrap();
    assert_eq!(board["verdict"], "within_budget");
    let others = budgets
        .iter()
        .filter(|budget| budget["id"] != "event_log_board_p95");
    assert_eq!(others.clone().count(), 5);
    assert!(others
        .clone()
        .all(|budget| budget["verdict"] == "not_measured"));
    assert!(daemon.event_cards().is_empty());

    let bad = json!({"id": "not_a_budget"}).to_string();
    let (code, body) = daemon.http("POST", "/v1/speed/samples", Some(&bad));
    assert_eq!(code, 400, "{body}");
    assert_eq!(body["error"], "unknown_budget");
    assert!(daemon.event_cards().is_empty());
}

/// The gate cache misses, stores, refuses empty evidence, and keeps the first verdict on conflict.
#[test]
fn gate_cache_http_miss_hit_refuses_empty_evidence_and_keeps_the_first_verdict() {
    let daemon = Daemon::spawn();
    let (code, miss) = daemon.http(
        "GET",
        "/v1/speed/gate-cache?tree_hash=abc&gate_id=unit",
        None,
    );
    assert_eq!(code, 200, "{miss}");
    assert_eq!(miss["hit"], false);
    assert_eq!(miss["reuse"], false);
    assert!(miss.get("gate_passed").is_none(), "{miss}");

    let blank = json!({
        "tree_hash": "abc",
        "gate_id": "unit",
        "gate_passed": true,
        "evidence": "  "
    })
    .to_string();
    let (code, body) = daemon.http("POST", "/v1/speed/gate-cache", Some(&blank));
    assert_eq!(code, 400, "{body}");
    assert_eq!(body["error"], "evidence_required");

    let failed = json!({
        "tree_hash": "abc",
        "gate_id": "unit",
        "gate_passed": false,
        "evidence": "exit 1"
    })
    .to_string();
    let (code, _) = daemon.http("POST", "/v1/speed/gate-cache", Some(&failed));
    assert_eq!(code, 200);

    let (code, hit) = daemon.http(
        "GET",
        "/v1/speed/gate-cache?tree_hash=abc&gate_id=unit",
        None,
    );
    assert_eq!(code, 200, "{hit}");
    assert_eq!(hit["hit"], true);
    assert_eq!(hit["reuse"], true);
    assert_eq!(hit["gate_passed"], false);
    assert_eq!(hit["evidence"], "exit 1");

    let flipped = json!({
        "tree_hash": "abc",
        "gate_id": "unit",
        "gate_passed": true,
        "evidence": "exit 0"
    })
    .to_string();
    let (code, body) = daemon.http("POST", "/v1/speed/gate-cache", Some(&flipped));
    assert_eq!(code, 409, "{body}");
    assert_eq!(body["error"], "verdict_conflict");
    let (code, hit) = daemon.http(
        "GET",
        "/v1/speed/gate-cache?tree_hash=abc&gate_id=unit",
        None,
    );
    assert_eq!(code, 200, "{hit}");
    assert_eq!(hit["gate_passed"], false);
    assert!(daemon.event_cards().is_empty());
}
