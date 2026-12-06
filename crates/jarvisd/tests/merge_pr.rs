//! Acceptance tests for US-020. Each test name states its criterion.
//!
//! The GitHub merge API is a local server that speaks the squash-merge route.
//! A separate browser check merges a real pull request.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize};
use jarvis_store::EventStore;
use serde_json::Value;

const PROJECT: &str = "merge";
const ORG: &str = "amaris";

/// Ready-to-merge cards show "Approve merge" only when CI is green; clicking posts `merge_approved {by}`
#[test]
fn merge_approval_is_refused_unless_ci_is_green_and_a_green_card_posts_merge_approved_by() {
    let server = Github::spawn();
    let mut daemon = daemon("ci", &server);
    daemon.import("pending", None);
    let (status, raw) = daemon.merge("pending");
    assert_eq!(status, 409, "{raw}");
    assert!(raw.contains("CiNotGreen"), "{raw}");
    let events = daemon.events("pending");
    assert!(
        events
            .iter()
            .all(|event| !matches!(event.kind, EventKind::MergeApproved { .. })),
        "a card without green CI must not record merge_approved: {events:?}"
    );

    daemon.import("green", Some("https://github.com/acme/sandbox/pull/7"));
    let (status, raw) = daemon.merge("green");
    assert_eq!(status, 201, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["by"], "tony");
    let events = daemon.events("green");
    let approved = events
        .iter()
        .any(|event| matches!(&event.kind, EventKind::MergeApproved { by } if by == "tony"));
    assert!(approved, "clicking posts merge_approved {{by}}: {events:?}");
    let seen = fs::read_to_string(&server.seen).unwrap();
    assert!(seen.contains("Bearer test-token"), "token was sent");
    assert!(
        seen.contains("\"merge_method\":\"squash\""),
        "squash is the default: {seen}"
    );
}

/// Merge executes via the GitHub API (squash by default) and posts `merged {sha}`
#[test]
fn merge_executes_via_the_github_api_squash_by_default_and_posts_merged_sha() {
    let server = Github::spawn();
    let mut daemon = daemon("sha", &server);
    daemon.import("green", Some("https://github.com/acme/sandbox/pull/7"));
    let (status, raw) = daemon.merge("green");
    assert_eq!(status, 201, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["sha"], "abc123def456");
    let events = daemon.events("green");
    assert!(
        events
            .iter()
            .any(|event| matches!(&event.kind, EventKind::Merged { sha } if sha == "abc123def456")),
        "merged {{sha}} was posted: {events:?}"
    );
    let board = daemon.board();
    assert!(lane_has(&board, "merged", "green"), "{board}");
}

/// Given a card still in Working, when merge approval is requested, then the response is 409, the body says the card is still Working, and the card stays in Working
#[test]
fn given_a_card_still_in_working_when_merge_approval_is_requested_then_the_response_is_409_and_the_card_stays_in_working(
) {
    let server = Github::spawn();
    let mut daemon = daemon("working", &server);
    daemon.import_raw(&log_still_working("still-working"));
    let (status, raw) = daemon.merge("still-working");
    assert_eq!(status, 409, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["lane"], "working", "{raw}");
    assert_eq!(
        body["error"], "Merge refused. This card is still Working.",
        "{raw}"
    );
    assert!(
        !raw.contains("merge_approved"),
        "the 409 body must not look like an approval: {raw}"
    );
    let events = daemon.events("still-working");
    assert!(
        events.iter().all(|event| {
            !matches!(
                event.kind,
                EventKind::MergeApproved { .. } | EventKind::Merged { .. }
            )
        }),
        "a Working card must not record a merge: {events:?}"
    );
    let board = daemon.board();
    assert!(
        lane_has(&board, "working", "still-working"),
        "stays in Working: {board}"
    );
    assert!(
        !lane_has(&board, "ready_to_merge", "still-working"),
        "{board}"
    );
    assert!(!lane_has(&board, "merged", "still-working"), "{board}");
}

