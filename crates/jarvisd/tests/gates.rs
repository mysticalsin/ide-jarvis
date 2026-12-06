//! Acceptance tests for US-018. Each test name states its criterion.
//!
//! The daemon is the real `jarvisd` binary. A fake provider emits
//! `agent_finished`. Gates run in a real git checkout.

use std::collections::BTreeSet;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_events::{Correlation, Envelope, EventKind, TaskSize};
use jarvis_store::EventStore;
use serde_json::Value;

const PROJECT: &str = "gates";
const ORG: &str = "amaris";

/// When `agent_finished` is posted, `jarvisd` runs each `commands[]` entry from the repo's `gates.json` in the worktree and emits `gate_result` with exit status and an evidence path holding stdout and stderr
#[test]
fn when_agent_finished_is_posted_jarvisd_runs_each_commands_entry_and_emits_gate_result_with_exit_status_and_evidence(
) {
    let root = temp_root("run");
    let work = checkout(&root);
    let gates = serde_json::json!({
        "commands": [
            {
                "id": "speak",
                "argv": ["python3", "-c", "import sys; sys.stdout.write('hello-stdout\\n'); sys.stderr.write('hello-stderr\\n')"]
            },
            {
                "id": "marker",
                "argv": ["python3", "-c", "open('us018-ran','w').write('ok')"]
            }
        ]
    });
    fs::write(work.join("gates.json"), gates.to_string()).unwrap();
    let mut fixture = finish_card(&root, &work, "run-card");
    // `finish_card` returns when the first `gate_result` is stored. The second
    // command is still running, so poll until both results are in the log.
    let started = Instant::now();
    let events = loop {
        let events = gate_results(&mut fixture);
        if events.len() >= 2 || started.elapsed() > Duration::from_secs(15) {
            break events;
        }
        thread::sleep(Duration::from_millis(30));
    };
    assert_eq!(
        events.len(),
        2,
        "each commands[] entry emits one gate_result: {events:?}"
    );
    let speak = events
        .iter()
        .find(|event| event.gate == "speak")
        .expect("speak");
    assert!(speak.passed, "exit status 0 is passed: {speak:?}");
    let evidence = fs::read_to_string(&speak.evidence).unwrap_or_else(|err| {
        panic!("evidence path {} ({err})", speak.evidence);
    });
    assert!(
        evidence.contains("exit: 0"),
        "evidence holds the exit status: {evidence}"
    );
    assert!(
        evidence.contains("hello-stdout"),
        "evidence holds stdout: {evidence}"
    );
    assert!(
        evidence.contains("hello-stderr"),
        "evidence holds stderr: {evidence}"
    );
    let marker = events
        .iter()
        .find(|event| event.gate == "marker")
        .expect("marker");
    assert!(marker.passed, "{marker:?}");
    assert_eq!(
        fs::read_to_string(work.join("us018-ran")).unwrap(),
        "ok",
        "the command ran in the worktree"
    );
    let board = fixture.daemon.board();
    let card = card_in(&board, "review", "run-card");
    assert_eq!(card["gate_failures"], 0);
}

/// Advisory gates (`"advisory": true`) emit results but never fail the card
#[test]
fn advisory_gates_emit_results_but_never_fail_the_card() {
    let root = temp_root("advisory");
    let work = checkout(&root);
    let gates = serde_json::json!({
        "commands": [
            {
                "id": "advice",
                "argv": ["python3", "-c", "import sys; sys.stderr.write('advice-stderr\\n'); sys.exit(3)"],
                "advisory": true,
                "install": "bash scripts/build-impeccable-detect.sh"
            }
        ]
    });
    fs::write(work.join("gates.json"), gates.to_string()).unwrap();
    let mut fixture = finish_card(&root, &work, "advice-card");
    let events = gate_results(&mut fixture);
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(
        !events[0].passed,
        "a failing advisory gate still emits its result"
    );
    assert!(events[0].advisory, "{events:?}");
    assert_eq!(events[0].gate, "advice");
    let evidence = fs::read_to_string(&events[0].evidence).expect("evidence path");
    assert!(evidence.contains("exit: 3"), "{evidence}");
    assert!(evidence.contains("advice-stderr"), "{evidence}");
    let board = fixture.daemon.board();
    let card = card_in(&board, "review", "advice-card");
    assert_eq!(
        card["gate_failures"], 0,
        "advisory failure must not fail the card: {card}"
    );
    assert!(card["gates_note"].is_null());
}

