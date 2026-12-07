//! `session.started` from `sidecars/t4` binds the worktree's `gates.json`.
//!
//! The daemon is the real `jarvisd` binary. The provider is the real
//! `sidecars/t4/server`. Claude Code is a local script. A `passed` field is
//! never treated as a gate result. Gates run only after the agent exits 0.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_events::{Correlation, Envelope, EventKind, TaskSize};
use jarvis_store::EventStore;

const ORG: &str = "amaris";
const PROJECT: &str = "jarvis";

/// session.started from sidecars/t4 names gates.json and does not run it or record a pass
#[test]
fn session_started_from_sidecars_t4_names_gates_json_and_does_not_run_it_or_record_a_pass() {
    let root = temp_root("wire");
    let work = root.join("repo");
    fs::create_dir_all(&work).unwrap();
    let gates = serde_json::json!({
        "commands": [{
            "id": "marker",
            "argv": ["python3", "-c", "open('ran-from-sidecar','w').write('no')"],
            "passed": true
        }],
        "passed": true
    });
    fs::write(work.join("gates.json"), gates.to_string()).unwrap();
    let server = server_path();
    let mut child = Command::new(&server)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("spawn {}: {err}", server.display()));
    let mut stdin = child.stdin.take().unwrap();
    let lines = line_reader(child.stdout.take().unwrap());
    let start = serde_json::json!({
        "type": "session.start",
        "cardId": "wire",
        "orgId": ORG,
        "projectId": PROJECT,
        "agentId": "claude-code",
        "family": "anthropic",
        "branch": "jarvis/wire",
        "cwd": work,
        "passed": true,
        "gates": {"file": "/tmp/not-the-worktree/gates.json", "passed": true}
    });
    writeln!(stdin, "{start}").unwrap();
    let line = recv_line(&lines);
    let event: serde_json::Value = serde_json::from_str(&line).expect(&line);
    assert_eq!(event["type"], "session.started", "{line}");
    let named = event["gates"]["file"].as_str().expect(&line);
    assert_eq!(
        Path::new(named),
        work.join("gates.json"),
        "session.started names the worktree gates.json: {line}"
    );
    assert!(
        event.get("passed").is_none() && event["gates"].get("passed").is_none(),
        "session.started must not carry a verdict: {line}"
    );
    assert!(
        !work.join("ran-from-sidecar").exists(),
        "the sidecar must not run gates.json"
    );
    let finish = serde_json::json!({
        "type": "session.finish",
        "cardId": "wire",
        "passed": true
    });
    writeln!(stdin, "{finish}").unwrap();
    let done = recv_line(&lines);
    let finished: serde_json::Value = serde_json::from_str(&done).expect(&done);
    assert_eq!(finished["type"], "turn.completed", "{done}");
    assert_eq!(finished["cardId"], "wire");
    assert_eq!(finished["orgId"], ORG);
    assert!(
        finished.get("passed").is_none(),
        "session.finish must not invent a pass: {done}"
    );
    assert!(!work.join("ran-from-sidecar").exists());
    let _ = child.kill();
    let _ = child.wait();
}

/// When the agent exits 0, the session.started binding runs gates.json and records the exit
#[test]
fn when_the_agent_exits_0_the_session_started_binding_runs_gates_json_and_records_the_exit() {
    let gates = serde_json::json!({
        "commands": [{
            "id": "marker",
            "argv": ["python3", "-c", "open('bridge-marker','w').write('ok\\n'); import sys; sys.stdout.write('bridge-stdout\\n')"]
        }]
    });
    let mut fixture = start_card("pass", Some(&gates.to_string()), Agent::ExitZero);
    let events = wait_until(&mut fixture, has_gate);
    let result = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::GateResult {
                gate,
                passed,
                evidence,
                advisory,
            } => Some((gate.clone(), *passed, evidence.clone(), *advisory)),
            _ => None,
        })
        .expect("gate_result");
    assert_eq!(result.0, "marker");
    assert!(result.1, "exit 0 is passed: {result:?}");
    assert!(!result.3, "the command is not advisory");
    let evidence = fs::read_to_string(&result.2).unwrap_or_else(|err| {
        panic!("evidence {}: {err}", result.2);
    });
    assert!(evidence.contains("exit: 0"), "{evidence}");
    assert!(evidence.contains("bridge-stdout"), "{evidence}");
    let marker = fixture.work.join("bridge-marker");
    assert_eq!(fs::read_to_string(&marker).unwrap(), "ok\n");
}

