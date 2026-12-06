//! Daemon surface for the cost and token telemetry stub.
//!
//! The binary is the real `jarvisd`. The flag defaults off. A `MOCK` sample
//! becomes `usage_recorded` only while `JARVIS_COST_TELEMETRY=1`. Replay does
//! not need the flag.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_events::{EventKind, COST_TELEMETRY_ENV, MOCK_LABEL};
use jarvis_store::EventStore;
use serde_json::Value;

const IDEA: &str = r#"{"id":"idea-1","seq":1,"ts_ms":1700000000000,"org_id":"local","project_id":"costlab","card_id":"card-a","kind":{"type":"idea_captured","title":"Cost card"}}
"#;

const MOCK_BODY: &str = r#"{"label":"MOCK","call_id":"call-1","org_id":"local","card_id":"card-a","agent_id":"devon","model":"mock-model","input_tokens":12,"output_tokens":3,"cost_micro_usd":99}"#;

/// Given the cost telemetry flag is off, when a MOCK sample is posted, then the route returns 404 and stores nothing.
#[test]
fn given_the_cost_telemetry_flag_is_off_when_a_mock_sample_is_posted_then_the_route_returns_404_and_stores_nothing(
) {
    let data = temp_dir("off");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, None);
    daemon.wait_until_accepting(port);
    import(port);
    let (status, _, body) = http(
        port,
        "POST",
        "/v1/projects/costlab/telemetry/usage",
        Some("application/json"),
        Some(MOCK_BODY),
    );
    assert_eq!(status, 404, "{body}");
    assert_eq!(body, r#"{"error":"cost telemetry flag is off"}"#);
    let (board_status, _, board) = http(port, "GET", "/v1/projects/costlab/board", None, None);
    assert_eq!(board_status, 200, "{board}");
    let card = find_card(&board);
    assert_eq!(card["lane"], "ideas");
    assert!(card.get("usage").is_none(), "{card}");
    drop(daemon);
    let events = EventStore::open(data.join("events.sqlite"))
        .expect("log")
        .read("card-a")
        .expect("card");
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0].kind, EventKind::IdeaCaptured { .. }));
}

/// Given the flag is on, a MOCK sample is stored as usage_recorded, and replay without the flag keeps the card totals.
#[test]
fn given_the_flag_is_on_a_mock_sample_is_stored_and_replay_without_the_flag_keeps_the_card_totals()
{
    let data = temp_dir("on");
    let port = ephemeral_port();
    let totals = {
        let mut daemon = Daemon::spawn(&data, port, Some("1"));
        daemon.wait_until_accepting(port);
        import(port);
        let (missing, _, missing_body) = http(
            port,
            "POST",
            "/v1/projects/costlab/telemetry/usage",
            Some("application/json"),
            Some(
                r#"{"label":"MOCK","call_id":"ghost","org_id":"local","card_id":"missing","model":"mock-model","input_tokens":1,"output_tokens":1,"cost_micro_usd":1}"#,
            ),
        );
        assert_eq!(missing, 409, "{missing_body}");
        assert!(missing_body.contains("UnknownCard"), "{missing_body}");
        let (status, _, body) = http(
            port,
            "POST",
            "/v1/projects/costlab/telemetry/usage",
            Some("application/json"),
            Some(MOCK_BODY),
        );
        assert_eq!(status, 201, "{body}");
        let created: Value = serde_json::from_str(&body).expect("created json");
        assert_eq!(created["type"], "usage_recorded");
        assert_eq!(created["label"], MOCK_LABEL);
        assert_eq!(created["card_id"], "card-a");
        let (board_status, _, board) = http(port, "GET", "/v1/projects/costlab/board", None, None);
        assert_eq!(board_status, 200, "{board}");
        let card = find_card(&board);
        assert_eq!(card["lane"], "ideas");
        assert_eq!(card["usage"]["label"], MOCK_LABEL);
        assert_eq!(card["usage"]["calls"], 1);
        assert_eq!(card["usage"]["input_tokens"], 12);
        assert_eq!(card["usage"]["output_tokens"], 3);
        assert_eq!(card["usage"]["cost_micro_usd"], 99);
        card["usage"].clone()
    };
    {
        let store = EventStore::open(data.join("events.sqlite")).expect("log");
        let events = store.read("card-a").expect("card");
        assert!(
            events.iter().any(|event| matches!(
                &event.kind,
                EventKind::UsageRecorded {
                    label,
                    call_id,
                    input_tokens: 12,
                    output_tokens: 3,
                    cost_micro_usd: 99,
                    ..
                } if label == MOCK_LABEL && call_id == "call-1"
            )),
            "{events:?}"
        );
        let ids = store.card_ids().expect("card ids");
        assert!(
            !ids.iter().any(|id| id == "missing"),
            "rejected sample was stored: {ids:?}"
        );
    }

    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, None);
    daemon.wait_until_accepting(port);
    let (board_status, _, board) = http(port, "GET", "/v1/projects/costlab/board", None, None);
    assert_eq!(board_status, 200, "{board}");
    assert_eq!(find_card(&board)["usage"], totals);
    let (status, _, body) = http(
        port,
        "POST",
        "/v1/projects/costlab/telemetry/usage",
        Some("application/json"),
        Some(MOCK_BODY),
    );
    assert_eq!(status, 404, "{body}");
    let (_, _, board_after) = http(port, "GET", "/v1/projects/costlab/board", None, None);
    assert_eq!(find_card(&board_after)["usage"], totals);
}