/// Given a gate command missing on the machine, Then `gate_result` is failed with evidence `command not found: <argv0>` and the gate's `install` hint
#[test]
fn given_a_gate_command_missing_on_the_machine_then_gate_result_is_failed_with_command_not_found_and_the_install_hint(
) {
    let root = temp_root("missing");
    let work = checkout(&root);
    let install = "pip install -r requirements-dev.txt";
    let argv0 = "jarvis-gate-not-installed";
    let gates = serde_json::json!({
        "commands": [
            {
                "id": "ruff",
                "argv": [argv0, "check", "."],
                "install": install
            }
        ]
    });
    fs::write(work.join("gates.json"), gates.to_string()).unwrap();
    let mut fixture = finish_card(&root, &work, "missing-card");
    let events = gate_results(&mut fixture);
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(
        !events[0].passed,
        "missing command fails the gate: {events:?}"
    );
    assert!(
        events[0]
            .evidence
            .contains(&format!("command not found: {argv0}")),
        "evidence `command not found: {argv0}`: {}",
        events[0].evidence
    );
    assert!(
        events[0].evidence.contains(install),
        "evidence includes the install hint: {}",
        events[0].evidence
    );
}

/// Given a repo without `gates.json`, Then the card shows "no gates configured" and stays In review
#[test]
fn given_a_repo_without_gates_json_then_the_card_shows_no_gates_configured_and_stays_in_review() {
    let root = temp_root("none");
    let work = checkout(&root);
    assert!(!work.join("gates.json").exists());
    let mut fixture = finish_card(&root, &work, "none-card");
    let stored = fixture.events();
    assert!(
        stored.iter().any(|event| matches!(
            &event.kind,
            EventKind::Blocked { reason } if reason == "no gates configured"
        )),
        "missing gates.json is recorded: {stored:?}"
    );
    assert!(
        stored
            .iter()
            .all(|event| !matches!(event.kind, EventKind::GateResult { .. })),
        "no gate_result is invented when gates.json is absent: {stored:?}"
    );
    let board = fixture.daemon.board();
    let card = card_in(&board, "review", "none-card");
    assert_eq!(card["gates_note"], "no gates configured", "{card}");
    assert!(card["blocked"].is_null(), "{card}");
}

#[derive(Debug)]
struct Ran {
    passed: bool,
    advisory: bool,
    gate: String,
    evidence: String,
}

struct Fixture {
    data: PathBuf,
    daemon: Daemon,
    card: String,
}

impl Fixture {
    fn events(&self) -> Vec<Envelope> {
        let store = EventStore::open(self.data.join("events.sqlite")).expect("open log");
        store.read(&self.card).expect("read card")
    }
}

fn gate_results(fixture: &mut Fixture) -> Vec<Ran> {
    fixture
        .events()
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::GateResult {
                gate,
                passed,
                evidence,
                advisory,
            } => Some(Ran {
                passed,
                advisory,
                gate,
                evidence,
            }),
            _ => None,
        })
        .collect()
}