/// Given branch protection rejects the merge, Then the card shows the GitHub error and stays in Ready to merge
#[test]
fn given_branch_protection_rejects_the_merge_the_card_shows_the_github_error_and_stays_in_ready_to_merge(
) {
    let server = Github::spawn();
    let mut daemon = daemon("protect", &server);
    daemon.import("blocked", Some("https://github.com/acme/sandbox/pull/9"));
    let (status, raw) = daemon.merge("blocked");
    assert_eq!(status, 409, "{raw}");
    let message = "Required status check \"ci\" is expected.";
    let body: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["error"], message, "{raw}");
    let board = daemon.board();
    assert!(
        lane_has(&board, "ready_to_merge", "blocked"),
        "stays in Ready to merge: {board}"
    );
    let card = card_json(&board, "ready_to_merge", "blocked");
    assert_eq!(card["blocked"], message, "{card}");
    let events = daemon.events("blocked");
    assert!(
        events
            .iter()
            .all(|event| !matches!(event.kind, EventKind::Merged { .. })),
        "a rejected merge does not post merged: {events:?}"
    );
}

struct Github {
    port: u16,
    seen: PathBuf,
    child: Child,
}

impl Github {
    fn spawn() -> Self {
        let root = temp_root("merge-api");
        let seen = root.join("seen.txt");
        let script = root.join("github.py");
        fs::write(
            &script,
            r#"
import json, os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
class H(BaseHTTPRequestHandler):
    def do_PUT(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length)
        open(os.environ["SEEN"], "w").write(self.headers.get("Authorization", "") + "\n" + body.decode())
        if "/pulls/9/" in self.path:
            status, payload = 405, {"message": "Required status check \"ci\" is expected."}
        else:
            status, payload = 200, {"sha": "abc123def456", "merged": True, "message": "Pull Request successfully merged"}
        raw = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)
    def log_message(self, *args):
        pass
server = ThreadingHTTPServer(("127.0.0.1", 0), H)
print(server.server_address[1], flush=True)
server.serve_forever()
"#,
        )
        .unwrap();
        let mut child = Command::new("python3")
            .arg(&script)
            .env("SEEN", &seen)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut line = Vec::new();
        loop {
            let mut byte = [0];
            let n = stdout.read(&mut byte).unwrap();
            if n == 0 {
                panic!("github server exited");
            }
            if byte[0] == b'\n' {
                break;
            }
            line.push(byte[0]);
        }
        let port: u16 = String::from_utf8(line).unwrap().trim().parse().unwrap();
        Self { port, seen, child }
    }
}

