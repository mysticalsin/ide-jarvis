//! `/healthz` readiness probe. Each test name states its criterion.
//!
//! The daemon is the real `jarvisd` binary. The uninitialized check calls
//! [`jarvisd::readiness`] in this process, which has not opened a data directory.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvisd::ensure_daemon;

const READY_BODY: &str = r#"{"status":"ok","ready":true,"checks":[{"name":"event_log","status":"ok"},{"name":"enterprise","status":"ok"},{"name":"memory","status":"ok"}]}"#;

/// Given the daemon is running, When `GET /healthz` is called, Then it returns 200 with `ready: true` and each check ok.
#[test]
fn given_the_daemon_is_running_when_get_healthz_is_called_then_it_returns_200_with_ready_true_and_each_check_ok(
) {
    let port = ephemeral_port();
    let dir = temp_dir("ready");
    let mut daemon = Daemon::spawn(port, &dir);
    daemon.wait_until_accepting(port);

    let (status, headers, body) = wait_ok(port, "/healthz", &mut daemon);
    assert_eq!(status, 200, "headers:\n{headers}\nbody:\n{body}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "content type:\n{headers}"
    );
    assert!(
        headers.to_ascii_lowercase().contains("no-store"),
        "cache control:\n{headers}"
    );
    assert_eq!(body, READY_BODY);
    assert!(
        !body.contains("MOCK"),
        "readiness probe must not be labeled MOCK"
    );
}

/// Given the memory stub is removed, When `GET /healthz` is called, Then it returns 503 and `GET /v1/health` stays 200.
#[test]
fn given_the_memory_stub_is_removed_when_get_healthz_is_called_then_it_returns_503_and_v1_health_stays_200(
) {
    let port = ephemeral_port();
    let dir = temp_dir("memory-missing");
    let mut daemon = Daemon::spawn(port, &dir);
    daemon.wait_until_accepting(port);
    let _ = wait_ok(port, "/healthz", &mut daemon);

    let stub = dir.join("memory.sqlite");
    fs::remove_file(&stub).expect("remove memory stub");

    let (status, headers, body) = http_get(port, "/healthz").expect("healthz");
    assert_eq!(status, 503, "headers:\n{headers}\nbody:\n{body}");
    assert!(headers.to_ascii_lowercase().contains("application/json"));
    assert!(!stub.exists(), "probe recreated {}", stub.display());
    let parsed: serde_json::Value = serde_json::from_str(&body).expect("json");
    assert_eq!(parsed["status"], "not_ready");
    assert_eq!(parsed["ready"], false);
    assert_eq!(parsed["checks"][0]["name"], "event_log");
    assert_eq!(parsed["checks"][0]["status"], "ok");
    assert_eq!(parsed["checks"][1]["name"], "enterprise");
    assert_eq!(parsed["checks"][1]["status"], "ok");
    assert_eq!(parsed["checks"][2]["name"], "memory");
    assert_eq!(parsed["checks"][2]["status"], "not_ready");
    let detail = parsed["checks"][2]["detail"].as_str().unwrap_or("");
    assert!(
        detail.contains("memory stub is missing"),
        "detail: {detail}"
    );

    let (health, _, health_body) = http_get(port, "/v1/health").expect("v1 health");
    assert_eq!(health, 200, "{health_body}");
    assert!(health_body.contains("\"status\":\"ok\""), "{health_body}");
    assert!(
        health_body.contains("\"version\":"),
        "liveness body lost the version: {health_body}"
    );
}

/// Given the memory stub is not a database, When `GET /healthz` is called, Then the memory check is not ready and the file is unchanged.
#[test]
fn given_the_memory_stub_is_not_a_database_when_get_healthz_is_called_then_the_memory_check_is_not_ready_and_the_file_is_unchanged(
) {
    let port = ephemeral_port();
    let dir = temp_dir("memory-garbage");
    let mut daemon = Daemon::spawn(port, &dir);
    daemon.wait_until_accepting(port);
    let _ = wait_ok(port, "/healthz", &mut daemon);

    let stub = dir.join("memory.sqlite");
    let garbage = b"not a database";
    fs::write(&stub, garbage).expect("replace stub");

    let (status, _, body) = http_get(port, "/healthz").expect("healthz");
    assert_eq!(status, 503, "{body}");
    let parsed: serde_json::Value = serde_json::from_str(&body).expect("json");
    assert_eq!(parsed["ready"], false);
    assert_eq!(parsed["checks"][2]["status"], "not_ready");
    let detail = parsed["checks"][2]["detail"].as_str().unwrap_or("");
    assert!(
        detail.contains("memory stub cannot be read"),
        "detail: {detail}"
    );
    assert_eq!(fs::read(&stub).expect("read back"), garbage);
}

