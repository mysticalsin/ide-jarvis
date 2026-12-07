//! The PTY heuristic reaches the event log only through `jarvisd`.
//!
//! The child process is a MOCK shell stand-in. It is not Claude Code.
//! `claude` is not required to be on `PATH`. These tests do not set
//! `passes: true` for US-011, US-014, or US-023.

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use jarvis_events::{Correlation, Envelope, EventKind, TaskSize};
use jarvis_store::EventStore;

const PROMPT: &str = "MOCK Continue? [y/n]";

/// Given a MOCK stand-in prints a prompt while the card is still Ready, When the quiet time passes, Then `agent_needs_input` is not stored. When the card reaches Working, Then jarvisd appends `agent_needs_input` with that line as reason and the board moves to Needs you. Later output appends `agent_resumed` and the card returns to Working.
#[test]
fn given_a_mock_terminal_prompt_before_working_then_agent_needs_input_is_held_until_the_lane_allows_it_and_later_output_appends_agent_resumed(
) {
    let root = temp_root("hold");
    let data = root.join("data");
    let repo = root.join("repo");
    let base = init_repo(&repo);
    let agent = write_agent(&root.join("mock-agent"));
    let sidecar = write_sidecar(&root.join("mock-sidecar.py"));
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, &agent, &sidecar, true);
    daemon.wait_until_listening(port);

    let (status, _) = http(
        port,
        "POST",
        "/v1/projects/jarvis/import",
        Some(&ready_log("cneed")),
    );
    assert_eq!(status, 200, "import");

    let body = start_body(&repo, &base);
    let (status, raw) = http(port, "POST", "/v1/cards/cneed/start", Some(&body));
    assert_eq!(status, 201, "start body {raw}");

    let hold_until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < hold_until {
        let events = read_events(&data, "cneed");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event.kind, EventKind::AgentNeedsInput { .. })),
            "stored agent_needs_input while the card was still Ready: {events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event.kind, EventKind::AgentStarted { .. })),
            "sidecar emitted agent_started before the release file: {events:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    let (status, board) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{board}");
    let board: serde_json::Value = serde_json::from_str(&board).unwrap();
    assert!(
        lane_has(&board, "ready", "cneed"),
        "card left Ready before session.started: {board}"
    );

    fs::write(data.join("t4").join("release-start"), "go\n").expect("release sidecar");
    let events = wait_kind(&data, "cneed", "agent_needs_input", &mut daemon);
    let started = events
        .iter()
        .find(|event| matches!(event.kind, EventKind::AgentStarted { .. }))
        .expect("agent_started");
    let needs = events
        .iter()
        .find(|event| matches!(event.kind, EventKind::AgentNeedsInput { .. }))
        .expect("agent_needs_input");
    assert!(
        needs.seq > started.seq,
        "needs_input seq {} is not after agent_started seq {}",
        needs.seq,
        started.seq
    );
    match &needs.kind {
        EventKind::AgentNeedsInput { reason } => assert_eq!(reason, PROMPT),
        other => panic!("expected agent_needs_input, got {other:?}"),
    }
    assert!(needs.id.starts_with("pty-cneed-"), "id {}", needs.id);
    assert_eq!(needs.corr.org_id, "amaris");
    assert_eq!(needs.corr.project_id, "jarvis");
    assert_eq!(needs.corr.card_id, "cneed");
    assert_eq!(needs.corr.agent_id.as_deref(), Some("claude-code"));
    assert!(needs.corr.session_id.is_some());

    let (status, board) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{board}");
    let board: serde_json::Value = serde_json::from_str(&board).unwrap();
    assert!(
        lane_has(&board, "needs_you", "cneed"),
        "card did not move to Needs you: {board}"
    );
    assert_eq!(card_field(&board, "cneed", "needs_input"), PROMPT);
    assert!(
        board["rejected"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["event_id"] != needs.id),
        "heuristic was stored as a rejection: {board}"
    );

    let workspace = data.join("worktrees").join("R").join("cneed");
    fs::write(workspace.join("resume-now"), "go\n").expect("resume stand-in");
    let events = wait_kind(&data, "cneed", "agent_resumed", &mut daemon);
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::AgentResumed)),
        "agent_resumed was not stored: {events:?}"
    );
    let (status, board) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{board}");
    let board: serde_json::Value = serde_json::from_str(&board).unwrap();
    assert!(
        lane_has(&board, "working", "cneed"),
        "card did not return to Working: {board}"
    );
    assert!(
        card_field(&board, "cneed", "needs_input").is_empty()
            || card_field(&board, "cneed", "needs_input") == "null",
        "needs_input stayed set: {board}"
    );
}

