//! Acceptance tests for US-010. Each test name states its criterion.
//!
//! The daemon is the real `jarvisd` binary. The provider is a fake script
//! passed in `JARVIS_T4_COMMAND`. Events are read back from the append-only log.

use std::fs;
use std::io::Read;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use jarvis_events::{Envelope, EventKind, ModelFamily, Workspace};
use jarvis_store::EventStore;

const PARENT_WATCH: &str = r#"
import os, time
parent = os.getppid()
def parent_alive():
    return os.getppid() == parent
"#;

/// The T4 server runs as a child process of jarvisd, started and supervised by it, with its home in `<data>/t4`
#[test]
fn the_t4_server_runs_as_a_child_process_of_jarvisd_with_its_home_in_data_t4() {
    let root = temp_root("home");
    let data = root.join("data");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, None, port);
    daemon.wait_until_listening(port);
    let daemon_pid = daemon.id();
    let home = data.join("t4");
    let start = Instant::now();
    let child = loop {
        if let Some(pid) = child_running_server(daemon_pid) {
            break pid;
        }
        if let Some(status) = daemon.try_wait() {
            let (stdout, stderr) = daemon.output();
            panic!("jarvisd exited {status}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = daemon.kill_and_reap();
            let (stdout, stderr) = daemon.output();
            panic!("t4 server was not started\nstdout:\n{stdout}\nstderr:\n{stderr}");
        }
        thread::sleep(Duration::from_millis(30));
    };
    assert_eq!(ppid(child), daemon_pid, "T4 server must be jarvisd's child");
    let cmdline = cmdline(child);
    assert!(
        cmdline.contains("sidecars/t4/server"),
        "child is not the T4 server: {cmdline}"
    );
    let environ = proc_environ(child);
    let home_text = home.to_string_lossy().into_owned();
    assert!(
        environ.contains(&format!("HOME={home_text}")),
        "HOME is not <data>/t4\n{environ}"
    );
    assert!(
        environ.contains(&format!("T4_HOME={home_text}")),
        "T4_HOME is not <data>/t4\n{environ}"
    );
    assert!(home.is_dir(), "jarvisd did not create {}", home.display());
    let cwd = fs::read_link(format!("/proc/{child}/cwd")).expect("cwd");
    assert_eq!(
        cwd.canonicalize().unwrap(),
        home.canonicalize().unwrap(),
        "provider working directory is its home"
    );
}

/// Integration test with a fake provider script covers each mapping
#[test]
fn integration_test_with_a_fake_provider_script_covers_each_mapping() {
    let root = temp_root("map");
    let data = root.join("data");
    let script = root.join("provider.py");
    fs::write(
        &script,
        format!(
            r#"
import json, os, sys, time
{PARENT_WATCH}
def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
base = {{"orgId": "amaris", "projectId": "jarvis", "cardId": "map-card", "agentId": "claude-code"}}
emit({{**base, "type": "start", "family": "anthropic", "branch": "jarvis/map-card-fix", "workspace": {{"kind": "worktree", "path": "/data/worktrees/R/map-card"}}}})
emit({{**base, "type": "request.opened", "requestType": "command_execution_approval", "detail": "allow cargo test"}})
emit({{**base, "type": "turn.completed", "state": "completed"}})
emit({{**base, "type": "process.exited", "code": 3}})
while parent_alive():
    time.sleep(0.2)
"#
        ),
    )
    .unwrap();

    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, Some(&script), port);
    daemon.wait_until_listening(port);
    let events = wait_events(&data, "map-card", 4, &mut daemon);
    assert_eq!(events.len(), 4, "fake script should cover four mappings");
    match &events[0].kind {
        EventKind::AgentStarted {
            family,
            workspace,
            branch,
        } => {
            assert_eq!(*family, ModelFamily::Anthropic);
            assert_eq!(branch, "jarvis/map-card-fix");
            assert_eq!(
                workspace,
                &Workspace::Worktree {
                    path: "/data/worktrees/R/map-card".into(),
                }
            );
        }
        other => panic!("start did not map to agent_started: {other:?}"),
    }
    match &events[1].kind {
        EventKind::AgentNeedsInput { reason } => assert_eq!(reason, "allow cargo test"),
        other => panic!("approval request did not map to agent_needs_input: {other:?}"),
    }
    assert!(
        matches!(events[2].kind, EventKind::AgentFinished),
        "turn complete did not map to agent_finished: {:?}",
        events[2].kind
    );
    match &events[3].kind {
        EventKind::Blocked { reason } => assert_eq!(reason, "process exit 3"),
        other => panic!("process exit ≠ 0 did not map to blocked: {other:?}"),
    }
    assert_eq!(events[0].corr.card_id, "map-card");
    assert_eq!(events[0].seq, 1);
    assert_eq!(events[3].seq, 4);
}