fn finish_card(root: &Path, work: &Path, card: &str) -> Fixture {
    let data = root.join("data");
    fs::create_dir_all(&data).unwrap();
    let script = root.join("provider.py");
    fs::write(&script, PROVIDER).unwrap();
    let mut daemon = Daemon::spawn_owning(&data, &script);
    let imported = daemon.post_import(&prefix(card));
    assert_eq!(imported["stored"], 3, "{imported}");
    assert_eq!(imported["rejections"], 0, "{imported}");
    let go = serde_json::json!({
        "orgId": ORG,
        "projectId": PROJECT,
        "cardId": card,
        "workspace": work,
    });
    let home = data.join("t4");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("go"), go.to_string()).unwrap();
    let start = Instant::now();
    loop {
        let events = read_events(&data, card);
        let finished = events
            .iter()
            .any(|event| matches!(event.kind, EventKind::AgentFinished));
        let settled = finished
            && (events
                .iter()
                .any(|event| matches!(event.kind, EventKind::GateResult { .. }))
                || events.iter().any(|event| {
                    matches!(&event.kind, EventKind::Blocked { reason } if reason == "no gates configured")
                }));
        if settled {
            // A later command in gates.json can still be writing. Wait until the
            // log stops growing so every command's gate_result is visible.
            thread::sleep(Duration::from_millis(400));
            let later = read_events(&data, card);
            if later.len() == events.len() {
                break;
            }
        }
        if daemon.try_wait().is_some() || start.elapsed() > Duration::from_secs(15) {
            let (stdout, stderr) = daemon.output();
            panic!(
                "gates did not settle for {card}: {events:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
        }
        thread::sleep(Duration::from_millis(30));
    }
    Fixture {
        data,
        daemon,
        card: card.to_owned(),
    }
}