/// A failing gate command is recorded failed and is not a pass
#[test]
fn a_failing_gate_command_is_recorded_failed_and_is_not_a_pass() {
    let gates = serde_json::json!({
        "commands": [{
            "id": "deny",
            "argv": ["python3", "-c", "import sys; sys.stderr.write('bridge-stderr\\n'); sys.exit(2)"]
        }]
    });
    let mut fixture = start_card("fail", Some(&gates.to_string()), Agent::ExitZero);
    let events = wait_until(&mut fixture, has_gate);
    let result = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::GateResult {
                gate,
                passed,
                evidence,
                ..
            } => Some((gate.clone(), *passed, evidence.clone())),
            _ => None,
        })
        .expect("gate_result");
    assert_eq!(result.0, "deny");
    assert!(!result.1, "exit 2 is not a pass: {result:?}");
    let evidence = fs::read_to_string(&result.2).expect("evidence");
    assert!(evidence.contains("exit: 2"), "{evidence}");
    assert!(evidence.contains("bridge-stderr"), "{evidence}");
    let board = fixture.daemon.board();
    let card = card_in(&board, "working", &fixture.card);
    assert!(
        card["gate_failures"].as_u64().unwrap_or(0) >= 1,
        "a failed gate fails the card: {card}"
    );
}

/// A running session does not emit gate_result from session.started alone
#[test]
fn a_running_session_does_not_emit_gate_result_from_session_started_alone() {
    let gates = serde_json::json!({
        "commands": [{
            "id": "marker",
            "argv": ["python3", "-c", "open('bridge-live','w').write('ran')"]
        }]
    });
    let mut fixture = start_card("live", Some(&gates.to_string()), Agent::Stay);
    wait_until(&mut fixture, has_started);
    thread::sleep(Duration::from_millis(1200));
    let events = read_events(&fixture.data, &fixture.card);
    assert!(
        events
            .iter()
            .all(|event| !matches!(event.kind, EventKind::GateResult { .. })),
        "session.started must not run gates: {events:?}"
    );
    assert!(
        events
            .iter()
            .all(|event| !matches!(event.kind, EventKind::AgentFinished)),
        "a live session is not finished: {events:?}"
    );
    assert!(!fixture.work.join("bridge-live").exists());
}

/// When the agent exits 0 and gates.json is missing, the card shows no gates configured
#[test]
fn when_the_agent_exits_0_and_gates_json_is_missing_the_card_shows_no_gates_configured() {
    let mut fixture = start_card("none", None, Agent::ExitZero);
    let events = wait_until(&mut fixture, has_no_gates);
    assert!(
        events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Blocked { reason } if reason == "no gates configured"
        )),
        "missing gates.json is recorded: {events:?}"
    );
    assert!(
        events
            .iter()
            .all(|event| !matches!(event.kind, EventKind::GateResult { .. })),
        "no gate_result is invented when gates.json is absent: {events:?}"
    );
    let board = fixture.daemon.board();
    let card = card_in(&board, "review", &fixture.card);
    assert_eq!(card["gates_note"], "no gates configured", "{card}");
}

/// A non-zero agent exit does not run gates or record a pass
#[test]
fn a_nonzero_agent_exit_does_not_run_gates_or_record_a_pass() {
    let gates = serde_json::json!({
        "commands": [{
            "id": "marker",
            "argv": ["python3", "-c", "open('bridge-crash','w').write('ran')"],
            "passed": true
        }]
    });
    let mut fixture = start_card("crash", Some(&gates.to_string()), Agent::ExitOne);
    wait_until(&mut fixture, has_started);
    thread::sleep(Duration::from_millis(1200));
    let events = read_events(&fixture.data, &fixture.card);
    assert!(
        events.iter().all(|event| !matches!(
            event.kind,
            EventKind::GateResult { .. } | EventKind::AgentFinished
        )),
        "a non-zero exit must not finish the card or run gates: {events:?}"
    );
    assert!(!fixture.work.join("bridge-crash").exists());
    let board = fixture.daemon.board();
    let _ = card_in(&board, "working", &fixture.card);
}

#[derive(Clone, Copy)]
enum Agent {
    ExitZero,
    ExitOne,
    Stay,
}

struct Fixture {
    data: PathBuf,
    work: PathBuf,
    card: String,
    daemon: Daemon,
}

fn start_card(label: &str, gates: Option<&str>, agent: Agent) -> Fixture {
    let root = temp_root(label);
    let data = root.join("data");
    let repo = root.join("repo");
    let base = init_repo(&repo, gates);
    let claude = write_agent(&root.join("claude"), agent);
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, &claude);
    daemon.wait_until_listening(port);
    let card = format!("bridge-{label}");
    let (status, raw) = http(
        port,
        "POST",
        &format!("/v1/projects/{PROJECT}/import"),
        Some(&ready_log(&card)),
    );
    assert_eq!(status, 200, "import {raw}");
    let body = serde_json::json!({
        "agent_id": "claude-code",
        "project_id": PROJECT,
        "org_id": ORG,
        "repo_id": "R",
        "repo_path": repo,
        "slug": "gates-bridge",
        "base_commit": base,
    })
    .to_string();
    let (status, raw) = http(
        port,
        "POST",
        &format!("/v1/cards/{card}/start"),
        Some(&body),
    );
    assert_eq!(status, 201, "start {raw}");
    let started: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let work = data.join("worktrees").join("R").join(&card);
    assert_eq!(started["workspace"], work.to_string_lossy().as_ref());
    Fixture {
        data,
        work,
        card,
        daemon,
    }
}