/// Given terminal output that does not match the prompt regex, Then jarvisd does not append `agent_needs_input`.
#[test]
fn given_terminal_output_that_does_not_match_a_prompt_then_jarvisd_does_not_append_agent_needs_input(
) {
    let root = temp_root("plain");
    let data = root.join("data");
    let repo = root.join("repo");
    let base = init_repo(&repo);
    let agent = write_agent(&root.join("mock-agent"));
    let sidecar = write_sidecar(&root.join("mock-sidecar.py"));
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, &agent, &sidecar, false);
    daemon.wait_until_listening(port);

    let (status, _) = http(
        port,
        "POST",
        "/v1/projects/jarvis/import",
        Some(&ready_log("cneed")),
    );
    assert_eq!(status, 200, "import");
    let body = start_body(&repo, &base);
    let (status, raw) = http(port, "POST", "/v1/cards/cneed/start", Some(&body));
    assert_eq!(status, 201, "start body {raw}");

    let events = wait_kind(&data, "cneed", "agent_started", &mut daemon);
    let quiet_until = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < quiet_until {
        let events = read_events(&data, "cneed");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event.kind, EventKind::AgentNeedsInput { .. })),
            "plain output stored agent_needs_input: {events:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::AgentStarted { .. })),
        "agent_started missing: {events:?}"
    );
    let (status, board) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{board}");
    let board: serde_json::Value = serde_json::from_str(&board).unwrap();
    assert!(
        lane_has(&board, "working", "cneed"),
        "card did not stay in Working: {board}"
    );
}

/// Answering a card in Needs you via `POST /v1/cards/{id}/answer` writes the
/// decision into the live PTY, resumes the card back to Working, and returns
/// 409 with `agent no longer running` once the PTY has exited.
#[test]
fn post_v1_cards_id_answer_writes_to_live_pty_and_resumes_card_and_409_when_exited() {
    let root = temp_root("answer");
    let data = root.join("data");
    let repo = root.join("repo");
    let base = init_repo(&repo);
    let agent = write_answer_agent(&root.join("mock-answer-agent"));
    let sidecar = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sidecars/t4/server");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, &agent, &sidecar, false);
    daemon.wait_until_listening(port);

    let (status, _) = http(
        port,
        "POST",
        "/v1/projects/jarvis/import",
        Some(&ready_log("cans")),
    );
    assert_eq!(status, 200, "import");

    let body = start_body(&repo, &base);
    let (status, raw) = http(port, "POST", "/v1/cards/cans/start", Some(&body));
    assert_eq!(status, 201, "start body {raw}");

    wait_kind(&data, "cans", "agent_needs_input", &mut daemon);
    let (status, board_raw) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{board_raw}");
    let board: serde_json::Value = serde_json::from_str(&board_raw).unwrap();
    assert!(lane_has(&board, "needs_you", "cans"), "{board}");

    let answer_body = serde_json::json!({
        "action": "approve",
        "project_id": "jarvis"
    })
    .to_string();
    let (status, raw) = http(port, "POST", "/v1/cards/cans/answer", Some(&answer_body));
    assert_eq!(status, 200, "answer failed: {raw}");

    let events = wait_kind(&data, "cans", "agent_resumed", &mut daemon);
    assert!(events
        .iter()
        .any(|event| matches!(event.kind, EventKind::AgentResumed)));
    let (status, board_raw) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{board_raw}");
    let board: serde_json::Value = serde_json::from_str(&board_raw).unwrap();
    assert!(
        lane_has(&board, "working", "cans"),
        "card did not return to Working after answer: {board}"
    );
    let answer_file = data
        .join("worktrees")
        .join("R")
        .join("cans")
        .join("received-answer");
    let wait_file = Instant::now();
    while !answer_file.exists() && wait_file.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(30));
    }
    let received = fs::read_to_string(&answer_file).expect("agent wrote received-answer");
    assert_eq!(received.trim(), "approve");

    // Once the card is back in Working, answering again returns 409 conflict.
    let (status, raw) = http(port, "POST", "/v1/cards/cans/answer", Some(&answer_body));
    assert_eq!(status, 409, "answering non-needs_you card must 409: {raw}");

    // Move a second card directly to Needs you without a live PTY and verify 409.
    let dead_log = [
        ready_log("cdead"),
        serde_json::json!({
            "id": "e4-dead",
            "seq": 4,
            "ts_ms": 4,
            "org_id": "amaris",
            "project_id": "jarvis",
            "card_id": "cdead",
            "kind": {
                "type": "agent_started",
                "family": "anthropic",
                "workspace": { "kind": "worktree", "path": "/tmp/cdead" },
                "branch": "jarvis/cdead"
            }
        })
        .to_string(),
        serde_json::json!({
            "id": "e5-dead",
            "seq": 5,
            "ts_ms": 5,
            "org_id": "amaris",
            "project_id": "jarvis",
            "card_id": "cdead",
            "kind": {
                "type": "agent_needs_input",
                "reason": "Continue? [y/n]"
            }
        })
        .to_string(),
    ]
    .join("\n");
    let (status, raw) = http(port, "POST", "/v1/projects/jarvis/import", Some(&dead_log));
    assert_eq!(status, 200, "import cdead: {raw}");
    let (status, raw) = http(port, "POST", "/v1/cards/cdead/answer", Some(&answer_body));
    assert_eq!(status, 409, "dead agent must 409: {raw}");
    assert!(
        raw.contains("agent no longer running"),
        "expected 'agent no longer running' in {raw}"
    );
}

