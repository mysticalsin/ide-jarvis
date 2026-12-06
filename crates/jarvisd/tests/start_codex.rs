//! Acceptance tests for US-012. Each test name states its criterion.
//!
//! Codex and Claude Code are scripts named by `JARVIS_CODEX_BIN` and
//! `JARVIS_CLAUDE_BIN`. The daemon, worktrees, PTYs, and attach socket are real.

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize};
use tokio_tungstenite::connect_async;

/// Same contract as US-011 for Codex CLI, with family `open_ai`
#[test]
fn same_contract_as_us_011_for_codex_cli_with_family_open_ai() {
    let root = temp_root("codex-424");
    let data = root.join("data");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, None, None);
    daemon.wait_until_listening(port);
    let (status, _) = http(
        port,
        "POST",
        "/v1/projects/jarvis/import",
        Some(&ready("codex-card")),
    );
    assert_eq!(status, 200, "import");
    let (status, raw) = http(
        port,
        "POST",
        "/v1/cards/codex-card/start",
        Some(&start_body(&root, "codex", "HEAD")),
    );
    assert_eq!(status, 424, "{raw}");
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["error"], "codex not available: not installed");
    let (status, board) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{board}");
    let board: serde_json::Value = serde_json::from_str(&board).unwrap();
    assert!(lane_has(&board, "ready", "codex-card"), "{board}");
}

/// Given both agents started on two cards, Then both stream output concurrently and the board shows both in Working
#[tokio::test]
async fn given_both_agents_started_on_two_cards_then_both_stream_output_concurrently_and_the_board_shows_both_in_working(
) {
    let root = temp_root("both");
    let data = root.join("data");
    let repo = root.join("repo");
    let base = init_repo(&repo);
    let agent = write_agent(&root.join("agent"));
    let sidecar = write_sidecar(&root.join("sidecar.py"));
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, Some(&agent), Some(&sidecar));
    daemon.wait_until_listening(port);
    let mut log = ready("claude-card");
    log.push_str(&ready("codex-card"));
    let (status, _) = http(port, "POST", "/v1/projects/jarvis/import", Some(&log));
    assert_eq!(status, 200, "import");

    let (status, claude_raw) = http(
        port,
        "POST",
        "/v1/cards/claude-card/start",
        Some(&start_body(&repo, "claude-code", &base)),
    );
    assert_eq!(status, 201, "{claude_raw}");
    let (status, codex_raw) = http(
        port,
        "POST",
        "/v1/cards/codex-card/start",
        Some(&start_body(&repo, "codex", &base)),
    );
    assert_eq!(status, 201, "{codex_raw}");
    let claude: serde_json::Value = serde_json::from_str(&claude_raw).unwrap();
    let codex: serde_json::Value = serde_json::from_str(&codex_raw).unwrap();

    let (claude_out, codex_out) = tokio::join!(
        read_until(
            port,
            claude["terminal_id"].as_str().unwrap(),
            "STREAM claude-code"
        ),
        read_until(port, codex["terminal_id"].as_str().unwrap(), "STREAM codex"),
    );
    assert!(claude_out.contains("STREAM claude-code"), "{claude_out}");
    assert!(codex_out.contains("STREAM codex"), "{codex_out}");
    assert!(!claude_out.contains("STREAM codex"), "{claude_out}");
    assert!(!codex_out.contains("STREAM claude-code"), "{codex_out}");

    let (status, board) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{board}");
    let board: serde_json::Value = serde_json::from_str(&board).unwrap();
    assert!(lane_has(&board, "working", "claude-card"), "{board}");
    assert!(lane_has(&board, "working", "codex-card"), "{board}");

    let claude_events = events(&data, "claude-card");
    let codex_events = events(&data, "codex-card");
    assert!(matches!(
        claude_events.last().map(|event| &event.kind),
        Some(EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            ..
        })
    ));
    assert!(matches!(
        codex_events.last().map(|event| &event.kind),
        Some(EventKind::AgentStarted {
            family: ModelFamily::OpenAi,
            ..
        })
    ));
    drop(daemon);
}

fn start_body(repo: &Path, agent_id: &str, base: &str) -> String {
    serde_json::json!({
        "agent_id": agent_id,
        "project_id": "jarvis",
        "org_id": "amaris",
        "repo_id": "R",
        "repo_path": repo,
        "slug": agent_id,
        "base_commit": base,
    })
    .to_string()
}

