//! Acceptance tests for US-011. Each test name states its criterion.
//!
//! The daemon is the real `jarvisd` binary. Claude Code is a script on
//! `JARVIS_CLAUDE_BIN` when the test needs an installed binary, and absent
//! when the test needs the not-installed result. The provider sidecar is a
//! script that records `session.start` and emits `session.started`.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use jarvis_events::{Correlation, Envelope, EventKind, TaskSize};
use jarvis_store::EventStore;

/// `POST /v1/cards/{id}/start {agent_id}` ensures the worktree (US-007), opens a PTY (US-008) and starts Claude Code through the sidecar (US-010)
#[test]
fn post_v1_cards_id_start_ensures_the_worktree_opens_a_pty_and_starts_claude_code_through_the_sidecar(
) {
    let root = temp_root("start");
    let data = root.join("data");
    let repo = root.join("repo");
    let base = init_repo(&repo);
    let claude = write_claude(&root.join("claude"));
    let sidecar = write_sidecar(&root.join("sidecar.py"));
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, Some(&claude), Some(&sidecar), true, None);
    daemon.wait_until_listening(port);

    let (status, _) = http(
        port,
        "POST",
        "/v1/projects/jarvis/import",
        Some(&ready_log("c11")),
    );
    assert_eq!(status, 200, "import");

    let body = serde_json::json!({
        "agent_id": "claude-code",
        "project_id": "jarvis",
        "org_id": "amaris",
        "repo_id": "R",
        "repo_path": repo,
        "slug": "fix-login",
        "base_commit": base,
    })
    .to_string();
    let (status, raw) = http(port, "POST", "/v1/cards/c11/start", Some(&body));
    assert_eq!(status, 201, "start body {raw}");
    let started: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let workspace = data.join("worktrees").join("R").join("c11");
    assert_eq!(started["workspace"], workspace.to_string_lossy().as_ref());
    assert_eq!(started["branch"], "jarvis/c11-fix-login");
    assert!(workspace.join(".git").exists() || workspace.join("README").exists());
    wait_for_file(&workspace.join("claude-edited.txt"), &mut daemon);
    assert_eq!(
        fs::read_to_string(workspace.join("claude-edited.txt")).unwrap(),
        "edited by claude\n"
    );
    let command_path = data.join("t4").join("commands.jsonl");
    let commands = wait_for_file(&command_path, &mut daemon);
    let command_log = fs::read_to_string(commands).unwrap();
    assert!(
        command_log.contains("\"type\": \"session.start\"")
            || command_log.contains("\"type\":\"session.start\""),
        "sidecar did not receive session.start: {command_log}"
    );
    let events = wait_events(&data, "c11", 4, &mut daemon);
    match &events[3].kind {
        EventKind::AgentStarted {
            family,
            workspace: ws,
            branch,
        } => {
            assert_eq!(*family, jarvis_events::ModelFamily::Anthropic);
            assert_eq!(branch, "jarvis/c11-fix-login");
            assert_eq!(
                ws,
                &jarvis_events::Workspace::Worktree {
                    path: workspace.to_string_lossy().into_owned(),
                }
            );
        }
        other => panic!("sidecar did not map start to agent_started: {other:?}"),
    }
    let (status, board) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200);
    let board: serde_json::Value = serde_json::from_str(&board).unwrap();
    assert!(
        lane_has(&board, "working", "c11"),
        "card did not move to working: {board}"
    );
}

/// Given a card not in Ready, When start is called, Then it returns 409 with the current lane
#[test]
fn given_a_card_not_in_ready_when_start_is_called_then_it_returns_409_with_the_current_lane() {
    let root = temp_root("lane");
    let data = root.join("data");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, None, None, true, Some("/usr/bin"));
    daemon.wait_until_listening(port);
    let (status, _) = http(
        port,
        "POST",
        "/v1/projects/jarvis/import",
        Some(&idea_only("c11")),
    );
    assert_eq!(status, 200, "import");
    let body = serde_json::json!({
        "agent_id": "claude-code",
        "project_id": "jarvis",
        "org_id": "amaris",
        "repo_id": "R",
        "repo_path": "/tmp/does-not-matter",
        "slug": "fix-login",
        "base_commit": "HEAD",
    })
    .to_string();
    let (status, raw) = http(port, "POST", "/v1/cards/c11/start", Some(&body));
    assert_eq!(status, 409, "{raw}");
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["lane"], "ideas");
    assert!(!data.join("worktrees").join("R").join("c11").exists());
}

/// Given Claude Code is not installed or not logged in, When start is called, Then it returns 424 with `claude code not available: <reason>` and the card stays Ready
#[test]
fn given_claude_code_is_not_installed_or_not_logged_in_when_start_is_called_then_it_returns_424_and_the_card_stays_ready(
) {
    assert_unavailable(false, "not installed");
    assert_unavailable(true, "not logged in");
}