fn prefix(card: &str) -> String {
    let mut lines = String::new();
    let kinds = [
        EventKind::IdeaCaptured {
            title: card.to_owned(),
        },
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/x".into(),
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

fn checkout(root: &Path) -> PathBuf {
    let work = root.join("repo");
    fs::create_dir_all(&work).unwrap();
    let init = Command::new("git")
        .args(["init"])
        .current_dir(&work)
        .output()
        .expect("git init");
    assert!(
        init.status.success(),
        "git init: {}",
        String::from_utf8_lossy(&init.stderr)
    );
    work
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

fn card_in<'a>(board: &'a Value, lane: &str, id: &str) -> &'a Value {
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

const PROVIDER: &str = r#"
import json, os, sys, time
from pathlib import Path
parent = os.getppid()
def parent_alive():
    return os.getppid() == parent
go = Path(os.environ["HOME"]) / "go"
while parent_alive() and not go.exists():
    time.sleep(0.05)
if not go.exists():
    sys.exit(0)
cfg = json.loads(go.read_text())
def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
base = {
    "orgId": cfg["orgId"],
    "projectId": cfg["projectId"],
    "cardId": cfg["cardId"],
    "agentId": "claude-code",
}
emit({
    **base,
    "type": "session.started",
    "family": "anthropic",
    "branch": "jarvis/gates",
    "workspace": {"kind": "worktree", "path": cfg["workspace"]},
})
emit({**base, "type": "turn.completed", "state": "completed"})
while parent_alive():
    time.sleep(0.2)
"#;

fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-us018-{label}-{}-{}",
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
    fn spawn(data: &Path, script: &Path, port: u16) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().expect("utf-8"),
            ])
            .env("JARVIS_T4_COMMAND", format!("python3 {}", script.display()))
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

    /// Bind a free port and return only after this child owns the listen socket.
    ///
    /// Another `jarvisd` test can take the port in the gap between releasing the
    /// probe listener and this child calling `bind`. A TCP connect is not proof
    /// that this child is the listener.
    fn spawn_owning(data: &Path, script: &Path) -> Self {
        let mut failure = String::new();
        for _ in 0..20 {
            let port = ephemeral_port();
            let mut daemon = Self::spawn(data, script, port);
            match daemon.wait_until_owning() {
                Ok(()) => return daemon,
                Err(message) => failure = message,
            }
        }
        panic!("jarvisd did not listen on its own port\n{failure}");
    }

    fn wait_until_owning(&mut self) -> Result<(), String> {
        let start = Instant::now();
        let want = format!("127.0.0.1:{}", self.port);
        loop {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                return Err(format!(
                    "jarvisd exited before listen\nstdout:\n{stdout}\nstderr:\n{stderr}"
                ));
            }
            let pid = self.child.as_ref().expect("child").id();
            if child_listens_on(pid, &want) {
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(10) {
                let (stdout, stderr) = self.output();
                return Err(format!(
                    "jarvisd did not listen\nstdout:\n{stdout}\nstderr:\n{stderr}"
                ));
            }
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn post_import(&mut self, body: &str) -> Value {
        let path = format!("/v1/projects/{PROJECT}/import");
        let mut last = String::from("no attempt");
        for _ in 0..20 {
            if self.try_wait().is_some() {
                break;
            }
            match http(self.port, "POST", &path, Some(body.as_bytes())) {
                Ok((status, raw)) => {
                    assert_eq!(status, 200, "{raw}");
                    return serde_json::from_str(&raw)
                        .unwrap_or_else(|err| panic!("import json ({err}): {raw}"));
                }
                Err(err) => {
                    last = err;
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
        let (stdout, stderr) = self.output();
        panic!("import failed ({last})\nstdout:\n{stdout}\nstderr:\n{stderr}");
    }

    fn board(&mut self) -> Value {
        let path = format!("/v1/projects/{PROJECT}/board");
        let (status, raw) = http(self.port, "GET", &path, None).unwrap_or_else(|err| {
            let (stdout, stderr) = self.output();
            panic!("board failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
        });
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
            .map(|h| h.join().unwrap_or_default())
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|h| h.join().unwrap_or_default())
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

fn child_listens_on(pid: u32, want: &str) -> bool {
    let inodes = socket_inodes(pid);
    if inodes.is_empty() {
        return false;
    }
    let Ok(table) = fs::read_to_string("/proc/net/tcp") else {
        return false;
    };
    for line in table.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 || fields[3] != "0A" || !inodes.contains(fields[9]) {
            continue;
        }
        if decode_v4(fields[1]).as_deref() == Some(want) {
            return true;
        }
    }
    false
}

fn socket_inodes(pid: u32) -> BTreeSet<String> {
    let mut inodes = BTreeSet::new();
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fd")) else {
        return inodes;
    };
    for entry in entries.flatten() {
        let Ok(target) = fs::read_link(entry.path()) else {
            continue;
        };
        let text = target.to_string_lossy();
        if let Some(inode) = text
            .strip_prefix("socket:[")
            .and_then(|rest| rest.strip_suffix(']'))
        {
            inodes.insert(inode.to_owned());
        }
    }
    inodes
}

fn decode_v4(local: &str) -> Option<String> {
    let (ip_hex, port_hex) = local.split_once(':')?;
    let ip = u32::from_str_radix(ip_hex, 16).ok()?;
    let octets = ip.to_le_bytes();
    let port = u16::from_str_radix(port_hex, 16).ok()?;
    Some(format!(
        "{}.{}.{}.{}:{port}",
        octets[0], octets[1], octets[2], octets[3]
    ))
}

fn pipe(mut reader: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = reader.read_to_string(&mut buf);
        buf
    })
}

fn http(port: u16, method: &str, path: &str, body: Option<&[u8]>) -> Result<(u16, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(body) = body {
        head.push_str("Content-Type: application/x-ndjson\r\n");
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    if let Some(body) = body {
        stream.write_all(body).map_err(|err| err.to_string())?;
    }
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if http_complete(&raw) {
                    break;
                }
                return Err(err.to_string());
            }
            Err(err) => return Err(err.to_string()),
        }
        if http_complete(&raw) {
            break;
        }
    }
    let text = String::from_utf8(raw).map_err(|err| err.to_string())?;
    let (headers, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("bad http: {text}"))?;
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("no status: {headers}"))?;
    let body = if let Some(len) = content_length(headers) {
        let bytes = rest.as_bytes();
        if bytes.len() < len {
            return Err(format!("short body: have {} want {len}", bytes.len()));
        }
        String::from_utf8(bytes[..len].to_vec()).map_err(|err| err.to_string())?
    } else {
        rest.to_owned()
    };
    Ok((status, body))
}

fn http_complete(raw: &[u8]) -> bool {
    let Some(header_end) = raw.windows(4).position(|window| window == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let Some(len) = content_length(&head) else {
        return false;
    };
    raw.len() >= header_end + 4 + len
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