/// Given the sidecar crashes, When jarvisd detects it, Then it restarts within 5 s and emits blocked on affected cards
#[test]
fn given_the_sidecar_crashes_when_jarvisd_detects_it_then_it_restarts_within_5_s_and_emits_blocked()
{
    let root = temp_root("crash");
    let data = root.join("data");
    let script = root.join("crash.py");
    fs::write(
        &script,
        format!(
            r#"
import json, os, sys, time
from pathlib import Path
{PARENT_WATCH}
home = Path(os.environ["HOME"])
gen = home / "generation"
n = int(gen.read_text()) + 1 if gen.exists() else 1
gen.write_text(str(n))
def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
if n == 1:
    emit({{
        "type": "session.started",
        "cardId": "done-card",
        "orgId": "amaris",
        "projectId": "jarvis",
        "agentId": "claude-code",
        "family": "anthropic",
        "branch": "jarvis/done-card",
        "workspace": {{"kind": "worktree", "path": "/tmp/done-card"}},
    }})
    emit({{"type": "turn.completed", "cardId": "done-card", "state": "completed"}})
    emit({{
        "type": "session.started",
        "cardId": "crash-card",
        "orgId": "amaris",
        "projectId": "jarvis",
        "agentId": "claude-code",
        "family": "anthropic",
        "branch": "jarvis/crash-card",
        "workspace": {{"kind": "worktree", "path": "/tmp/crash-card"}},
    }})
    (home / "crashed_at").write_text(f"{{time.time():.6f}}")
    sys.exit(1)
if n == 2:
    (home / "restarted_pid").write_text(str(os.getpid()))
    (home / "restarted_at").write_text(f"{{time.time():.6f}}")
while parent_alive():
    time.sleep(0.2)
"#
        ),
    )
    .unwrap();

    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, Some(&script), port);
    daemon.wait_until_listening(port);
    let home = data.join("t4");
    wait_for_file(&home.join("restarted_at"), &mut daemon);
    wait_for_file(&home.join("restarted_pid"), &mut daemon);
    let crashed: f64 = fs::read_to_string(home.join("crashed_at"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let restarted: f64 = fs::read_to_string(home.join("restarted_at"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let gap = restarted - crashed;
    assert!(
        (0.0..=5.0).contains(&gap),
        "sidecar restart took {gap} s, bound is 5 s"
    );
    let restarted_pid: u32 = fs::read_to_string(home.join("restarted_pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(
        ppid(restarted_pid),
        daemon.id(),
        "restarted provider must still be jarvisd's child"
    );
    let events = wait_events(&data, "crash-card", 2, &mut daemon);
    assert!(
        events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Blocked { reason } if reason == "process exit 1"
        )),
        "affected card did not get blocked: {events:?}"
    );
    let done = wait_events(&data, "done-card", 2, &mut daemon);
    assert!(
        done.iter()
            .all(|event| !matches!(event.kind, EventKind::Blocked { .. })),
        "a finished card is not affected by the sidecar crash: {done:?}"
    );
}

fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-t4-{label}-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn ephemeral_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("ephemeral");
    listener.local_addr().expect("addr").port()
}

fn wait_for_file(path: &Path, daemon: &mut Daemon) {
    let start = Instant::now();
    while !path.exists() {
        if let Some(status) = daemon.try_wait() {
            let (stdout, stderr) = daemon.output();
            panic!(
                "jarvisd exited {status} before {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
                path.display()
            );
        }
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
        if let Some(status) = daemon.try_wait() {
            let (stdout, stderr) = daemon.output();
            panic!(
                "jarvisd exited {status} before {count} events for {card}\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = daemon.kill_and_reap();
            let (stdout, stderr) = daemon.output();
            panic!(
                "timed out waiting for {count} events for {card}\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
        }
        thread::sleep(Duration::from_millis(30));
    }
}

fn ppid(pid: u32) -> u32 {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).expect("status");
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            return rest.trim().parse().expect("ppid");
        }
    }
    panic!("no PPid for {pid}");
}

fn child_running_server(parent: u32) -> Option<u32> {
    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if ppid_if_alive(pid) == Some(parent) && cmdline(pid).contains("sidecars/t4/server") {
            return Some(pid);
        }
    }
    None
}

fn ppid_if_alive(pid: u32) -> Option<u32> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            return rest.trim().parse().ok();
        }
    }
    None
}

fn cmdline(pid: u32) -> String {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    String::from_utf8_lossy(&raw).replace('\0', " ")
}

fn proc_environ(pid: u32) -> String {
    let raw = fs::read(format!("/proc/{pid}/environ")).expect("environ");
    String::from_utf8_lossy(&raw).replace('\0', "\n")
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data: &Path, script: Option<&Path>, port: u16) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().expect("data dir utf-8"),
            ])
            .env_remove("JARVIS_T4_COMMAND")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(script) = script {
            command.env("JARVIS_T4_COMMAND", format!("python3 {}", script.display()));
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        let stdout = pipe(child.stdout.take().expect("stdout"));
        let stderr = pipe(child.stderr.take().expect("stderr"));
        Self {
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn id(&self) -> u32 {
        self.child.as_ref().expect("child").id()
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
                let _ = self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!("jarvisd did not listen\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child
            .as_mut()
            .expect("child")
            .try_wait()
            .ok()
            .flatten()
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
