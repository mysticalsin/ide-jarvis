//! `POST /v1/projects` records a project. Stage 1 only had board routes.
//!
//! The daemon under test is the real `jarvisd` binary. Creating a project does
//! not append an event. `GET /v1/projects/{id}/board` still serves an empty
//! projection when the project was never created.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_rbac::{DEFAULT_ORG_ID, ENTERPRISE_RBAC_ENV};
use serde_json::Value;

/// POST /v1/projects creates a project that GET /v1/projects and GET /v1/projects/{id} return.
/// The event log stays empty. The new project's board is an empty 12-lane projection.
#[test]
fn post_v1_projects_creates_a_project_get_returns_and_the_event_log_stays_empty() {
    let data = temp_dir("create");
    let mut daemon = Daemon::spawn(&data);
    let (status, headers, created_zeta) = daemon.http(
        "POST",
        "/v1/projects",
        Some(r#"{"id":"zeta","name":"Zeta"}"#),
    );
    assert_eq!(status, 201, "{created_zeta}");
    assert!(headers.to_ascii_lowercase().contains("application/json"));
    let zeta: Value = serde_json::from_str(&created_zeta).expect("zeta json");
    assert_eq!(zeta["org_id"], DEFAULT_ORG_ID);
    assert_eq!(zeta["id"], "zeta");
    assert_eq!(zeta["name"], "Zeta");
    assert!(zeta["created_at_ms"].as_i64().expect("timestamp") > 0);

    let (status, _, created_alpha) = daemon.http(
        "POST",
        "/v1/projects",
        Some(r#"{"id":"alpha","name":"Alpha"}"#),
    );
    assert_eq!(status, 201, "{created_alpha}");

    let (status, _, one) = daemon.http("GET", "/v1/projects/alpha", None);
    assert_eq!(status, 200, "{one}");
    let one: Value = serde_json::from_str(&one).expect("one json");
    assert_eq!(one["id"], "alpha");
    assert_eq!(one["name"], "Alpha");

    let (status, _, list_body) = daemon.http("GET", "/v1/projects", None);
    assert_eq!(status, 200, "{list_body}");
    let list: Value = serde_json::from_str(&list_body).expect("list json");
    assert_eq!(list["org_id"], DEFAULT_ORG_ID);
    let ids: Vec<&str> = list["projects"]
        .as_array()
        .expect("projects")
        .iter()
        .map(|project| project["id"].as_str().expect("id"))
        .collect();
    assert_eq!(ids, ["alpha", "zeta"]);

    let (status, _, board) = daemon.http("GET", "/v1/projects/alpha/board", None);
    assert_eq!(status, 200, "{board}");
    assert_empty_board(&board, "alpha");

    drop(daemon);
    assert!(
        event_card_ids(&data).is_empty(),
        "create must not append an event"
    );
    assert_eq!(project_created_audits(&data), 2);
}

/// A second POST of the same id returns 409 and the stored name and timestamp stay.
#[test]
fn a_second_post_of_the_same_project_id_returns_409_and_the_stored_row_is_unchanged() {
    let data = temp_dir("duplicate");
    let mut daemon = Daemon::spawn(&data);
    let (status, _, first_body) = daemon.http(
        "POST",
        "/v1/projects",
        Some(r#"{"id":"jarvis","name":"Jarvis"}"#),
    );
    assert_eq!(status, 201, "{first_body}");
    let first: Value = serde_json::from_str(&first_body).expect("first json");

    let (status, _, duplicate) = daemon.http(
        "POST",
        "/v1/projects",
        Some(r#"{"id":"jarvis","name":"Other"}"#),
    );
    assert_eq!(status, 409, "{duplicate}");
    let err: Value = serde_json::from_str(&duplicate).expect("error json");
    assert!(
        err["error"].as_str().unwrap_or("").contains("duplicate"),
        "{duplicate}"
    );

    let (status, _, stored_body) = daemon.http("GET", "/v1/projects/jarvis", None);
    assert_eq!(status, 200, "{stored_body}");
    let stored: Value = serde_json::from_str(&stored_body).expect("stored json");
    assert_eq!(stored["name"], "Jarvis");
    assert_eq!(stored["created_at_ms"], first["created_at_ms"]);
}

/// GET /v1/projects/{id} before create is 404. The board route still serves an empty projection.
#[test]
fn get_v1_projects_id_before_create_is_404_while_the_board_route_still_serves_an_empty_projection()
{
    let data = temp_dir("missing");
    let mut daemon = Daemon::spawn(&data);
    let (status, _, missing) = daemon.http("GET", "/v1/projects/never-created", None);
    assert_eq!(status, 404, "{missing}");
    let err: Value = serde_json::from_str(&missing).expect("error json");
    assert_eq!(err["error"], "not found");

    let (status, _, board) = daemon.http("GET", "/v1/projects/never-created/board", None);
    assert_eq!(status, 200, "{board}");
    assert_empty_board(&board, "never-created");
    drop(daemon);
    assert_eq!(project_count(&data), 0);
}

/// With the enterprise flag off, an org other than local is 404 and no row is stored.
#[test]
fn given_the_flag_is_off_when_another_org_is_named_then_create_project_is_not_found() {
    let data = temp_dir("other-org");
    let mut daemon = Daemon::spawn(&data);
    let (status, _, body) = daemon.http(
        "POST",
        "/v1/projects",
        Some(r#"{"id":"jarvis","name":"Jarvis","org_id":"acme"}"#),
    );
    assert_eq!(status, 404, "{body}");
    let err: Value = serde_json::from_str(&body).expect("error json");
    assert_eq!(err["error"], "not found");

    let (status, _, list_body) = daemon.http("GET", "/v1/projects?org_id=acme", None);
    assert_eq!(status, 404, "{list_body}");
    drop(daemon);
    assert_eq!(project_count(&data), 0);
}

/// An empty project id or name, and a non-object body, are 400.
#[test]
fn an_empty_project_id_or_name_is_400() {
    let data = temp_dir("invalid");
    let mut daemon = Daemon::spawn(&data);
    let cases = [
        (r#"{"id":" ","name":"Jarvis"}"#, "project id is empty"),
        (r#"{"id":"jarvis","name":" "}"#, "project name is empty"),
        (r#"{"name":"Jarvis"}"#, "missing id"),
        (r#"{"id":"../x","name":"Jarvis"}"#, "project id must be"),
        ("[]", "body must be a json object"),
        ("{", "body is not json"),
    ];
    for (payload, needle) in cases {
        let (status, _, body) = daemon.http("POST", "/v1/projects", Some(payload));
        assert_eq!(status, 400, "{payload} -> {body}");
        let err: Value = serde_json::from_str(&body).expect("error json");
        let message = err["error"].as_str().unwrap_or("");
        assert!(
            message.contains(needle),
            "{payload} -> {message}, expected {needle}"
        );
    }
    drop(daemon);
    assert_eq!(project_count(&data), 0);
}

/// A created project is still listed after the daemon restarts.
#[test]
fn a_created_project_is_still_listed_after_the_daemon_restarts() {
    let data = temp_dir("restart");
    let created_at = {
        let mut daemon = Daemon::spawn(&data);
        let (status, _, body) = daemon.http(
            "POST",
            "/v1/projects",
            Some(r#"{"id":"jarvis","name":"Jarvis"}"#),
        );
        assert_eq!(status, 201, "{body}");
        let created: Value = serde_json::from_str(&body).expect("created json");
        created["created_at_ms"].as_i64().expect("timestamp")
    };
    let mut daemon = Daemon::spawn(&data);
    let (status, _, body) = daemon.http("GET", "/v1/projects/jarvis", None);
    assert_eq!(status, 200, "{body}");
    let stored: Value = serde_json::from_str(&body).expect("stored json");
    assert_eq!(stored["id"], "jarvis");
    assert_eq!(stored["name"], "Jarvis");
    assert_eq!(stored["org_id"], DEFAULT_ORG_ID);
    assert_eq!(stored["created_at_ms"].as_i64(), Some(created_at));
}

fn assert_empty_board(body: &str, project_id: &str) {
    let board: Value = serde_json::from_str(body).expect("board json");
    assert_eq!(board["project_id"], project_id);
    let lanes = board["lanes"].as_array().expect("lanes");
    assert_eq!(lanes.len(), 12, "{body}");
    for lane in lanes {
        let cards = lane["cards"].as_array().expect("cards");
        assert!(cards.is_empty(), "{body}");
    }
}

fn event_card_ids(data: &Path) -> Vec<String> {
    let store = jarvis_store::EventStore::open(data.join("events.sqlite")).expect("event log");
    store.card_ids().expect("card ids")
}

fn project_count(data: &Path) -> i64 {
    let conn = open_enterprise(data);
    conn.query_row("SELECT COUNT(*) FROM projects", [], |row| row.get(0))
        .expect("count")
}

fn project_created_audits(data: &Path) -> i64 {
    let conn = open_enterprise(data);
    conn.query_row(
        "SELECT COUNT(*) FROM audit_entries WHERE action = 'project_created'",
        [],
        |row| row.get(0),
    )
    .expect("audits")
}

fn open_enterprise(data: &Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(data.join("enterprise.sqlite")).expect("enterprise db");
    conn.busy_timeout(Duration::from_secs(5)).expect("busy");
    conn
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
    port: u16,
}

impl Daemon {
    fn spawn(data: &Path) -> Self {
        let port = ephemeral_port();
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
            .env_remove(ENTERPRISE_RBAC_ENV)
            .env_remove("JARVIS_ORG_TOKENS");
        let mut child = command.spawn().expect("spawn jarvisd");
        let stdout = pipe_to_string(child.stdout.take().expect("stdout"));
        let stderr = pipe_to_string(child.stderr.take().expect("stderr"));
        let mut daemon = Self {
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
            port,
        };
        daemon.wait_until_accepting();
        daemon
    }

    fn http(&mut self, method: &str, path: &str, body: Option<&str>) -> (u16, String, String) {
        http(self.port, method, path, body).unwrap_or_else(|err| {
            let (stdout, stderr) = self.output();
            panic!("http {method} {path} failed: {err}\nstdout:\n{stdout}\nstderr:\n{stderr}")
        })
    }

    fn wait_until_accepting(&mut self) {
        let port = self.port;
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
            if start.elapsed() > Duration::from_secs(8) {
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
        "jarvisd-create-project-{label}-{}-{nanos}",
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
    body: Option<&str>,
) -> std::io::Result<(u16, String, String)> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let payload = body.unwrap_or("");
    let content_type = if body.is_some() {
        "Content-Type: application/json\r\n"
    } else {
        ""
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n{content_type}Content-Length: {}\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(request.as_bytes())?;
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            Err(err) => return Err(err),
        }
    }
    Ok(parse_http(&raw))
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
