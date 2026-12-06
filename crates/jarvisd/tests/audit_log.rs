//! `GET /v1/projects/{id}/audit` reads the log. It does not append.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

const LOG: &str = r#"{"id":"a-idea","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"idea_captured","title":"Audit card"}}
{"id":"a-spec","seq":2,"ts_ms":2,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"spec_approved","spec_ref":"openspec/changes/audit","size":"s"}}
{"id":"a-ready","seq":3,"ts_ms":3,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"task_ready"}}
{"id":"a-start","seq":4,"ts_ms":4,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"agent_started","family":"anthropic","workspace":{"kind":"worktree","path":"/tmp/audit"},"branch":"jarvis/audit-card"}}
{"id":"a-done","seq":5,"ts_ms":5,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"agent_finished"}}
{"id":"a-review","seq":6,"ts_ms":6,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"vera","kind":{"type":"review_verdict","family":"open_ai","passed":true,"head_sha":"abc"}}
{"id":"a-qa","seq":7,"ts_ms":7,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"qa","kind":{"type":"qa_result","passed":true,"evidence":"qa/audit"}}
{"id":"a-ci","seq":8,"ts_ms":8,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"ci_result","passed":true}}
{"id":"a-approve","seq":9,"ts_ms":9,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"tony","kind":{"type":"merge_approved","by":"tony"}}
{"id":"a-merge","seq":10,"ts_ms":10,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"merged","sha":"abc"}}
{"id":"a-deploy","seq":11,"ts_ms":11,"org_id":"amaris","project_id":"jarvis","card_id":"audit-card","agent_id":"devon","kind":{"type":"deployed","env":"prod"}}
"#;

/// Given a stored card reaches deploy, when GET /v1/projects/jarvis/audit is called, then approval, merge, and deploy rows are listed and a second GET is identical.
#[test]
fn get_v1_projects_audit_lists_stored_approvals_merges_and_deploys_without_appending() {
    let data = temp_dir("audit");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&[
        "--port",
        &port.to_string(),
        "--data-dir",
        &data.display().to_string(),
    ]);
    daemon.wait_until_accepting(port);

    let (status, _, body) = http(port, "POST", "/v1/projects/jarvis/import", Some(LOG));
    assert_eq!(status, 200, "{body}");
    let imported: Value = serde_json::from_str(&body).expect("import json");
    assert_eq!(imported["stored"].as_u64(), Some(11), "{body}");
    assert_eq!(imported["rejections"].as_u64(), Some(0), "{body}");

    let (status, headers, first) = http(port, "GET", "/v1/projects/jarvis/audit", None);
    assert_eq!(status, 200, "{first}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "{headers}"
    );
    let (status, _, second) = http(port, "GET", "/v1/projects/jarvis/audit", None);
    assert_eq!(status, 200, "{second}");
    assert_eq!(first, second, "a read changed the audit document");

    let document: Value = serde_json::from_str(&first).expect("audit json");
    assert_eq!(document["project_id"], "jarvis");
    let rows = document["rows"].as_array().expect("rows");
    let action = |id: &str| {
        rows.iter()
            .find(|row| row["id"] == id)
            .unwrap_or_else(|| panic!("missing {id} in {first}"))
    };
    assert_eq!(action("a-spec")["category"], "approval");
    assert_eq!(action("a-spec")["action"], "spec_approved");
    assert_eq!(action("a-spec")["source"], "event_log");
    assert_eq!(action("a-approve")["category"], "approval");
    assert_eq!(action("a-approve")["actor"], "tony");
    assert_eq!(action("a-merge")["category"], "merge");
    assert_eq!(action("a-merge")["summary"], "sha abc");
    assert_eq!(action("a-deploy")["category"], "deploy");
    assert!(rows.iter().all(|row| row["id"] != "a-idea"));
    assert!(rows.iter().all(|row| row["id"] != "a-review"));
    assert_eq!(document["counts"]["approval"].as_u64(), Some(2));
    assert_eq!(document["counts"]["merge"].as_u64(), Some(1));
    assert_eq!(document["counts"]["deploy"].as_u64(), Some(1));
    assert_eq!(document["counts"]["secret_access"].as_u64(), Some(0));
    assert_eq!(document["counts"]["plugin_install"].as_u64(), Some(0));
    let gaps = document["gaps"].as_array().expect("gaps");
    assert!(gaps.iter().any(|gap| gap == "secret_access"));
    assert!(gaps.iter().any(|gap| gap == "plugin_install"));
    assert!(rows.iter().any(|row| {
        row["source"] == "enterprise"
            && row["action"] == "org_created"
            && row["org_id"] == "local"
            && row["category"] == "recorded"
    }));
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(args)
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
        "jarvisd-audit-log-{label}-{}-{nanos}",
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
    let mut chunk = [0_u8; 4096];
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