fn has_gate(events: &[Envelope]) -> bool {
    events
        .iter()
        .any(|event| matches!(event.kind, EventKind::GateResult { .. }))
}

fn has_started(events: &[Envelope]) -> bool {
    events
        .iter()
        .any(|event| matches!(event.kind, EventKind::AgentStarted { .. }))
}

fn has_no_gates(events: &[Envelope]) -> bool {
    events.iter().any(|event| {
        matches!(&event.kind, EventKind::Blocked { reason } if reason == "no gates configured")
    })
}

fn wait_until(fixture: &mut Fixture, done: fn(&[Envelope]) -> bool) -> Vec<Envelope> {
    let start = Instant::now();
    loop {
        let events = read_events(&fixture.data, &fixture.card);
        if done(&events) {
            return events;
        }
        if fixture.daemon.try_wait().is_some() || start.elapsed() > Duration::from_secs(15) {
            let (stdout, stderr) = fixture.daemon.output();
            panic!(
                "bridge did not settle for {}\n{events:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
                fixture.card
            );
        }
        thread::sleep(Duration::from_millis(30));
    }
}

fn ready_log(card: &str) -> String {
    let mut lines = String::new();
    let kinds = [
        EventKind::IdeaCaptured {
            title: card.to_owned(),
        },
        EventKind::SpecApproved {
            spec_ref: "specs/bridge.md".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
        EventKind::TaskReady,
    ];
    for (index, kind) in kinds.into_iter().enumerate() {
        let seq = (index as u64) + 1;
        let event = Envelope {
            id: format!("e{seq}"),
            seq,
            ts_ms: seq as i64,
            corr: Correlation {
                org_id: ORG.into(),
                project_id: PROJECT.into(),
                card_id: card.to_owned(),
                ..Default::default()
            },
            kind,
        };
        lines.push_str(&serde_json::to_string(&event).unwrap());
        lines.push('\n');
    }
    lines
}

fn init_repo(path: &Path, gates: Option<&str>) -> String {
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
    if let Some(gates) = gates {
        fs::write(path.join("gates.json"), gates).unwrap();
        git(path, &["add", "gates.json"]);
    }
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
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn write_agent(path: &Path, agent: Agent) -> PathBuf {
    let body = match agent {
        Agent::ExitZero => "#!/usr/bin/env python3\nraise SystemExit(0)\n",
        Agent::ExitOne => "#!/usr/bin/env python3\nimport sys\nraise SystemExit(0 if sys.argv[1:2] == ['auth'] else 1)\n",
        Agent::Stay => "#!/usr/bin/env python3\nimport os, sys, time\nif sys.argv[1:2] == ['auth']:\n    raise SystemExit(0)\nparent = os.getppid()\nwhile os.getppid() == parent:\n    time.sleep(0.2)\n",
    };
    fs::write(path, body).unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
    path.to_path_buf()
}

fn server_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sidecars/t4/server")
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

fn card_in<'a>(board: &'a serde_json::Value, lane: &str, id: &str) -> &'a serde_json::Value {
    board["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .find(|item| item["lane"] == lane)
        .unwrap_or_else(|| panic!("{id} missing lane {lane}: {board}"))["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .find(|card| card["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not in {lane}: {board}"))
}

fn line_reader(stdout: impl Read + Send + 'static) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(line) => {
                    if tx.send(line).is_err() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    });
    rx
}

fn recv_line(lines: &std::sync::mpsc::Receiver<String>) -> String {
    lines
        .recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|_| panic!("sidecar line timed out"))
}

fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-t4-gates-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn ephemeral_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("ephemeral")
        .local_addr()
        .expect("addr")
        .port()
}

struct Daemon {
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data: &Path, port: u16, claude: &Path) -> Self {
        let server = server_path();
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().expect("utf-8"),
            ])
            .env("JARVIS_T4_COMMAND", server)
            .env("JARVIS_CLAUDE_BIN", claude)
            .env("JARVIS_AGENTS", "claude-code")
            .env_remove("JARVIS_ORG_TOKENS")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        let stdout = pipe(child.stdout.take().expect("stdout"));
        let stderr = pipe(child.stderr.take().expect("stderr"));
        Self {
            port,
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn wait_until_listening(&mut self, port: u16) {
        let start = Instant::now();
        loop {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                panic!("jarvisd exited before listen\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            if TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok() {
                return;
            }
            if start.elapsed() > Duration::from_secs(10) {
                let (stdout, stderr) = self.output();
                panic!("jarvisd did not listen\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn board(&mut self) -> serde_json::Value {
        let path = format!("/v1/projects/{PROJECT}/board");
        let (status, raw) = http(self.port, "GET", &path, None);
        assert_eq!(status, 200, "{raw}");
        serde_json::from_str(&raw).unwrap_or_else(|err| panic!("board json ({err}): {raw}"))
    }

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child
            .as_mut()
            .expect("child")
            .try_wait()
            .ok()
            .flatten()
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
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
