//! FR-4.3–FR-4.6 against the daemon. Each test name states its criterion.
//!
//! Hire, run snapshots, permission events, and unexpected exits are real HTTP
//! calls. The process field is `MOCK` because the daemon does not spawn an
//! agent binary.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use jarvis_events::{Correlation, Envelope, EventKind, TaskSize};
use serde_json::{json, Value};

struct Daemon {
    child: std::process::Child,
    port: u16,
}

impl Daemon {
    fn spawn(data: &std::path::Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let daemon = Self { child, port };
        daemon.wait_ready();
        daemon
    }

    fn wait_ready(&self) {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if http(self.port, "GET", "/v1/health", None).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("jarvisd did not become ready");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        http(self.port, method, path, body)
            .unwrap_or_else(|err| panic!("{method} {path} failed: {err}"))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    let mut stream =
        std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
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

fn ready_card(card: &str) -> String {
    let kinds = [
        EventKind::IdeaCaptured { title: card.into() },
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/c".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
        EventKind::TaskReady,
    ];
    kinds
        .into_iter()
        .enumerate()
        .map(|(index, kind)| {
            let seq = index as u64 + 1;
            let event = Envelope {
                id: format!("{card}-{seq}"),
                seq,
                ts_ms: seq as i64,
                corr: Correlation {
                    org_id: "amaris".into(),
                    project_id: "jarvis".into(),
                    card_id: card.into(),
                    ..Correlation::default()
                },
                kind,
            };
            serde_json::to_string(&event).unwrap()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn hire_body() -> String {
    json!({
        "org_id": "amaris",
        "project_id": "jarvis",
        "name": "Devon",
        "role": "builder",
        "avatar": "comet-blue",
        "runtime": "codex",
        "model": "gpt-5.2",
        "fallback_model": "gpt-5.1",
        "harness_version": "harness-9.9.9+build.3",
        "skills": ["review", "gates"],
        "mcp_tools": ["github"],
        "workspace_type": "worktree",
        "permissions": {
            "file_write_outside_workspace": "ask",
            "command": "ask",
            "network": "deny",
            "secret": "ask"
        },
        "budget": { "per_task_usd_micros": 500000, "per_day_usd_micros": 5000000 }
    })
    .to_string()
}

fn run_body(card: &str) -> String {
    json!({
        "org_id": "amaris",
        "project_id": "jarvis",
        "card_id": card,
        "workspace_id": "/data/worktrees/c1",
        "branch": "jarvis/c1-fix",
        "model_id": "gpt-5.2",
        "adapter_version": "adapter-1.2.3",
        "workspace_snapshot_id": "snap-abc"
    })
    .to_string()
}

fn json_body(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|err| panic!("json: {err} in {raw}"))
}

fn card<'a>(board: &'a Value, id: &str) -> &'a Value {
    board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|lane| lane["cards"].as_array())
        .flatten()
        .find(|card| card["id"] == id)
        .unwrap_or_else(|| panic!("missing card {id} in {board}"))
}

/// FR-4.3–FR-4.6 The daemon hires an agent, records the run snapshot, emits a typed permission request, and on unexpected exit emits blocked with the exit code, the last 200 lines, and a restart in the same workspace.
#[test]
fn fr_4_3_through_4_6_daemon_hires_records_the_run_emits_permission_and_blocked_with_restart() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("registry-daemon");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let daemon = Daemon::spawn(&dir);

    let (code, imported) = daemon.http(
        "POST",
        "/v1/projects/jarvis/import",
        Some(&ready_card("c1")),
    );
    assert_eq!(code, 200, "{imported}");

    let (code, hired_raw) = daemon.http("POST", "/v1/registry/agents", Some(&hire_body()));
    assert_eq!(code, 201, "{hired_raw}");
    let hired = json_body(&hired_raw);
    assert_eq!(hired["name"], "Devon");
    assert_eq!(hired["role"], "builder");
    assert_eq!(hired["avatar"], "comet-blue");
    assert_eq!(hired["runtime"], "codex");
    assert_eq!(hired["model"], "gpt-5.2");
    assert_eq!(hired["fallback_model"], "gpt-5.1");
    assert_eq!(hired["harness_version"], "harness-9.9.9+build.3");
    assert_eq!(hired["skills"], json!(["review", "gates"]));
    assert_eq!(hired["mcp_tools"], json!(["github"]));
    assert_eq!(hired["workspace_type"], "worktree");
    assert_eq!(hired["permissions"]["command"], "ask");
    assert_eq!(hired["permissions"]["network"], "deny");
    assert_eq!(hired["budget"]["per_task_usd_micros"], 500_000);
    assert_eq!(hired["budget"]["per_day_usd_micros"], 5_000_000);
    let agent_id = hired["id"].as_str().unwrap();