/// Given the event log file is removed, When `GET /healthz` is called, Then the event log check is not ready.
#[test]
fn given_the_event_log_file_is_removed_when_get_healthz_is_called_then_the_event_log_check_is_not_ready(
) {
    let port = ephemeral_port();
    let dir = temp_dir("event-log");
    let mut daemon = Daemon::spawn(port, &dir);
    daemon.wait_until_accepting(port);
    let _ = wait_ok(port, "/healthz", &mut daemon);

    let log = dir.join("events.sqlite");
    fs::remove_file(&log).expect("remove event log");

    let (status, _, body) = http_get(port, "/healthz").expect("healthz");
    assert_eq!(status, 503, "{body}");
    assert!(!log.exists(), "probe recreated {}", log.display());
    let parsed: serde_json::Value = serde_json::from_str(&body).expect("json");
    assert_eq!(parsed["ready"], false);
    assert_eq!(parsed["checks"][0]["name"], "event_log");
    assert_eq!(parsed["checks"][0]["status"], "not_ready");
    let detail = parsed["checks"][0]["detail"].as_str().unwrap_or("");
    assert!(detail.contains("event log is missing"), "detail: {detail}");
    assert_eq!(parsed["checks"][2]["status"], "ok");
}

/// Given the enterprise directory file is removed, When `GET /healthz` is called, Then the enterprise check is not ready.
#[test]
fn given_the_enterprise_directory_file_is_removed_when_get_healthz_is_called_then_the_enterprise_check_is_not_ready(
) {
    let port = ephemeral_port();
    let dir = temp_dir("enterprise");
    let mut daemon = Daemon::spawn(port, &dir);
    daemon.wait_until_accepting(port);
    let _ = wait_ok(port, "/healthz", &mut daemon);

    let db = dir.join("enterprise.sqlite");
    fs::remove_file(&db).expect("remove enterprise directory");

    let (status, _, body) = http_get(port, "/healthz").expect("healthz");
    assert_eq!(status, 503, "{body}");
    assert!(!db.exists(), "probe recreated {}", db.display());
    let parsed: serde_json::Value = serde_json::from_str(&body).expect("json");
    assert_eq!(parsed["ready"], false);
    assert_eq!(parsed["checks"][1]["name"], "enterprise");
    assert_eq!(parsed["checks"][1]["status"], "not_ready");
    let detail = parsed["checks"][1]["detail"].as_str().unwrap_or("");
    assert!(
        detail.contains("enterprise directory is missing"),
        "detail: {detail}"
    );
    assert_eq!(parsed["checks"][0]["status"], "ok");
}

/// Given the data directory is not initialized, When readiness is evaluated, Then every check is not ready.
#[test]
fn given_the_data_directory_is_not_initialized_when_readiness_is_evaluated_then_every_check_is_not_ready(
) {
    let report = jarvisd::readiness();
    assert!(!report.ready);
    assert_eq!(report.checks.len(), 3);
    assert_eq!(report.checks[0].name, "event_log");
    assert!(!report.checks[0].ok);
    assert_eq!(
        report.checks[0].detail.as_deref(),
        Some("data directory was not initialized")
    );
    assert_eq!(report.checks[1].name, "enterprise");
    assert!(!report.checks[1].ok);
    assert_eq!(
        report.checks[1].detail.as_deref(),
        Some("enterprise directory was not initialized")
    );
    assert_eq!(report.checks[2].name, "memory");
    assert!(!report.checks[2].ok);
    assert_eq!(
        report.checks[2].detail.as_deref(),
        Some("data directory was not initialized")
    );
}