fn ready(card: &str) -> String {
    let mut feed = Feed::new();
    feed.push(card, 1, EventKind::IdeaCaptured { title: card.into() })
        .push(
            card,
            2,
            EventKind::SpecApproved {
                spec_ref: format!("openspec/changes/{card}"),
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
            id: format!("{card}-{seq}"),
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
        self.events
            .iter()
            .map(|event| serde_json::to_string(event).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    }
}

fn write_agent(path: &Path) -> PathBuf {
    fs::write(
        path,
        r#"#!/usr/bin/env python3
import sys, time
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    sys.exit(0)
name = sys.argv[1] if len(sys.argv) > 1 else "agent"
while True:
    print(f"STREAM {name}", flush=True)
    time.sleep(0.05)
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
parent = os.getppid()

def watch():
    while os.getppid() == parent:
        time.sleep(0.2)
    os._exit(0)

threading.Thread(target=watch, daemon=True).start()
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    if msg.get("type") != "session.start":
        continue
    event = {
        "type": "session.started",
        "cardId": msg.get("cardId", ""),
        "orgId": msg.get("orgId", ""),
        "projectId": msg.get("projectId", ""),
        "agentId": msg.get("agentId", ""),
        "family": msg.get("family", "open_ai"),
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
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-b", "main"]);
    git(&["config", "--local", "user.name", "Jarvis Test"]);
    git(&["config", "--local", "user.email", "jarvis-test@example.com"]);
    git(&["config", "--local", "commit.gpgsign", "false"]);
    fs::write(path.join("README"), "base\n").unwrap();
    git(&["add", "README"]);
    git(&["commit", "-m", "base"]);
    git(&["rev-parse", "HEAD"])
}

async fn read_until(port: u16, terminal: &str, marker: &str) -> String {
    let url = format!("ws://127.0.0.1:{port}/v1/terminals/{terminal}/attach");
    let (mut socket, _) = connect_async(url).await.expect("attach");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let mut text = String::new();
    while tokio::time::Instant::now() < deadline {
        let frame = tokio::time::timeout(Duration::from_secs(2), socket.next()).await;
        let Ok(Some(Ok(message))) = frame else {
            continue;
        };
        if let tokio_tungstenite::tungstenite::Message::Binary(bytes) = message {
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
        if text.contains(marker) {
            break;
        }
    }
    text
}

fn events(data: &Path, card: &str) -> Vec<Envelope> {
    let store = jarvis_store::EventStore::open(data.join("events.sqlite")).unwrap();
    let start = Instant::now();
    loop {
        let events = store.read(card).unwrap();
        if events
            .iter()
            .any(|event| matches!(event.kind, EventKind::AgentStarted { .. }))
        {
            return events;
        }
        if start.elapsed() > Duration::from_secs(8) {
            return events;
        }
        thread::sleep(Duration::from_millis(30));
    }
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
        "jarvis-codex-{label}-{}-{}",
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
    fn spawn(data: &Path, port: u16, agent: Option<&Path>, sidecar: Option<&Path>) -> Self {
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
            .env_remove("JARVIS_CODEX_BIN")
            .env("PATH", "/usr/bin")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(agent) = agent {
            command
                .env("JARVIS_CLAUDE_BIN", agent)
                .env("JARVIS_CODEX_BIN", agent);
        }
        if let Some(sidecar) = sidecar {
            command.env(
                "JARVIS_T4_COMMAND",
                format!("python3 {}", sidecar.display()),
            );
        }
        let mut child = command.spawn().unwrap();
        Self {
            stdout: Some(pipe(child.stdout.take().unwrap())),
            stderr: Some(pipe(child.stderr.take().unwrap())),
            child: Some(child),
        }
    }
    fn wait_until_listening(&mut self, port: u16) {
        let start = Instant::now();
        while TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err() {
            if start.elapsed() > Duration::from_secs(10) {
                let (out, err) = self.output();
                panic!("not listening\n{out}\n{err}");
            }
            thread::sleep(Duration::from_millis(30));
        }
    }
    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        (
            self.stdout
                .take()
                .map(|h| h.join().unwrap_or_default())
                .unwrap_or_default(),
            self.stderr
                .take()
                .map(|h| h.join().unwrap_or_default())
                .unwrap_or_default(),
        )
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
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
