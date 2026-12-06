//! `GET /v1/roster` lists registered agents and live PTY sessions.
//!
//! The daemon is the real `jarvisd` binary. A started session is a real PTY
//! running the test agent script. The response is not a fixture.

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use jarvis_events::{Correlation, Envelope, EventKind, TaskSize};

/// GET /v1/roster lists registered agents and an empty session list when no PTY is running.
#[test]
fn get_v1_roster_lists_registered_agents_and_an_empty_session_list_when_no_pty_is_running() {
    let root = temp_root("empty");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&root.join("data"), port, None, None);
    daemon.wait_until_listening(port);

    let (status, raw) = http(port, "GET", "/v1/roster", None);
    assert_eq!(status, 200, "{raw}");
    let body: serde_json::Value = serde_json::from_str(&raw).expect("roster json");
    assert_eq!(body["source"], "live");
    assert!(
        body.get("mock").is_none(),
        "live roster must not carry a mock flag"
    );
    assert_eq!(body["sessions"], serde_json::json!([]));

    let agents = body["agents"].as_array().expect("agents");
    assert_eq!(agents.len(), 2, "{body}");
    assert_eq!(agents[0]["id"], "claude-code");
    assert_eq!(agents[0]["family"], "anthropic");
    assert_eq!(agents[0]["active"], false);
    assert_eq!(agents[0]["sessions"], serde_json::json!([]));
    assert_eq!(agents[1]["id"], "codex");
    assert_eq!(agents[1]["family"], "open_ai");
    assert_eq!(agents[1]["active"], false);
}

/// After a card start, GET /v1/roster lists that live PTY session for the agent.
#[test]
fn get_v1_roster_lists_the_live_pty_session_started_for_a_card() {
    let root = temp_root("live");
    let data = root.join("data");
    let repo = root.join("repo");
    let base = init_repo(&repo);
    let claude = write_claude(&root.join("claude"));
    let sidecar = write_sidecar(&root.join("sidecar.py"));
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, Some(&claude), Some(&sidecar));
    daemon.wait_until_listening(port);

    let (status, imported) = http(
        port,
        "POST",
        "/v1/projects/jarvis/import",
        Some(&ready_log("c-roster")),
    );
    assert_eq!(status, 200, "import {imported}");

    let start = serde_json::json!({
        "agent_id": "claude-code",
        "project_id": "jarvis",
        "org_id": "amaris",
        "repo_id": "R",
        "repo_path": repo,
        "slug": "roster",
        "base_commit": base,
    })
    .to_string();
    let (status, raw) = http(port, "POST", "/v1/cards/c-roster/start", Some(&start));
    assert_eq!(status, 201, "start {raw}");
    let started: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let terminal = started["terminal_id"].as_str().expect("terminal id");

    let (status, raw) = http(port, "GET", "/v1/roster", None);
    assert_eq!(status, 200, "{raw}");
    let body: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["source"], "live");
    let sessions = body["sessions"].as_array().expect("sessions");
    assert_eq!(sessions.len(), 1, "{body}");
    let session = &sessions[0];
    assert_eq!(session["terminal_id"], terminal);
    assert_eq!(session["card_id"], "c-roster");
    assert_eq!(session["project_id"], "jarvis");
    assert_eq!(session["agent_id"], "claude-code");
    assert_eq!(session["family"], "anthropic");
    assert_eq!(session["owner"], "agent");
    assert_eq!(session["running"], true);
    assert_eq!(session["needs_input"], false);

    let agents = body["agents"].as_array().unwrap();
    let claude = agents
        .iter()
        .find(|agent| agent["id"] == "claude-code")
        .expect("claude-code");
    assert_eq!(claude["active"], true);
    assert_eq!(claude["sessions"].as_array().unwrap().len(), 1);
    let codex = agents
        .iter()
        .find(|agent| agent["id"] == "codex")
        .expect("codex");
    assert_eq!(codex["active"], false);
    assert_eq!(codex["sessions"], serde_json::json!([]));
}

fn ready_log(card: &str) -> String {
    let mut feed = Feed::new();
    feed.push(
        card,
        1,
        EventKind::IdeaCaptured {
            title: "Roster card".into(),
        },
    )
    .push(
        card,
        2,
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/roster".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
    )
    .push(card, 3, EventKind::TaskReady);
    feed.jsonl()
}

