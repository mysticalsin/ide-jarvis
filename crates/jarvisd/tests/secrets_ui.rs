//! Daemon surface for the workspace provider secrets stub.
//!
//! GET returns the name catalog. POST drops the body and refuses it. The
//! posted marker must be absent from the response, the process output, and
//! the data directory.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// GET /v1/workspace/secrets returns the MOCK catalog and no credential field.
#[test]
fn get_v1_workspace_secrets_returns_the_mock_catalog_without_values() {
    let data = temp_dir("get");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port);
    daemon.wait_until_accepting(port);

    let (status, headers, body) = http(port, "GET", "/v1/workspace/secrets", None);
    assert_eq!(status, 200, "{body}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "{headers}"
    );
    let document: Value = serde_json::from_str(&body).expect("json");
    assert_eq!(document["label"].as_str(), Some("MOCK"));
    assert_eq!(document["stores_values"].as_bool(), Some(false));
    assert_eq!(document["writes_git"].as_bool(), Some(false));
    assert_eq!(document["copies_user_environment"].as_bool(), Some(false));
    assert!(document["note"].as_str().unwrap_or("").contains("MOCK"));
    assert_no_secret_keys(&document);
    let ids: Vec<&str> = document["providers"]
        .as_array()
        .expect("providers")
        .iter()
        .map(|provider| provider["id"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(
        ids,
        vec![
            "worktree",
            "container",
            "firecracker",
            "apple_vz",
            "ssh",
            "daytona",
            "e2b"
        ]
    );
    assert_eq!(
        document["preview"]["injected_names"][0].as_str(),
        Some("MODEL_TOKEN")
    );
    assert_eq!(
        document["preview"]["omitted_names"][0].as_str(),
        Some("REGISTRY_TOKEN")
    );
    assert_eq!(
        document["preview"]["unavailable_names"][0].as_str(),
        Some("MISSING_SLOT")
    );
    assert!(!body.contains("\"bound\":true"));
}

/// POST /v1/workspace/secrets rejects a credential and does not write it.
#[test]
fn post_v1_workspace_secrets_rejects_a_value_and_does_not_write_it() {
    let data = temp_dir("post");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port);
    daemon.wait_until_accepting(port);

    let marker = ["fixture", "value", "not", "stored"].join("-");
    let payload = format!(r#"{{"name":"MODEL_TOKEN","value":"{marker}"}}"#);
    let (status, _, body) = http(port, "POST", "/v1/workspace/secrets", Some(&payload));
    assert_eq!(status, 400, "{body}");
    let document: Value = serde_json::from_str(&body).expect("json");
    assert_eq!(document["error"].as_str(), Some("secret_values_not_stored"));
    assert_eq!(document["label"].as_str(), Some("MOCK"));
    assert_eq!(document["stores_values"].as_bool(), Some(false));
    assert_eq!(document["writes_git"].as_bool(), Some(false));
    assert!(!body.contains(&marker), "response echoed the posted body");

    daemon.kill_and_reap();
    let (stdout, stderr) = daemon.output();
    assert!(!stdout.contains(&marker), "stdout kept the posted body");
    assert!(!stderr.contains(&marker), "stderr kept the posted body");
    assert!(
        !tree_contains(&data, marker.as_bytes()),
        "data dir kept the posted body"
    );
}

fn assert_no_secret_keys(value: &Value) {
    match value {
        Value::Object(map) => {
            for key in [
                "value",
                "secret_value",
                "api_key",
                "password",
                "private_key",
                "credential",
                "token",
            ] {
                assert!(!map.contains_key(key), "response has a {key} field");
            }
            for child in map.values() {
                assert_no_secret_keys(child);
            }
        }
        Value::Array(items) => {
            for child in items {
                assert_no_secret_keys(child);
            }
        }
        _ => {}
    }
}

fn tree_contains(dir: &Path, needle: &[u8]) -> bool {
    let entries = fs::read_dir(dir).expect("read dir");
    for entry in entries {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            if tree_contains(&path, needle) {
                return true;
            }
        } else if fs::read(&path)
            .unwrap_or_default()
            .windows(needle.len())
            .any(|window| window == needle)
        {
            return true;
        }
    }
    false
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data: &Path, port: u16) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                &data.display().to_string(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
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
        "jarvisd-secrets-{label}-{}-{nanos}",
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

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String, String) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("read timeout");
    let payload = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
        payload.len()
    );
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