    let (code, listed_raw) = daemon.http(
        "GET",
        "/v1/registry/agents?org_id=amaris&project_id=jarvis",
        None,
    );
    assert_eq!(code, 200, "{listed_raw}");
    let listed = json_body(&listed_raw);
    assert_eq!(listed["agents"][0]["id"], agent_id);

    let (code, run_raw) = daemon.http(
        "POST",
        &format!("/v1/registry/agents/{agent_id}/runs"),
        Some(&run_body("c1")),
    );
    assert_eq!(code, 201, "{run_raw}");
    let started = json_body(&run_raw);
    assert_eq!(started["process"], "MOCK");
    assert_eq!(started["run"]["harness_version"], "harness-9.9.9+build.3");
    assert_eq!(started["run"]["model_id"], "gpt-5.2");
    assert_eq!(started["run"]["adapter_version"], "adapter-1.2.3");
    assert_eq!(started["run"]["workspace_snapshot_id"], "snap-abc");
    let run_id = started["run"]["run_id"].as_str().unwrap();

    let board = json_body(&daemon.http("GET", "/v1/projects/jarvis/board", None).1);
    let working = card(&board, "c1");
    assert_eq!(working["lane"], "working");

    let (code, permission_raw) = daemon.http(
        "POST",
        &format!("/v1/registry/runs/{run_id}/permission"),
        Some(
            &json!({
                "text": "allow cargo test",
                "request_kind": "command"
            })
            .to_string(),
        ),
    );
    assert_eq!(code, 201, "{permission_raw}");
    let permission = json_body(&permission_raw);
    assert_eq!(permission["text"], "allow cargo test");
    assert_eq!(permission["request_kind"], "command");
    assert_eq!(permission["reason"], "allow cargo test");

    let board = json_body(&daemon.http("GET", "/v1/projects/jarvis/board", None).1);
    let needs = card(&board, "c1");
    assert_eq!(needs["lane"], "needs_you");
    assert_eq!(needs["needs_input"], "allow cargo test");

    let lines: Vec<String> = (0..205).map(|n| format!("line-{n:04}")).collect();
    let (code, output_raw) = daemon.http(
        "POST",
        &format!("/v1/registry/runs/{run_id}/output"),
        Some(&json!({ "lines": lines }).to_string()),
    );
    assert_eq!(code, 200, "{output_raw}");
    assert_eq!(json_body(&output_raw)["process"], "MOCK");

    let (code, exit_raw) = daemon.http(
        "POST",
        &format!("/v1/registry/runs/{run_id}/exit"),
        Some(&json!({ "code": 9 }).to_string()),
    );
    assert_eq!(code, 200, "{exit_raw}");
    let blocked = json_body(&exit_raw);
    assert_eq!(blocked["outcome"], "blocked");
    assert_eq!(blocked["reason"], "process exit 9");
    assert_eq!(blocked["exit_code"], 9);
    assert_eq!(blocked["output_tail_lines"], 200);
    assert_eq!(blocked["restart_workspace_id"], "/data/worktrees/c1");
    assert_eq!(blocked["workspace_snapshot_id"], "snap-abc");
    assert_eq!(blocked["harness_version"], "harness-9.9.9+build.3");
    assert_eq!(blocked["model_id"], "gpt-5.2");
    assert_eq!(blocked["adapter_version"], "adapter-1.2.3");
    assert_eq!(blocked["process"], "MOCK");
    let tail = blocked["output_tail"].as_str().unwrap();
    assert!(tail.starts_with("line-0005\n"), "{tail}");
    assert!(tail.ends_with("line-0204"), "{tail}");
    assert_eq!(tail.lines().count(), 200);

    let board = json_body(&daemon.http("GET", "/v1/projects/jarvis/board", None).1);
    let flagged = card(&board, "c1");
    assert_eq!(flagged["blocked"], "process exit 9");

    let (code, restart_raw) =
        daemon.http("POST", &format!("/v1/registry/runs/{run_id}/restart"), None);
    assert_eq!(code, 201, "{restart_raw}");
    let restart = json_body(&restart_raw);
    assert_eq!(restart["process"], "MOCK");
    assert_eq!(restart["run"]["workspace_id"], "/data/worktrees/c1");
    assert_eq!(restart["run"]["workspace_snapshot_id"], "snap-abc");
    assert_eq!(restart["run"]["harness_version"], "harness-9.9.9+build.3");
    assert_eq!(restart["run"]["model_id"], "gpt-5.2");
    assert_eq!(restart["run"]["adapter_version"], "adapter-1.2.3");
    assert_eq!(restart["run"]["parent_run_id"], run_id);
    assert_ne!(restart["run"]["run_id"], run_id);

    let board = json_body(&daemon.http("GET", "/v1/projects/jarvis/board", None).1);
    let resumed = card(&board, "c1");
    assert_eq!(resumed["lane"], "working");

    let (code, duplicate) = daemon.http("POST", "/v1/registry/agents", Some(&hire_body()));
    assert_eq!(code, 409, "{duplicate}");
}