fn write_answer_agent(path: &Path) -> PathBuf {
    fs::write(
        path,
        r#"#!/bin/sh
# MOCK stand-in for answer_card test.
if [ "$1" = "auth" ]; then
  echo logged in
  exit 0
fi
printf '%s\n' 'MOCK Continue? [y/n]'
IFS= read -r answer
printf '%s\n' "$answer" > received-answer
printf '%s\n' "MOCK received $answer"
sleep 60
"#,
    )
    .unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
    path.to_path_buf()
}

fn start_body(repo: &Path, base: &str) -> String {
    serde_json::json!({
        "agent_id": "claude-code",
        "project_id": "jarvis",
        "org_id": "amaris",
        "repo_id": "R",
        "repo_path": repo,
        "slug": "needs-input",
        "base_commit": base,
    })
    .to_string()
}

fn write_agent(path: &Path) -> PathBuf {
    fs::write(
        path,
        r#"#!/bin/sh
# MOCK stand-in. This file is not Claude Code.
if [ "$1" = "auth" ]; then
  echo logged in
  exit 0
fi
if [ "$MOCK_PROMPT" = "1" ]; then
  printf '%s\n' 'MOCK Continue? [y/n]'
  while [ ! -f resume-now ]; do
    sleep 0.05
  done
  printf '%s\n' 'MOCK continuing'
  sleep 60
else
  printf '%s\n' 'MOCK build finished'
  sleep 60
fi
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
# MOCK provider. This is not the Claude Code CLI.
import json, os, sys, threading, time
from pathlib import Path
parent = os.getppid()

def watch():
    while os.getppid() == parent:
        time.sleep(0.2)
    os._exit(0)

threading.Thread(target=watch, daemon=True).start()
home = Path(os.environ["HOME"])
log = home / "commands.jsonl"
release = home / "release-start"
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    with log.open("a") as handle:
        handle.write(line + "\n")
    msg = json.loads(line)
    if msg.get("type") != "session.start":
        continue
    if os.environ.get("MOCK_HOLD_START") == "1":
        while not release.exists():
            if os.getppid() != parent:
                os._exit(0)
            time.sleep(0.05)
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

fn ready_log(card: &str) -> String {
    let mut lines = Vec::new();
    let kinds = [
        EventKind::IdeaCaptured {
            title: "Needs input path".into(),
        },
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/needs-input".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
        EventKind::TaskReady,
    ];
    for (index, kind) in kinds.into_iter().enumerate() {
        let seq = (index as u64) + 1;
        lines.push(Envelope {
            id: format!("{card}-e{seq}"),
            seq,
            ts_ms: seq as i64,
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: "jarvis".into(),
                card_id: card.into(),
                ..Correlation::default()
            },
            kind,
        });
    }
    lines
        .iter()
        .map(|event| serde_json::to_string(event).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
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

fn lane_has(board: &serde_json::Value, lane: &str, card: &str) -> bool {
    board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["lane"] == lane)
        .and_then(|item| item["cards"].as_array())
        .is_some_and(|cards| cards.iter().any(|item| item["id"] == card))
}

fn card_field(board: &serde_json::Value, card: &str, field: &str) -> String {
    board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|lane| lane["cards"].as_array())
        .flatten()
        .find(|item| item["id"] == card)
        .and_then(|item| item.get(field))
        .map(|value| match value {
            serde_json::Value::Null => "null".to_owned(),
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default()
}

fn read_events(data: &Path, card: &str) -> Vec<Envelope> {
    let db = data.join("events.sqlite");
    if !db.exists() {
        return Vec::new();
    }
    let Ok(store) = EventStore::open(&db) else {
        return Vec::new();
    };
    store.read(card).unwrap_or_default()
}

fn wait_kind(data: &Path, card: &str, kind: &str, daemon: &mut Daemon) -> Vec<Envelope> {
    let start = Instant::now();
    loop {
        let events = read_events(data, card);
        let found = events.iter().any(|event| kind_name(&event.kind) == kind);
        if found {
            return events;
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = daemon.kill_and_reap();
            let (stdout, stderr) = daemon.output();
            panic!(
                "timed out waiting for {kind}\nevents: {events:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
        }
        thread::sleep(Duration::from_millis(30));
    }
}

fn kind_name(kind: &EventKind) -> &'static str {
    match kind {
        EventKind::AgentStarted { .. } => "agent_started",
        EventKind::AgentNeedsInput { .. } => "agent_needs_input",
        EventKind::AgentResumed => "agent_resumed",
        _ => "other",
    }
}

fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-needs-{label}-{}-{}",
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
    fn spawn(data: &Path, port: u16, agent: &Path, sidecar: &Path, hold: bool) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().unwrap(),
            ])
            .env("JARVIS_CLAUDE_BIN", agent)
            .env(
                "JARVIS_T4_COMMAND",
                format!("python3 {}", sidecar.display()),
            )
            .env("CLAUDE_LOGGED_IN", "1")
            .env("PYTHONUNBUFFERED", "1")
            .env("MOCK_PROMPT", if hold { "1" } else { "0" })
            .env("MOCK_HOLD_START", if hold { "1" } else { "0" })
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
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