fn assert_unavailable(installed: bool, reason: &str) {
    let root = temp_root(reason.replace(' ', "-").as_str());
    let data = root.join("data");
    let claude = installed.then(|| write_claude(&root.join("claude")));
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &data,
        port,
        claude.as_deref(),
        None,
        false,
        if installed { None } else { Some("/usr/bin") },
    );
    daemon.wait_until_listening(port);
    let (status, _) = http(
        port,
        "POST",
        "/v1/projects/jarvis/import",
        Some(&ready_log("c11")),
    );
    assert_eq!(status, 200, "import");
    let body = serde_json::json!({
        "agent_id": "claude-code",
        "project_id": "jarvis",
        "org_id": "amaris",
        "repo_id": "R",
        "repo_path": "/tmp/does-not-matter",
        "slug": "fix-login",
        "base_commit": "HEAD",
    })
    .to_string();
    let (status, raw) = http(port, "POST", "/v1/cards/c11/start", Some(&body));
    assert_eq!(status, 424, "{raw}");
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        parsed["error"],
        format!("claude code not available: {reason}")
    );
    let (status, board) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{board}");
    let board: serde_json::Value = serde_json::from_str(&board).unwrap();
    assert!(lane_has(&board, "ready", "c11"), "card left Ready: {board}");
    if data.join("events.sqlite").exists() {
        let store = EventStore::open(data.join("events.sqlite")).unwrap();
        let events = store.read("c11").unwrap();
        assert!(
            events
                .iter()
                .all(|event| !matches!(event.kind, EventKind::AgentStarted { .. })),
            "start emitted agent_started while unavailable: {events:?}"
        );
    }
    assert!(!data.join("worktrees").join("R").join("c11").exists());
}

fn ready_log(card: &str) -> String {
    let mut feed = Feed::new();
    feed.push(
        card,
        1,
        EventKind::IdeaCaptured {
            title: "Fix login".into(),
        },
    )
    .push(
        card,
        2,
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/fix-login".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
    )
    .push(card, 3, EventKind::TaskReady);
    feed.jsonl()
}

fn idea_only(card: &str) -> String {
    let mut feed = Feed::new();
    feed.push(
        card,
        1,
        EventKind::IdeaCaptured {
            title: "Fix login".into(),
        },
    );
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
from pathlib import Path
if sys.argv[1:3] == ["auth", "status"]:
    if os.environ.get("CLAUDE_LOGGED_IN") == "0":
        sys.stderr.write("not logged in\n")
        sys.exit(1)
    print("logged in")
    sys.exit(0)
Path("claude-edited.txt").write_text("edited by claude\n")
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

fn lane_has(board: &serde_json::Value, lane: &str, card: &str) -> bool {
    board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["lane"] == lane)
        .and_then(|item| item["cards"].as_array())
        .is_some_and(|cards| cards.iter().any(|item| item["id"] == card))
}

fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-start-{label}-{}-{}",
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
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut last = String::from("no attempt");
    for attempt in 0..4 {
        match http_once(port, request.as_bytes()) {
            Ok(response) => return response,
            Err(err) => {
                last = err.to_string();
                let again = matches!(
                    err.kind(),
                    ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::ConnectionRefused
                        | ErrorKind::BrokenPipe
                        | ErrorKind::UnexpectedEof
                        | ErrorKind::TimedOut
                ) && attempt < 3;
                if !again {
                    break;
                }
                thread::sleep(Duration::from_millis(30));
            }
        }
    }
    panic!("http {method} {path} failed: {last}");
}

/// Read one response. A peer reset after the headers have arrived is the
/// response, not a failed read: Linux reports `ECONNRESET` once the server
/// has finished sending and closed.
fn http_once(port: u16, request: &[u8]) -> std::io::Result<(u16, String)> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(request)?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::TimedOut
                ) && raw.windows(4).any(|window| window == b"\r\n\r\n") =>
            {
                break;
            }
            Err(err) => return Err(err),
        }
    }
    let text = String::from_utf8_lossy(&raw);
    let Some((head, rest)) = text.split_once("\r\n\r\n") else {
        return Err(std::io::Error::new(
            ErrorKind::UnexpectedEof,
            format!("short response: {text}"),
        ));
    };
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| {
            std::io::Error::new(ErrorKind::InvalidData, format!("no status in {head}"))
        })?;
    Ok((status, rest.to_owned()))
}

fn wait_for_file<'a>(path: &'a Path, daemon: &mut Daemon) -> &'a Path {
    let start = Instant::now();
    while !path.exists() {
        if start.elapsed() > Duration::from_secs(10) {
            let _ = daemon.kill_and_reap();
            let (stdout, stderr) = daemon.output();
            panic!(
                "timed out waiting for {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
                path.display()
            );
        }
        thread::sleep(Duration::from_millis(30));
    }
    path
}

fn wait_events(data: &Path, card: &str, count: usize, daemon: &mut Daemon) -> Vec<Envelope> {
    let start = Instant::now();
    let db = data.join("events.sqlite");
    loop {
        if db.exists() {
            if let Ok(store) = EventStore::open(&db) {
                if let Ok(events) = store.read(card) {
                    if events.len() >= count {
                        return events;
                    }
                }
            }
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = daemon.kill_and_reap();
            let (stdout, stderr) = daemon.output();
            panic!("timed out waiting for {count} events\nstdout:\n{stdout}\nstderr:\n{stderr}");
        }
        thread::sleep(Duration::from_millis(30));
    }
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(
        data: &Path,
        port: u16,
        claude: Option<&Path>,
        sidecar: Option<&Path>,
        logged_in: bool,
        path: Option<&str>,
    ) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().unwrap(),
            ])
            .env_remove("JARVIS_T4_COMMAND")
            .env_remove("JARVIS_CLAUDE_BIN")
            .env("CLAUDE_LOGGED_IN", if logged_in { "1" } else { "0" })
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
        if let Some(path) = path {
            command.env("PATH", path);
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