/// Given `/healthz` reports ready, When `ensure_daemon` runs, Then it attaches instead of starting another daemon.
#[test]
fn given_healthz_reports_ready_when_ensure_daemon_runs_then_it_attaches_instead_of_starting_another_daemon(
) {
    let port = ephemeral_port();
    let dir = temp_dir("ensure");
    let mut daemon = Daemon::spawn(port, &dir);
    daemon.wait_until_accepting(port);
    let (status, _, body) = wait_ok(port, "/healthz", &mut daemon);
    assert_eq!(status, 200, "{body}");

    let session = ensure_daemon(std::path::Path::new(env!("CARGO_BIN_EXE_jarvisd")), port)
        .expect("attach to the ready daemon");
    assert!(
        !session.spawned(),
        "a ready daemon must not be started again"
    );
    assert_eq!(session.port(), port);
    let (again, _, again_body) = http_get(port, "/healthz").expect("still ready");
    assert_eq!(again, 200, "{again_body}");
    drop(session);
    let (still, _, still_body) = http_get(port, "/healthz").expect("original daemon");
    assert_eq!(
        still, 200,
        "attaching must not stop the daemon another client started: {still_body}"
    );
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
    dir: PathBuf,
}

impl Daemon {
    fn spawn(port: u16, dir: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                &dir.display().to_string(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        let stdout = child.stdout.take().map(|mut pipe| {
            thread::spawn(move || {
                let mut buf = String::new();
                let _ = pipe.read_to_string(&mut buf);
                buf
            })
        });
        let stderr = child.stderr.take().map(|mut pipe| {
            thread::spawn(move || {
                let mut buf = String::new();
                let _ = pipe.read_to_string(&mut buf);
                buf
            })
        });
        Self {
            child: Some(child),
            stdout,
            stderr,
            dir: dir.to_path_buf(),
        }
    }

    fn wait_until_accepting(&mut self, port: u16) {
        let _ = wait_ok(port, "/healthz", self);
    }

    fn try_wait(&mut self) -> Option<ExitStatus> {
        self.child
            .as_mut()
            .expect("child")
            .try_wait()
            .expect("try_wait")
    }

    fn output(&mut self) -> (String, String) {
        let stdout = self
            .stdout
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        (stdout, stderr)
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
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "jarvis-healthz-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("temp dir");
    path
}

fn ephemeral_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
    listener.local_addr().expect("ephemeral addr").port()
}

fn wait_ok(port: u16, path: &str, daemon: &mut Daemon) -> (u16, String, String) {
    let start = Instant::now();
    let mut last_err = String::from("not tried");
    while start.elapsed() < Duration::from_secs(5) {
        if daemon.try_wait().is_some() {
            let (stdout, stderr) = daemon.output();
            panic!("jarvisd exited before {path}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        }
        match http_get(port, path) {
            Ok(response) if response.0 == 200 => return response,
            Ok((status, headers, body)) => {
                last_err = format!("HTTP {status}\n{headers}\n{body}");
            }
            Err(err) => last_err = err,
        }
        thread::sleep(Duration::from_millis(20));
    }
    let (stdout, stderr) = daemon.output();
    panic!("GET {path} failed ({last_err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
}

fn http_get(port: u16, path: &str) -> Result<(u16, String, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|err| err.to_string())?;
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if raw.is_empty() {
                    return Err(err.to_string());
                }
                break;
            }
            Err(err) => return Err(err.to_string()),
        }
        if response_complete(&raw) {
            break;
        }
    }
    parse_http(&raw)
}

fn response_complete(raw: &[u8]) -> bool {
    let Some(header_end) = find_subsequence(raw, b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let Some(len) = content_length(&head) else {
        return false;
    };
    raw.len() >= header_end + 4 + len
}

fn parse_http(raw: &[u8]) -> Result<(u16, String, String), String> {
    let text = String::from_utf8(raw.to_vec()).map_err(|err| err.to_string())?;
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("incomplete HTTP response: {text:?}"))?;
    let status_line = head.lines().next().ok_or("missing status line")?;
    let code = status_line
        .split_whitespace()
        .nth(1)
        .ok_or("missing status code")?
        .parse::<u16>()
        .map_err(|err| err.to_string())?;
    let body = if let Some(len) = content_length(head) {
        let bytes = rest.as_bytes();
        if bytes.len() < len {
            return Err(format!("short body: have {} want {len}", bytes.len()));
        }
        String::from_utf8(bytes[..len].to_vec()).map_err(|err| err.to_string())?
    } else {
        rest.to_owned()
    };
    Ok((code, head.to_owned(), body))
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

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