impl Drop for Github {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Daemon {
    data: PathBuf,
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

fn daemon(label: &str, github: &Github) -> Daemon {
    let root = temp_root(label);
    let data = root.join("data");
    fs::create_dir_all(&data).unwrap();
    let port = ephemeral_port();
    let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
    command
        .args(["--port", &port.to_string(), "--data-dir"])
        .arg(&data)
        .env("JARVIS_GITHUB_TOKEN", "test-token")
        .env(
            "JARVIS_GITHUB_API",
            format!("http://127.0.0.1:{}", github.port),
        )
        .env_remove("JARVIS_ORG_TOKENS")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let stdout = pipe(child.stdout.take().unwrap());
    let stderr = pipe(child.stderr.take().unwrap());
    let mut daemon = Daemon {
        data,
        port,
        child: Some(child),
        stdout: Some(stdout),
        stderr: Some(stderr),
    };
    daemon.wait();
    daemon
}

impl Daemon {
    fn wait(&mut self) {
        let start = Instant::now();
        loop {
            if TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).is_ok() {
                return;
            }
            if start.elapsed() > Duration::from_secs(10) {
                panic!("jarvisd did not listen");
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn import(&mut self, card: &str, pr: Option<&str>) {
        self.import_raw(&log_for(card, pr));
    }

    fn import_raw(&mut self, body: &str) {
        let (status, raw) = self.exchange(
            "POST",
            &format!("/v1/projects/{PROJECT}/import"),
            Some(body.as_bytes()),
        );
        assert_eq!(status, 200, "{raw}");
    }

    fn merge(&mut self, card: &str) -> (u16, String) {
        let body = format!(r#"{{"project_id":"{PROJECT}","by":"tony"}}"#);
        self.exchange(
            "POST",
            &format!("/v1/cards/{card}/merge"),
            Some(body.as_bytes()),
        )
    }

    fn board(&mut self) -> Value {
        let (status, raw) = self.exchange("GET", &format!("/v1/projects/{PROJECT}/board"), None);
        assert_eq!(status, 200, "{raw}");
        serde_json::from_str(&raw).unwrap()
    }

    fn events(&self, card: &str) -> Vec<Envelope> {
        EventStore::open(self.data.join("events.sqlite"))
            .unwrap()
            .read(card)
            .unwrap()
    }

    fn exchange(&mut self, method: &str, path: &str, body: Option<&[u8]>) -> (u16, String) {
        http(self.port, method, path, body).unwrap_or_else(|err| panic!("{method} {path}: {err}"))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn started() -> EventKind {
    EventKind::AgentStarted {
        family: ModelFamily::Anthropic,
        workspace: jarvis_events::Workspace::Worktree {
            path: "/tmp/merge".into(),
        },
        branch: "jarvis/merge".into(),
    }
}

fn log_still_working(card: &str) -> String {
    write_log(
        card,
        vec![
            EventKind::IdeaCaptured { title: card.into() },
            EventKind::SpecApproved {
                spec_ref: "openspec/changes/merge".into(),
                size: TaskSize::S,
                touched_paths: vec![],
            },
            EventKind::TaskReady,
            started(),
        ],
    )
}

fn log_for(card: &str, pr: Option<&str>) -> String {
    let mut kinds = vec![
        EventKind::IdeaCaptured { title: card.into() },
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/merge".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
        EventKind::TaskReady,
        started(),
        EventKind::AgentFinished,
        EventKind::ReviewVerdict {
            family: ModelFamily::OpenAi,
            passed: true,
            head_sha: "head".into(),
        },
        EventKind::QaResult {
            passed: true,
            evidence: "qa".into(),
        },
    ];
    if let Some(url) = pr {
        kinds.push(EventKind::PrOpened {
            number: 7,
            url: url.into(),
        });
        kinds.push(EventKind::CiResult { passed: true });
    }
    write_log(card, kinds)
}

fn write_log(card: &str, kinds: Vec<EventKind>) -> String {
    let mut lines = String::new();
    for (index, kind) in kinds.into_iter().enumerate() {
        let seq = (index as u64) + 1;
        let event = Envelope {
            id: format!("{card}-{seq}"),
            seq,
            ts_ms: seq as i64,
            corr: Correlation {
                org_id: ORG.into(),
                project_id: PROJECT.into(),
                card_id: card.into(),
                ..Default::default()
            },
            kind,
        };
        lines.push_str(&serde_json::to_string(&event).unwrap());
        lines.push('\n');
    }
    lines
}

fn lane_has(board: &Value, lane: &str, id: &str) -> bool {
    card_json_opt(board, lane, id).is_some()
}

fn card_json<'a>(board: &'a Value, lane: &str, id: &str) -> &'a Value {
    card_json_opt(board, lane, id).unwrap_or_else(|| panic!("{id} not in {lane}: {board}"))
}

fn card_json_opt<'a>(board: &'a Value, lane: &str, id: &str) -> Option<&'a Value> {
    board["lanes"]
        .as_array()?
        .iter()
        .find(|column| column["lane"] == lane)?
        .get("cards")?
        .as_array()?
        .iter()
        .find(|card| card["id"] == id)
}

fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-us020-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn ephemeral_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn pipe(mut reader: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = reader.read_to_string(&mut buf);
        buf
    })
}

fn http(port: u16, method: &str, path: &str, body: Option<&[u8]>) -> Result<(u16, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(body) = body {
        head.push_str("Content-Type: application/json\r\n");
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|e| e.to_string())?;
    if let Some(body) = body {
        stream.write_all(body).map_err(|e| e.to_string())?;
    }
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if complete(&raw) {
                    break;
                }
                return Err(err.to_string());
            }
            Err(err) => return Err(err.to_string()),
        }
        if complete(&raw) {
            break;
        }
    }
    let text = String::from_utf8(raw).map_err(|e| e.to_string())?;
    let (headers, rest) = text.split_once("\r\n\r\n").ok_or("bad http")?;
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or("no status")?;
    let body = if let Some(len) = content_length(headers) {
        String::from_utf8(rest.as_bytes()[..len].to_vec()).map_err(|e| e.to_string())?
    } else {
        rest.to_owned()
    };
    Ok((status, body))
}

fn complete(raw: &[u8]) -> bool {
    let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..end]);
    let Some(len) = content_length(&head) else {
        return false;
    };
    raw.len() >= end + 4 + len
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
