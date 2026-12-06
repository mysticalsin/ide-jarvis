//! Daemon surface for the enterprise flag.
//!
//! The binary is the real `jarvisd`. With the flag unset, `GET /v1/enterprise`
//! reports the single-org release and migration 1 is on disk.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_rbac::{list_tables, DEFAULT_ORG_ID, ENTERPRISE_RBAC_ENV};

/// Given the daemon starts without JARVIS_ENTERPRISE_RBAC, when GET /v1/enterprise is called, then the mode is single-org and migration 1 is applied.
#[test]
fn given_the_daemon_starts_without_jarvis_enterprise_rbac_when_get_v1_enterprise_is_called_then_the_mode_is_single_org(
) {
    let data = temp_dir("single");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &[
            "--port",
            &port.to_string(),
            "--data-dir",
            &data.display().to_string(),
        ],
        None,
    );
    daemon.wait_until_accepting(port);

    let (health, _, health_body) = http(port, "GET", "/v1/health", None);
    assert_eq!(health, 200, "{health_body}");
    assert_eq!(
        health_body,
        format!(
            r#"{{"status":"ok","version":"{}"}}"#,
            env!("CARGO_PKG_VERSION")
        )
    );

    let (status, headers, body) = http(port, "GET", "/v1/enterprise", None);
    assert_eq!(status, 200, "{body}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "{headers}"
    );
    assert_eq!(
        body,
        format!(
            r#"{{"multi_org_rbac":false,"mode":"single-org","default_org_id":"{DEFAULT_ORG_ID}","migration":1}}"#
        )
    );

    let db = data.join("enterprise.sqlite");
    assert!(db.is_file(), "daemon did not write {}", db.display());
    drop(daemon);
    let tables = list_tables(&db).expect("read migration");
    assert!(tables.iter().any(|name| name == "organizations"));
    assert!(tables.iter().any(|name| name == "memberships"));
    assert!(tables.iter().any(|name| name == "audit_entries"));
    assert!(!tables.iter().any(|name| name == "events"));
}

/// Given the daemon has seeded the local org, when GET /v1/enterprise/audit is called, then the body lists the stored org_created row and labels the stub MOCK.
#[test]
fn given_the_daemon_has_seeded_the_local_org_when_get_v1_enterprise_audit_is_called_then_the_stored_org_created_row_is_listed(
) {
    let data = temp_dir("audit-local");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &[
            "--port",
            &port.to_string(),
            "--data-dir",
            &data.display().to_string(),
        ],
        None,
    );
    daemon.wait_until_accepting(port);

    let (status, headers, body) = http(port, "GET", "/v1/enterprise/audit", None);
    assert_eq!(status, 200, "{body}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "{headers}"
    );
    let first = audit_log(&body);
    assert_eq!(first["label"], "MOCK");
    assert_eq!(first["source"], "audit_entries");
    assert_eq!(first["coverage"], "stored_rows_only");
    assert_eq!(first["checks_applied"].as_bool(), Some(false));
    assert_eq!(first["multi_org_rbac"], false);
    assert_eq!(first["org_id"], DEFAULT_ORG_ID);
    assert!(
        first["note"]
            .as_str()
            .unwrap_or("")
            .contains("audit_entries already stored"),
        "{body}"
    );
    let entries = first["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 1, "{body}");
    assert_eq!(entries[0]["action"], "org_created");
    assert_eq!(entries[0]["actor_kind"], "system");
    assert_eq!(entries[0]["actor_id"], "migration");
    assert_eq!(entries[0]["org_id"], DEFAULT_ORG_ID);
    assert_eq!(entries[0]["body"], r#"{"name":"Local"}"#);
    assert!(entries[0]["ts_ms"].as_i64().unwrap_or(0) > 0);
    let actions: Vec<&str> = entries
        .iter()
        .filter_map(|row| row["action"].as_str())
        .collect();
    assert_eq!(actions, ["org_created"]);

    let (again_status, _, again) = http(port, "GET", "/v1/enterprise/audit?org_id=local", None);
    assert_eq!(again_status, 200, "{again}");
    let second = audit_log(&again);
    assert_eq!(second["entries"], first["entries"], "{again}");
    drop(daemon);
}

/// Given the enterprise flag is unset and the org is not local, when GET /v1/enterprise/audit is called, then the status is 404.
#[test]
fn given_the_enterprise_flag_is_unset_and_the_org_is_not_local_when_get_v1_enterprise_audit_is_called_then_the_status_is_404(
) {
    let data = temp_dir("audit-other");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &[
            "--port",
            &port.to_string(),
            "--data-dir",
            &data.display().to_string(),
        ],
        None,
    );
    daemon.wait_until_accepting(port);
    let (status, _, body) = http(port, "GET", "/v1/enterprise/audit?org_id=acme", None);
    assert_eq!(status, 404, "{body}");
    assert_eq!(body, r#"{"error":"not_found"}"#);
    drop(daemon);
}

/// Given JARVIS_ENTERPRISE_RBAC=1 and the org is absent, when GET /v1/enterprise/audit is called, then the status is 404 and the local seed row is still readable.
#[test]
fn given_jarvis_enterprise_rbac_is_1_and_the_org_is_absent_when_get_v1_enterprise_audit_is_called_then_the_status_is_404(
) {
    let data = temp_dir("audit-multi");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &[
            "--port",
            &port.to_string(),
            "--data-dir",
            &data.display().to_string(),
        ],
        Some("1"),
    );
    daemon.wait_until_accepting(port);
    let (missing, _, missing_body) = http(port, "GET", "/v1/enterprise/audit?org_id=acme", None);
    assert_eq!(missing, 404, "{missing_body}");
    assert_eq!(missing_body, r#"{"error":"not_found"}"#);

    let (status, _, body) = http(port, "GET", "/v1/enterprise/audit", None);
    assert_eq!(status, 200, "{body}");
    let log = audit_log(&body);
    assert_eq!(log["label"], "MOCK");
    assert_eq!(log["multi_org_rbac"], true);
    assert_eq!(log["checks_applied"].as_bool(), Some(false));
    assert_eq!(log["entries"][0]["action"], "org_created");
    drop(daemon);
}

/// Given JARVIS_ENTERPRISE_RBAC=1, when GET /v1/enterprise is called, then the mode is multi-org.
#[test]
fn given_jarvis_enterprise_rbac_is_1_when_get_v1_enterprise_is_called_then_the_mode_is_multi_org() {
    let data = temp_dir("multi");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &[
            "--port",
            &port.to_string(),
            "--data-dir",
            &data.display().to_string(),
        ],
        Some("1"),
    );
    daemon.wait_until_accepting(port);
    let (status, _, body) = http(port, "GET", "/v1/enterprise", None);
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        format!(
            r#"{{"multi_org_rbac":true,"mode":"multi-org","default_org_id":"{DEFAULT_ORG_ID}","migration":1}}"#
        )
    );
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(args: &[&str], enterprise_flag: Option<&str>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove(ENTERPRISE_RBAC_ENV);
        if let Some(value) = enterprise_flag {
            command.env(ENTERPRISE_RBAC_ENV, value);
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
        "jarvisd-enterprise-{label}-{}-{nanos}",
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
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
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

fn audit_log(body: &str) -> serde_json::Value {
    serde_json::from_str(body).unwrap_or_else(|err| panic!("audit json: {err}: {body}"))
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