struct Feed {
    seq: u64,
    events: Vec<Envelope>,
}

impl Feed {
    fn new() -> Self {
        Self {
            seq: 0,
            events: Vec::new(),
        }
    }

    fn push(&mut self, card: &str, ts: i64, kind: EventKind) -> &mut Self {
        self.seq += 1;
        let seq = self.seq;
        self.events.push(Envelope {
            id: format!("e{seq}"),
            seq,
            ts_ms: ts,
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: "jarvis".into(),
                card_id: card.into(),
                ..Default::default()
            },
            kind,
        });
        self
    }

    fn jsonl(&self) -> String {
        let mut raw = String::new();
        for event in &self.events {
            raw.push_str(&serde_json::to_string(event).unwrap());
            raw.push('\n');
        }
        raw
    }
}

fn write_claude(path: &Path) -> PathBuf {
    fs::write(
        path,
        r#"#!/usr/bin/env python3
import os, sys, time
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
parent = os.getppid()
while os.getppid() == parent:
    time.sleep(0.2)
"#,
    )
    .unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
    path.to_path_buf()
}

fn write_sidecar(path: &Path) -> PathBuf {
    fs::write(
        path,
        r#"#!/usr/bin/env python3
import json, os, sys, threading, time
from pathlib import Path
parent = os.getppid()

def watch():
    while os.getppid() == parent:
        time.sleep(0.2)
    os._exit(0)

threading.Thread(target=watch, daemon=True).start()
log = Path(os.environ["HOME"]) / "commands.jsonl"
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    with log.open("a") as handle:
        handle.write(line + "\n")
    msg = json.loads(line)
    if msg.get("type") != "session.start":
        continue
    event = {
        "type": "session.started",
        "cardId": msg.get("cardId", ""),
        "orgId": msg.get("orgId", ""),
        "projectId": msg.get("projectId", ""),
        "agentId": msg.get("agentId", ""),
        "family": msg.get("family", "anthropic"),
        "branch": msg.get("branch", ""),
        "workspace": {"kind": "worktree", "path": msg.get("cwd", "")},
    }
    sys.stdout.write(json.dumps(event) + "\n")
    sys.stdout.flush()
"#,
    )
    .unwrap();
    path.to_path_buf()
}

fn init_repo(path: &Path) -> String {
    fs::create_dir_all(path).unwrap();
    git(path, &["init", "-b", "main"]);
    git(path, &["config", "--local", "user.name", "Jarvis Test"]);
    git(
        path,
        &["config", "--local", "user.email", "jarvis-test@example.com"],
    );
    git(path, &["config", "--local", "commit.gpgsign", "false"]);
    fs::write(path.join("README"), "base\n").unwrap();
    git(path, &["add", "README"]);
    git(path, &["commit", "-m", "base"]);
    git(path, &["rev-parse", "HEAD"])
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-roster-{label}-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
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

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let body = body.unwrap_or("");
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, rest.to_owned())
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data: &Path, port: u16, claude: Option<&Path>, sidecar: Option<&Path>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().unwrap(),
            ])
            .env("JARVIS_AGENTS", "claude-code,codex")
            .env_remove("JARVIS_T4_COMMAND")
            .env_remove("JARVIS_CLAUDE_BIN")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(claude) = claude {
            command.env("JARVIS_CLAUDE_BIN", claude);
        }
        if let Some(sidecar) = sidecar {
            command.env(
                "JARVIS_T4_COMMAND",
                format!("python3 {}", sidecar.display()),
            );
        }
        let mut child = command.spawn().expect("spawn jarvisd");
        let stdout = pipe(child.stdout.take().unwrap());
        let stderr = pipe(child.stderr.take().unwrap());
        Self {
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn wait_until_listening(&mut self, port: u16) {
        let start = Instant::now();
        loop {
            if TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok() {
                return;
            }
            if start.elapsed() > Duration::from_secs(10) {
                let _ = self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!("jarvisd did not listen\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn kill_and_reap(&mut self) -> std::io::Result<()> {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        Ok(())
    }

    fn output(&mut self) -> (String, String) {
        self.kill_and_reap().ok();
        let stdout = self
            .stdout
            .take()
            .map(|handle| handle.join().unwrap_or_default())
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|handle| handle.join().unwrap_or_default())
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
    }
}

fn pipe(mut reader: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = reader.read_to_string(&mut buf);
        buf
    })
}
