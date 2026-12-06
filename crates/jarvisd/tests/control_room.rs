//! HTTP acceptance for the E7 Control Room routes.
//!
//! The daemon process is the real `jarvisd` binary. SSH attach is MOCK.
//! Process numbers come from a live `/proc` read of `sleep`.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const HOST_SHELL: &str = "agent shells run only inside the card workspace";
const MOCK_REASON: &str =
    "SSH attach is not connected. The host is registered and no session is opened.";

struct Daemon {
    child: std::process::Child,
    port: u16,
    data: PathBuf,
}

impl Daemon {
    fn spawn(data: &Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self {
            child,
            port,
            data: data.to_path_buf(),
        };
        daemon.wait_ready();
        daemon
    }

    fn wait_ready(&self) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if http(self.port, "GET", "/v1/health", None).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("jarvisd did not become ready");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        http(self.port, method, path, body).unwrap_or_else(|err| panic!("{method} {path}: {err}"))
    }

    fn restart(mut self) -> Self {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let data = self.data.clone();
        // Prevent Drop from killing the replacement.
        self.child = Command::new("/bin/true").spawn().unwrap();
        drop(self);
        Self::spawn(&data)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    use std::net::TcpStream;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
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

fn temp(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "jarvis-e7-http-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// FR-6.4 The system shall track per session: PID tree, cwd, last command, exit codes, listening ports, CPU and memory.
#[test]
fn fr_6_4_inspect_route_measures_a_live_process_inside_the_workspace_and_refuses_the_host() {
    let root = temp("inspect");
    let workspace = root.join("workspace");
    let elsewhere = root.join("elsewhere");
    fs::create_dir_all(&workspace).unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    let daemon = Daemon::spawn(&root.join("data"));
    let mut sleep = Command::new("sleep")
        .arg("30")
        .current_dir(&workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (status, body) = daemon.http(
        "POST",
        "/v1/control/sessions/live/inspect",
        Some(
            &json!({
                "pid": sleep.id(),
                "workspace_root": workspace,
                "card_id": "c1",
                "project_id": "jarvis",
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 200, "{body}");
    let parsed: Value = serde_json::from_str(&body).unwrap();
    let process = &parsed["process"];
    assert!(
        process["command"].as_str().unwrap().contains("sleep"),
        "{body}"
    );
    assert!(process["rss_bytes"].as_u64().unwrap() > 0, "{body}");
    assert_eq!(process["pid"].as_u64().unwrap(), u64::from(sleep.id()));
    assert_eq!(process["exited"].as_bool(), Some(false));
    assert!(process["cpu_ticks"].is_u64(), "{body}");
    assert!(process["listening_ports"].is_array(), "{body}");
    assert_eq!(
        process["tree"]["pid"].as_u64().unwrap(),
        u64::from(sleep.id())
    );
    assert_eq!(
        process["cwd"].as_str().unwrap(),
        fs::canonicalize(&workspace).unwrap().display().to_string()
    );

    sleep.kill().unwrap();
    let waited = sleep.wait().unwrap();
    let (status, body) = daemon.http(
        "POST",
        "/v1/control/sessions/live/exit",
        Some(&json!({ "code": waited.code() }).to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let noted: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(noted["exited"].as_bool(), Some(true));
    assert_eq!(noted["exit_code"], json!(waited.code()));

    let mut outside = Command::new("sleep")
        .arg("30")
        .current_dir(&elsewhere)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (status, body) = daemon.http(
        "POST",
        "/v1/control/sessions/host/inspect",
        Some(
            &json!({
                "pid": outside.id(),
                "workspace_root": workspace,
                "card_id": "c1",
                "project_id": "jarvis",
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 403, "{body}");
    assert_eq!(body, format!("{{\"error\":\"{HOST_SHELL}\"}}"));
    outside.kill().unwrap();
    let _ = outside.wait();
}

/// FR-6.5 The system shall register SSH hosts and workspace VMs. Live attach stays MOCK.
#[test]
fn fr_6_5_ssh_routes_store_hosts_and_attach_is_mock() {
    let root = temp("ssh");
    let data = root.join("data");
    let secret = root.join("identity");
    fs::write(&secret, "SENTINEL-FILE-BYTES").unwrap();
    let daemon = Daemon::spawn(&data);
    let (status, body) = daemon.http(
        "POST",
        "/v1/control/ssh/hosts",
        Some(
            &json!({
                "label": "build box",
                "user": "dev",
                "hostname": "shell.example",
                "port": 22,
                "kind": "ssh",
                "card_id": "c1",
                "identity_path": secret,
                "private_key": "SENTINEL-KEY-MATERIAL"
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 422, "{body}");
    assert!(!body.contains("SENTINEL-KEY-MATERIAL"), "{body}");

    let (status, body) = daemon.http(
        "POST",
        "/v1/control/ssh/hosts",
        Some(
            &json!({
                "label": "build box",
                "user": "dev",
                "hostname": "shell.example",
                "port": 22,
                "kind": "ssh",
                "card_id": "c1",
                "identity_path": secret,
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 201, "{body}");
    let host: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(host["connection"], "MOCK");
    assert_eq!(host["spawned"], false);
    assert!(!body.contains("SENTINEL-FILE-BYTES"), "{body}");
    let id = host["id"].as_str().unwrap().to_owned();

    let (status, _) = daemon.http(
        "POST",
        "/v1/control/ssh/hosts",
        Some(
            &json!({
                "label": "card vm",
                "user": "dev",
                "hostname": "vm.example",
                "kind": "workspace_vm",
                "card_id": "c1",
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 201);
    let (status, body) = daemon.http(
        "POST",
        "/v1/control/ssh/hosts",
        Some(
            &json!({
                "label": "loopback",
                "user": "dev",
                "hostname": "127.0.0.1",
                "card_id": "c1",
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 201, "{body}");
    let local: Value = serde_json::from_str(&body).unwrap();
    let local_id = local["id"].as_str().unwrap();

    let started = Instant::now();
    let (status, body) = daemon.http(
        "POST",
        &format!("/v1/control/ssh/hosts/{id}/attach"),
        Some(&json!({ "owner": "agent", "card_id": "c1" }).to_string()),
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "attach took {:?}",
        started.elapsed()
    );
    assert_eq!(status, 501, "{body}");
    let attached: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(attached["connection"], "MOCK");
    assert_eq!(attached["spawned"], false);
    assert_eq!(attached["reason"], MOCK_REASON);

    let (status, body) = daemon.http(
        "POST",
        &format!("/v1/control/ssh/hosts/{local_id}/attach"),
        Some(&json!({ "owner": "agent", "card_id": "c1" }).to_string()),
    );
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["error"],
        HOST_SHELL
    );
    assert!(!body.contains("MOCK"), "{body}");

    let stored = fs::read_to_string(data.join("control").join("room.json")).unwrap();
    assert!(!stored.contains("SENTINEL-FILE-BYTES"));
    assert!(!stored.contains("\"connection\""));
    assert!(stored.contains("shell.example"));
    assert!(stored.contains("vm.example"));

    let daemon = daemon.restart();
    let (status, body) = daemon.http("GET", "/v1/control/ssh/hosts", None);
    assert_eq!(status, 200, "{body}");
    let listed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(listed["hosts"].as_array().unwrap().len(), 3);
    assert!(listed["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .all(|host| host["connection"] == "MOCK" && host["spawned"] == false));
}

/// FR-6.6 The system shall keep searchable scrollback per session for 7 days by default.
#[test]
fn fr_6_6_scrollback_route_searches_and_defaults_to_7_days() {
    let root = temp("scroll");
    let daemon = Daemon::spawn(&root.join("data"));
    let (status, body) = daemon.http("GET", "/v1/control/summary", None);
    assert_eq!(status, 200, "{body}");
    let summary: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(summary["retention_days"], 7);
    assert_eq!(summary["retention_secs"], 7 * 24 * 60 * 60);
    assert_eq!(summary["ssh_attach"], "MOCK");

    let now = 1_700_000_000_000_i64;
    let window = 7 * 24 * 60 * 60 * 1000;
    let (status, body) = daemon.http(
        "POST",
        "/v1/control/scrollback/s1",
        Some(
            &json!({
                "text": "kept-edge\nalso-kept",
                "ts_ms": now - window,
                "now_ms": now,
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 201, "{body}");
    let (status, _) = daemon.http(
        "POST",
        "/v1/control/scrollback/s1",
        Some(
            &json!({
                "text": "dropped-edge",
                "ts_ms": now - window - 1,
                "now_ms": now,
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 201);
    let (status, _) = daemon.http(
        "POST",
        "/v1/control/scrollback/s1",
        Some(&json!({ "text": "Listening on PORT", "ts_ms": now, "now_ms": now }).to_string()),
    );
    assert_eq!(status, 201);
    let (status, body) = daemon.http(
        "GET",
        &format!("/v1/control/scrollback/s1?q=port&now_ms={now}"),
        None,
    );
    assert_eq!(status, 200, "{body}");
    let page: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(page["retention_secs"], 7 * 24 * 60 * 60);
    assert_eq!(page["lines"].as_array().unwrap().len(), 1);
    assert_eq!(page["lines"][0]["text"], "Listening on PORT");
    let (status, body) = daemon.http(
        "GET",
        &format!("/v1/control/scrollback/s1?now_ms={now}"),
        None,
    );
    assert_eq!(status, 200, "{body}");
    let all: Value = serde_json::from_str(&body).unwrap();
    let texts: Vec<&str> = all["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["text"].as_str().unwrap())
        .collect();
    assert!(texts.contains(&"kept-edge"));
    assert!(texts.contains(&"also-kept"));
    assert!(!texts.contains(&"dropped-edge"));
}

/// FR-6.7 If two sessions try to bind the same port, the conflict shows on both and suggests the next free port.
#[test]
fn fr_6_7_port_routes_report_the_conflict_on_both_sessions() {
    let root = temp("ports");
    let daemon = Daemon::spawn(&root.join("data"));
    let (status, body) = daemon.http(
        "POST",
        "/v1/control/ports/claim",
        Some(&json!({ "session_id": "lane-a", "port": 4000 }).to_string()),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["conflict"],
        false
    );
    let (status, body) = daemon.http(
        "POST",
        "/v1/control/ports/claim",
        Some(&json!({ "session_id": "lane-b", "port": 4000 }).to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let claim: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(claim["conflict"], true);
    assert_eq!(claim["suggested_port"], 4001);
    assert_eq!(claim["sessions"], json!(["lane-a", "lane-b"]));
    let (status, body) = daemon.http("GET", "/v1/control/ports/conflicts", None);
    assert_eq!(status, 200, "{body}");
    let conflicts: Value = serde_json::from_str(&body).unwrap();
    let conflict = &conflicts["conflicts"][0];
    assert_eq!(conflict["port"], 4000);
    assert_eq!(conflict["suggested_port"], 4001);
    assert_eq!(conflict["sessions"], json!(["lane-a", "lane-b"]));
}

/// FR-6.8 The system shall never give an agent a shell on the host; agent terminals run inside the card's workspace.
#[test]
fn fr_6_8_shell_route_refuses_the_host_and_records_no_spawn_inside_the_workspace() {
    let root = temp("shell");
    let workspace = root.join("workspace");
    let other = root.join("other");
    fs::create_dir_all(&workspace).unwrap();
    fs::create_dir_all(other.join("sub")).unwrap();
    let workspace = fs::canonicalize(&workspace).unwrap();
    let other = fs::canonicalize(&other).unwrap();
    let data = root.join("data");
    let daemon = Daemon::spawn(&data);

    let log = [
        event(
            1,
            "idea_captured",
            json!({ "type": "idea_captured", "title": "Bound" }),
        ),
        event(
            2,
            "spec_approved",
            json!({ "type": "spec_approved", "spec_ref": "specs/bound.md", "size": "s" }),
        ),
        event(3, "task_ready", json!({ "type": "task_ready" })),
        event(
            4,
            "agent_started",
            json!({
                "type": "agent_started",
                "family": "anthropic",
                "workspace": { "kind": "worktree", "path": workspace },
                "branch": "jarvis/c-bound",
            }),
        ),
    ]
    .join("\n");
    let (status, body) = daemon.http("POST", "/v1/projects/jarvis/import", Some(&log));
    assert_eq!(status, 200, "{body}");
    let imported: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(imported["rejections"], 0, "{body}");

    let (status, body) = daemon.http(
        "POST",
        "/v1/control/shells",
        Some(
            &json!({
                "owner": "agent",
                "card_id": "c-bound",
                "project_id": "jarvis",
                "cwd": other.join("sub"),
                "workspace_root": other,
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 403, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["error"],
        HOST_SHELL
    );

    let (status, body) = daemon.http(
        "POST",
        "/v1/control/shells",
        Some(
            &json!({
                "owner": "agent",
                "card_id": "c-bound",
                "project_id": "jarvis",
                "cwd": workspace,
                "workspace_root": workspace,
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 201, "{body}");
    let placed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(placed["allowed"], true);
    assert_eq!(placed["spawned"], false);
    assert_eq!(placed["owner"], "agent");
}

fn event(seq: u64, id: &str, kind: Value) -> String {
    json!({
        "id": format!("e-{id}"),
        "seq": seq,
        "ts_ms": seq,
        "org_id": "amaris",
        "project_id": "jarvis",
        "card_id": "c-bound",
        "kind": kind,
    })
    .to_string()
}
