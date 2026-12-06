//! Crash-report bundle export over HTTP.
//!
//! The daemon reads the append-only log. The response is an attachment. Secrets
//! planted in the log and in a daemon note are absent from the body.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SECRET_TOKEN: &str = "crash-bundle-test-token";
const SECRET_SK: &str = "sk-crashbundletestonly0001";

#[test]
fn given_the_daemon_is_running_when_get_crash_bundle_is_called_then_it_returns_200_with_an_attachment_the_daemon_version_and_the_recorded_process_exit(
) {
    let dir = TempDir::new("export");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let status = daemon.import(
        "jarvis",
        concat!(
            r#"{"id":"idea-1","seq":1,"ts_ms":10,"org_id":"amaris","project_id":"jarvis","card_id":"crash-card","kind":{"type":"idea_captured","title":"Crash card"}}"#,
            "\n",
            r#"{"id":"exit-1","seq":2,"ts_ms":20,"org_id":"amaris","project_id":"jarvis","card_id":"crash-card","agent_id":"agent-1","kind":{"type":"blocked","reason":"process exit 9"}}"#,
            "\n",
            r#"{"id":"quiet-1","seq":2,"ts_ms":15,"org_id":"amaris","project_id":"jarvis","card_id":"quiet-card","kind":{"type":"blocked","reason":"no gates configured"}}"#,
            "\n",
        ),
    );
    assert_eq!(status, 200, "import");
    let (code, head, body) = daemon.get("/v1/orgs/amaris/projects/jarvis/crash-bundle");
    assert_eq!(code, 200, "{body}");
    let disposition = header_value(&head, "content-disposition");
    assert!(
        disposition.contains("attachment")
            && disposition.contains("jarvis-crash-bundle-jarvis.json"),
        "disposition {disposition}"
    );
    assert!(header_value(&head, "content-type").contains("application/json"));
    let bundle: serde_json::Value = serde_json::from_str(&body).expect("json");
    assert_eq!(bundle["mock"], false);
    assert_eq!(bundle["format"], "jarvis.crash_bundle.v1");
    assert_eq!(bundle["daemon_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(bundle["crashes"].as_array().map(Vec::len), Some(1));
    assert_eq!(bundle["crashes"][0]["event_id"], "exit-1");
    assert_eq!(bundle["crashes"][0]["card_id"], "crash-card");
    assert_eq!(bundle["crashes"][0]["seq"], 2);
    assert_eq!(bundle["crashes"][0]["ts_ms"], 20);
    assert_eq!(bundle["crashes"][0]["reason"], "process exit 9");
    assert_eq!(bundle["crashes"][0]["kind"], "blocked");
    let reasons: Vec<&str> = bundle["crashes"]
        .as_array()
        .expect("crashes")
        .iter()
        .filter_map(|entry| entry["reason"].as_str())
        .collect();
    assert!(!reasons
        .iter()
        .any(|reason| reason.contains("no gates configured")));
}

#[test]
fn given_a_secret_in_the_log_when_get_crash_bundle_is_called_then_the_response_body_omits_the_secret(
) {
    let dir = TempDir::new("secret");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let body = format!(
        concat!(
            r#"{{"id":"idea-1","seq":1,"ts_ms":10,"org_id":"amaris","project_id":"jarvis","card_id":"crash-card","kind":{{"type":"idea_captured","title":"leaked {sk}"}}}}"#,
            "\n",
            r#"{{"id":"exit-1","seq":2,"ts_ms":20,"org_id":"amaris","project_id":"jarvis","card_id":"crash-card","kind":{{"type":"blocked","reason":"process exit 1 token={token}"}}}}"#,
            "\n",
        ),
        sk = SECRET_SK,
        token = SECRET_TOKEN,
    );
    assert_eq!(daemon.import("jarvis", &body), 200);
    let (code, _, response) = daemon.get("/v1/orgs/amaris/projects/jarvis/crash-bundle");
    assert_eq!(code, 200);
    assert!(!response.contains(SECRET_TOKEN), "token leaked");
    assert!(!response.contains(SECRET_SK), "sk token leaked");
    assert!(response.contains("[redacted]"));
    assert!(response.contains("process exit 1"));
}

#[test]
fn given_events_for_another_org_when_get_crash_bundle_is_called_then_the_response_omits_them() {
    let dir = TempDir::new("org");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let body = concat!(
        r#"{"id":"exit-1","seq":1,"ts_ms":20,"org_id":"amaris","project_id":"jarvis","card_id":"foreign-card","kind":{"type":"blocked","reason":"process exit 1"}}"#,
        "\n",
    );
    assert_eq!(daemon.import("jarvis", body), 200);
    let (code, _, response) = daemon.get("/v1/orgs/other/projects/jarvis/crash-bundle");
    assert_eq!(code, 200);
    let bundle: serde_json::Value = serde_json::from_str(&response).expect("json");
    assert_eq!(bundle["crashes"].as_array().map(Vec::len), Some(0));
    assert_eq!(bundle["recent_events"].as_array().map(Vec::len), Some(0));
    assert!(!response.contains("foreign-card"));
    assert_eq!(bundle["mock"], false);
}

#[test]
fn given_a_clean_log_when_get_crash_bundle_is_called_then_crashes_is_empty_and_no_crash_is_invented(
) {
    let dir = TempDir::new("clean");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let (code, _, response) = daemon.get("/v1/orgs/amaris/projects/jarvis/crash-bundle");
    assert_eq!(code, 200);
    let bundle: serde_json::Value = serde_json::from_str(&response).expect("json");
    assert_eq!(bundle["crashes"].as_array().map(Vec::len), Some(0));
    assert_eq!(bundle["mock"], false);
    assert!(!response.contains("process exit"));
}

#[test]
fn given_a_daemon_crash_note_on_disk_when_get_crash_bundle_is_called_then_the_note_is_included_and_mock_is_false(
) {
    let dir = TempDir::new("note");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let notes = dir.path().join("crash-notes");
    fs::create_dir_all(&notes).expect("notes dir");
    fs::write(
        notes.join("1.json"),
        format!(
            r#"{{"source":"daemon","mock":false,"ts_ms":5,"message":"panic token={SECRET_TOKEN}","location":"main.rs:1"}}"#
        ),
    )
    .expect("note");
    fs::write(
        notes.join("stray.json"),
        r#"{"source":"adapter","mock":true,"ts_ms":1,"message":"adapter wrote this","location":""}"#,
    )
    .expect("stray");
    let (code, _, response) = daemon.get("/v1/orgs/amaris/projects/jarvis/crash-bundle");
    assert_eq!(code, 200);
    assert!(!response.contains(SECRET_TOKEN), "note secret leaked");
    assert!(!response.contains("adapter wrote this"));
    let bundle: serde_json::Value = serde_json::from_str(&response).expect("json");
    assert_eq!(bundle["mock"], false);
    assert_eq!(bundle["daemon_notes"].as_array().map(Vec::len), Some(1));
    assert_eq!(bundle["daemon_notes"][0]["mock"], false);
    assert_eq!(bundle["daemon_notes"][0]["source"], "daemon");
    assert!(bundle["daemon_notes"][0]["message"]
        .as_str()
        .unwrap_or("")
        .contains("[redacted]"));
}

#[test]
fn given_an_empty_org_id_when_get_crash_bundle_is_called_then_the_status_is_400() {
    let dir = TempDir::new("scope");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let (code, _, body) = daemon.get("/v1/orgs/%20/projects/jarvis/crash-bundle");
    assert_eq!(code, 400, "{body}");
    let (code, _, body) = daemon.get("/v1/orgs/../projects/jarvis/crash-bundle");
    assert_eq!(code, 400, "{body}");
}

#[test]
fn given_a_blank_or_dotdot_project_id_when_get_crash_bundle_is_called_then_the_status_is_400() {
    let dir = TempDir::new("project-scope");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let (code, _, body) = daemon.get("/v1/orgs/amaris/projects/%20/crash-bundle");
    assert_eq!(code, 400, "{body}");
    let (code, _, body) = daemon.get("/v1/orgs/amaris/projects/../crash-bundle");
    assert_eq!(code, 400, "{body}");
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
                let (stdout, stderr) = self.output();
                panic!("jarvisd exited before health\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            match exchange(self.port, "GET", "/v1/health", None) {
                Ok((200, _, _)) => return,
                Ok((status, _, body)) => last = format!("{status} {body}"),
                Err(err) => last = err,
            }
            thread::sleep(Duration::from_millis(30));
        }
        self.kill_and_reap();
        let (stdout, stderr) = self.output();
        panic!("GET /v1/health failed ({last})\nstdout:\n{stdout}\nstderr:\n{stderr}");
    }

    fn import(&mut self, project: &str, body: &str) -> u16 {
        let path = format!("/v1/projects/{project}/import");
        match exchange(self.port, "POST", &path, Some(body.as_bytes())) {
            Ok((status, _, _)) => status,
            Err(err) => panic!("import failed: {err}"),
        }
    }

    fn get(&mut self, path: &str) -> (u16, String, String) {
        match exchange(self.port, "GET", path, None) {
            Ok(response) => response,
            Err(err) => {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!("GET {path} failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
        }
    }

    fn output(&mut self) -> (String, String) {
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
        self.kill_and_reap();
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn header_value(head: &str, name: &str) -> String {
    head.lines()
        .skip(1)
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            if key.eq_ignore_ascii_case(name) {
                Some(value.trim().to_owned())
            } else {
                None
            }
        })
        .unwrap_or_default()
}

fn exchange(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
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
    let payload = body.unwrap_or(&[]);
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccept: application/json\r\n\r\n",
        payload.len()
    );
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    stream.write_all(payload).map_err(|err| err.to_string())?;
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
            "jarvis-crash-{label}-{}-{nanos}",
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
