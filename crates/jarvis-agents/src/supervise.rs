//! Keep one provider process alive under `<data>/t4`.
//!
//! The process is spawned with `HOME` and `T4_HOME` set to that directory, and
//! with that directory as its working directory. Stdout is a stream of session
//! events. When the process exits, open sessions are mapped and the process is
//! started again. A failed `spawn` waits briefly so a missing binary cannot
//! spin; an exit is restarted immediately so a crash is back within 5 seconds.

use std::path::Path;
use std::time::Duration;

use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::Mutex;
use tokio::time::sleep;

use crate::map::{map_provider_line, map_sidecar_exit, BridgeEvent, BridgeState};
use crate::t4_home;

/// Program `jarvisd` executes as the provider server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarCommand {
    pub program: String,
    pub args: Vec<String>,
}

const SPAWN_RETRY: Duration = Duration::from_millis(200);

/// Stdin of the running provider process. `session.start` lines go here.
#[derive(Clone)]
pub struct SidecarIn {
    slot: Arc<Mutex<Option<ChildStdin>>>,
}

impl Default for SidecarIn {
    fn default() -> Self {
        Self::new()
    }
}

impl SidecarIn {
    #[must_use]
    pub fn new() -> Self {
        Self {
            slot: Arc::new(Mutex::new(None)),
        }
    }

    /// Write one JSON command. Waits until the process has a stdin.
    pub async fn send_line(&self, line: &str) -> Result<(), String> {
        let started = std::time::Instant::now();
        loop {
            if self.try_send(line).await? {
                return Ok(());
            }
            if started.elapsed() > Duration::from_secs(2) {
                return Err("provider sidecar not ready".to_owned());
            }
            sleep(Duration::from_millis(20)).await;
        }
    }

    async fn try_send(&self, line: &str) -> Result<bool, String> {
        let mut guard = self.slot.lock().await;
        let Some(stdin) = guard.as_mut() else {
            return Ok(false);
        };
        let mut payload = Vec::from(line.as_bytes());
        if !line.ends_with('\n') {
            payload.push(b'\n');
        }
        stdin
            .write_all(&payload)
            .await
            .map_err(|err| err.to_string())?;
        stdin.flush().await.map_err(|err| err.to_string())?;
        Ok(true)
    }

    async fn replace(&self, stdin: ChildStdin) {
        *self.slot.lock().await = Some(stdin);
    }

    async fn clear(&self) {
        *self.slot.lock().await = None;
    }
}

/// Supervise `command` until the task is dropped. `on_event` runs on the
/// daemon's runtime; it must not await.
pub async fn run_sidecar(
    command: SidecarCommand,
    data_dir: &Path,
    input: SidecarIn,
    mut on_event: impl FnMut(BridgeEvent) + Send,
) {
    let home = t4_home(data_dir);
    if let Err(err) = std::fs::create_dir_all(&home) {
        jarvis_log::error(
            "jarvis.provider",
            &format!("provider home {}: {err}", home.display()),
        );
        return;
    }
    let mut state = BridgeState::default();
    loop {
        match spawn_once(&command, &home, &input, &mut state, &mut on_event).await {
            Step::RestartImmediately => {}
            Step::RetrySpawn => sleep(SPAWN_RETRY).await,
        }
    }
}

enum Step {
    RestartImmediately,
    RetrySpawn,
}

async fn spawn_once(
    command: &SidecarCommand,
    home: &Path,
    input: &SidecarIn,
    state: &mut BridgeState,
    on_event: &mut impl FnMut(BridgeEvent),
) -> Step {
    let mut child = match spawn(command, home) {
        Ok(child) => child,
        Err(err) => {
            jarvis_log::error(
                "jarvis.provider",
                &format!("provider spawn {}: {err}", command.program),
            );
            return Step::RetrySpawn;
        }
    };
    let Some(stdin) = child.stdin.take() else {
        let _ = child.kill().await;
        return Step::RetrySpawn;
    };
    input.replace(stdin).await;
    let Some(stdout) = child.stdout.take() else {
        input.clear().await;
        let _ = child.kill().await;
        return Step::RetrySpawn;
    };
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(drain_stderr(stderr));
    }
    let mut lines = BufReader::new(stdout).lines();
    loop {
        tokio::select! {
            biased;
            line = lines.next_line() => {
                match line {
                    Ok(Some(line)) => dispatch(&line, state, on_event),
                    Ok(None) => break,
                    Err(err) => {
                        jarvis_log::error(
                            "jarvis.provider",
                            &format!("provider stdout: {err}"),
                        );
                        break;
                    }
                }
            }
            status = child.wait() => {
                drain(&mut lines, state, on_event).await;
                finish(status, state, on_event);
                input.clear().await;
                return Step::RestartImmediately;
            }
        }
    }
    let status = child.wait().await;
    finish(status, state, on_event);
    input.clear().await;
    Step::RestartImmediately
}

fn spawn(command: &SidecarCommand, home: &Path) -> std::io::Result<Child> {
    Command::new(&command.program)
        .args(&command.args)
        .current_dir(home)
        .env("HOME", home)
        .env("T4_HOME", home)
        .env("PYTHONUNBUFFERED", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
}

async fn drain_stderr(stderr: tokio::process::ChildStderr) {
    let mut lines = BufReader::new(stderr).lines();
    loop {
        match lines.next_line().await {
            Ok(Some(line)) => {
                jarvis_log::error("jarvis.provider", &format!("provider stderr: {line}"));
            }
            Ok(None) => break,
            Err(err) => {
                jarvis_log::error("jarvis.provider", &format!("provider stderr: {err}"));
                break;
            }
        }
    }
}

fn dispatch(line: &str, state: &mut BridgeState, on_event: &mut impl FnMut(BridgeEvent)) {
    for event in map_provider_line(line, state) {
        on_event(event);
    }
}

async fn drain(
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    state: &mut BridgeState,
    on_event: &mut impl FnMut(BridgeEvent),
) {
    while let Ok(Some(line)) = lines.next_line().await {
        dispatch(&line, state, on_event);
    }
}

fn finish(
    status: std::io::Result<std::process::ExitStatus>,
    state: &mut BridgeState,
    on_event: &mut impl FnMut(BridgeEvent),
) {
    let code = match status {
        Ok(status) => status.code(),
        Err(err) => {
            jarvis_log::error("jarvis.provider", &format!("provider wait: {err}"));
            None
        }
    };
    for event in map_sidecar_exit(code, state) {
        on_event(event);
    }
}
