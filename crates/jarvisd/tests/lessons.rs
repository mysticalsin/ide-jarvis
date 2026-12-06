//! Lesson routes on the real `jarvisd` binary.
//!
//! A recorded lesson, its append-only log, and the before/after effect stub
//! are read back over HTTP. The effect label is MOCK. An empty project does
//! not gain a lesson.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

#[test]
fn lesson_api_records_the_effect_stub_and_the_append_only_log() {
    let dir = TempDir::new("lessons");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();

    let (status, created) = daemon.json(
        "POST",
        "/v1/orgs/amaris/projects/jarvis/lessons",
        Some(&lesson_body("import-gap", "active", "jarvis")),
    );
    assert_eq!(status, 201, "{created}");
    assert_eq!(created["id"], "import-gap");
    assert_eq!(created["root_cause"], "missing import");
    assert_eq!(created["status"], "active");
    assert_eq!(created["confidence_millis"], 700);
    assert_eq!(created["version"], 1);
    assert_eq!(created["date"], "2026-12-06");
    assert_eq!(created["scope"]["project"], "jarvis");
    assert_eq!(created["scope"]["path"], "crates/jarvisd/src/lib.rs");

    let (status, effect) = daemon.json(
        "GET",
        "/v1/orgs/amaris/projects/jarvis/lessons/import-gap/effect",
        None,
    );
    assert_eq!(status, 200, "{effect}");
    assert_eq!(effect["stub"], true);
    assert_eq!(effect["label"], "MOCK");
    assert!(effect["delta_millis"].is_null(), "{effect}");

    for failure in [true, true, true, true, false] {
        let (status, body) = daemon.json(
            "POST",
            "/v1/orgs/amaris/projects/jarvis/lessons/import-gap/effect",
            Some(&json!({"phase": "before", "failure_happened": failure, "ts_ms": 10})),
        );
        assert_eq!(status, 200, "{body}");
    }
    for failure in [false, false, false, false, true] {
        let (status, body) = daemon.json(
            "POST",
            "/v1/orgs/amaris/projects/jarvis/lessons/import-gap/effect",
            Some(&json!({"phase": "after", "failure_happened": failure, "ts_ms": 20})),
        );
        assert_eq!(status, 200, "{body}");
    }

    let (status, effect) = daemon.json(
        "GET",
        "/v1/orgs/amaris/projects/jarvis/lessons/import-gap/effect",
        None,
    );
    assert_eq!(status, 200, "{effect}");
    assert_eq!(effect["before_failure_millis"], 800);
    assert_eq!(effect["after_failure_millis"], 200);
    assert_eq!(effect["delta_millis"], 600);
    assert_eq!(effect["stub"], true);
    assert_eq!(effect["label"], "MOCK");

    let (status, log) = daemon.json(
        "GET",
        "/v1/orgs/amaris/projects/jarvis/lessons/import-gap/log",
        None,
    );
    assert_eq!(status, 200, "{log}");
    let entries = log["entries"].as_array().expect("entries");
    assert!(entries.len() > 2, "{log}");
    assert_eq!(entries[0]["seq"], 1);
    assert_eq!(entries[0]["kind"]["type"], "recorded");
    assert_eq!(entries[0]["kind"]["lesson"]["root_cause"], "missing import");
    let first = entries[0].clone();

    let (status, _) = daemon.json(
        "POST",
        "/v1/orgs/amaris/projects/jarvis/lessons/import-gap/effect",
        Some(&json!({"phase": "before", "failure_happened": false, "ts_ms": 30})),
    );
    assert_eq!(status, 200);
    let (status, again) = daemon.json(
        "GET",
        "/v1/orgs/amaris/projects/jarvis/lessons/import-gap/log",
        None,
    );
    assert_eq!(status, 200, "{again}");
    let again_entries = again["entries"].as_array().expect("entries");
    assert!(again_entries.len() > entries.len());
    assert_eq!(again_entries[0], first);

    let (status, listed) = daemon.json("GET", "/v1/orgs/amaris/projects/jarvis/lessons", None);
    assert_eq!(status, 200, "{listed}");
    assert_eq!(listed["source"], "local_stub");
    assert_eq!(listed["lessons"].as_array().map(Vec::len), Some(1));

    let (status, hidden) = daemon.json("GET", "/v1/orgs/other/projects/jarvis/lessons", None);
    assert_eq!(status, 200, "{hidden}");
    assert_eq!(hidden["lessons"].as_array().map(Vec::len), Some(0));
    let (status, missing) = daemon.json(
        "GET",
        "/v1/orgs/other/projects/jarvis/lessons/import-gap",
        None,
    );
    assert_eq!(status, 404, "{missing}");

    let (status, empty) = daemon.json("GET", "/v1/orgs/amaris/projects/empty/lessons", None);
    assert_eq!(status, 200, "{empty}");
    assert_eq!(empty["lessons"].as_array().map(Vec::len), Some(0));

    let (status, mismatch) = daemon.json(
        "POST",
        "/v1/orgs/amaris/projects/jarvis/lessons",
        Some(&lesson_body("wrong-project", "active", "other")),
    );
    assert_eq!(status, 400, "{mismatch}");

    let (status, phase) = daemon.json(
        "POST",
        "/v1/orgs/amaris/projects/jarvis/lessons/import-gap/effect",
        Some(&json!({"phase": "sideways", "failure_happened": true, "ts_ms": 1})),
    );
    assert_eq!(status, 400, "{phase}");
    assert!(phase["error"]
        .as_str()
        .unwrap_or("")
        .contains("before or after"));

    let (status, _) = daemon.json(
        "POST",
        "/v1/orgs/amaris/projects/jarvis/lessons",
        Some(&lesson_body("not-yet", "candidate", "jarvis")),
    );
    assert_eq!(status, 201);
    let (status, denied) = daemon.json(
        "POST",
        "/v1/orgs/amaris/projects/jarvis/lessons/not-yet/effect",
        Some(&json!({"phase": "after", "failure_happened": true, "ts_ms": 1})),
    );
    assert_eq!(status, 409, "{denied}");
    let (status, baseline) = daemon.json(
        "POST",
        "/v1/orgs/amaris/projects/jarvis/lessons/not-yet/effect",
        Some(&json!({"phase": "before", "failure_happened": true, "ts_ms": 1})),
    );
    assert_eq!(status, 200, "{baseline}");
    assert_eq!(baseline["label"], "MOCK");
    assert_eq!(baseline["before_failure_millis"], 1000);
    assert!(baseline["delta_millis"].is_null());
}