/// Given the flag is on, when the label is not MOCK, then the route returns 422 and stores nothing.
#[test]
fn given_the_flag_is_on_when_the_label_is_not_mock_then_the_route_returns_422_and_stores_nothing() {
    let data = temp_dir("live");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, Some("1"));
    daemon.wait_until_accepting(port);
    import(port);
    let (status, _, body) = http(
        port,
        "POST",
        "/v1/projects/costlab/telemetry/usage",
        Some("application/json"),
        Some(
            r#"{"label":"live","call_id":"call-live","org_id":"local","card_id":"card-a","model":"mock-model","input_tokens":9,"output_tokens":9,"cost_micro_usd":9}"#,
        ),
    );
    assert_eq!(status, 422, "{body}");
    assert_eq!(body, r#"{"error":"usage label must be MOCK"}"#);
    let (_, _, board) = http(port, "GET", "/v1/projects/costlab/board", None, None);
    assert!(find_card(&board).get("usage").is_none(), "{board}");
    drop(daemon);
    let events = EventStore::open(data.join("events.sqlite"))
        .expect("log")
        .read("card-a")
        .expect("card");
    assert_eq!(events.len(), 1);
    assert!(matches!(events[0].kind, EventKind::IdeaCaptured { .. }));
}

fn import(port: u16) {
    let (status, _, body) = http(
        port,
        "POST",
        "/v1/projects/costlab/import",
        Some("application/x-ndjson"),
        Some(IDEA),
    );
    assert_eq!(status, 200, "{body}");
}

fn find_card(board: &str) -> Value {
    let parsed: Value = serde_json::from_str(board).expect("board json");
    parsed["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .filter_map(|lane| lane["cards"].as_array())
        .flatten()
        .find(|card| card["id"] == "card-a")
        .cloned()
        .unwrap_or_else(|| panic!("card-a missing from {board}"))
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data: &Path, port: u16, flag: Option<&str>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                &data.display().to_string(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove(COST_TELEMETRY_ENV);
        if let Some(value) = flag {
            command.env(COST_TELEMETRY_ENV, value);
        }
        let mut child = command.spawn().expect("spawn jarvisd");
        let stdout = pipe_to_string(child.stdout.take().expect("stdout"));
        let stderr = pipe_to_string(child.stderr.take().expect("stderr"));
        Self {
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn wait_until_accepting(&mut self, port: u16) {
        let start = Instant::now();
        loop {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd exited before accepting on 127.0.0.1:{port}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
            if TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_millis(200),
            )
            .is_ok()
            {
                return;
            }
            if start.elapsed() > Duration::from_secs(5) {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd did not listen on 127.0.0.1:{port}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                let _ = child.wait();
            }
        }
        let stdout = self
            .stdout
            .take()
            .map(|handle| handle.join().expect("stdout thread"))
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|handle| handle.join().expect("stderr thread"))
            .unwrap_or_default();
        (stdout, stderr)
    }

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child
            .as_mut()
            .expect("child")
            .try_wait()
            .expect("try_wait")
    }

    fn kill_and_reap(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Ok(Some(_)) => {
                    let _ = child.wait();
                }
                Err(_) => {}
            }
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "jarvisd-telemetry-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("temp dir");
    path
}

fn ephemeral_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port()
}

fn http(
    port: u16,
    method: &str,
    path: &str,
    content_type: Option<&str>,
    body: Option<&str>,
) -> (u16, String, String) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("read timeout");
    let payload = body.unwrap_or("");
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\nContent-Length: {}\r\n",
        payload.len()
    );
    if let Some(content_type) = content_type {
        request.push_str(&format!("Content-Type: {content_type}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(payload);
    stream.write_all(request.as_bytes()).expect("write");
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            Err(err) => panic!("read: {err}"),
        }
    }
    parse_http(&raw)
}

fn parse_http(raw: &[u8]) -> (u16, String, String) {
    let text = String::from_utf8(raw.to_vec()).expect("utf8");
    let (head, rest) = text.split_once("\r\n\r\n").expect("headers");
    let code = head
        .lines()
        .next()
        .expect("status")
        .split_whitespace()
        .nth(1)
        .expect("code")
        .parse()
        .expect("code number");
    let body = if let Some(len) = content_length(head) {
        let bytes = rest.as_bytes();
        String::from_utf8(bytes[..len.min(bytes.len())].to_vec()).expect("body")
    } else {
        rest.to_owned()
    };
    (code, head.to_owned(), body)
}

fn content_length(head: &str) -> Option<usize> {
    head.lines().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}