fn lesson_body(id: &str, status: &str, project: &str) -> Value {
    json!({
        "id": id,
        "source_run": "run-1",
        "scope": {
            "project": project,
            "repo": "ide-jarvis",
            "language": "rust",
            "path": "crates/jarvisd/src/lib.rs"
        },
        "root_cause": "missing import",
        "evidence": "rustc error on the build",
        "corrective_action": "add the import before the call",
        "status": status,
        "confidence_millis": 700,
        "version": 1,
        "date": "2026-12-06"
    })
}

struct Daemon {
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data_dir: &Path) -> Self {
        let port = free_port();
        let port_arg = port.to_string();
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port_arg, "--data-dir"])
            .arg(data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        let stdout = pipe_to_string(child.stdout.take().expect("stdout"));
        let stderr = pipe_to_string(child.stderr.take().expect("stderr"));
        Self {
            port,
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn ready(&mut self) {
        let start = Instant::now();
        let mut last = String::from("not tried");
        while start.elapsed() < Duration::from_secs(8) {
            if self.try_wait().is_some() {
                panic!("jarvisd exited before ready: {last}");
            }
            match http(self.port, "GET", "/v1/health", None) {
                Ok((200, _, body)) if body.contains("ok") => return,
                Ok((status, _, body)) => last = format!("{status} {body}"),
                Err(err) => last = err,
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("jarvisd did not become ready: {last}");
    }

    fn json(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        let text = body.map(|value| value.to_string());
        let (status, _, raw) =
            http(self.port, method, path, text.as_deref()).unwrap_or_else(|err| {
                panic!("{method} {path} failed: {err}");
            });
        let parsed = serde_json::from_str(&raw).unwrap_or_else(|err| {
            panic!("{method} {path} status {status} is not json ({err}): {raw}");
        });
        (status, parsed)
    }

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child
            .as_mut()
            .and_then(|child| child.try_wait().ok().flatten())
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

fn http(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, String, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let payload = body.unwrap_or("");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        payload.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(payload.as_bytes()))
        .map_err(|err| err.to_string())?;
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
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

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
    listener.local_addr().expect("ephemeral addr").port()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-lesson-api-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap_or_else(|err| panic!("create {}: {err}", path.display()));
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
