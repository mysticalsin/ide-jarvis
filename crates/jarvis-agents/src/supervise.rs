//! Keep one provider process alive under `<data>/t4`.
//!
//! The process is spawned with `HOME` and `T4_HOME` set to that directory, and
//! with that directory as its working directory. Stdout is a stream of session
//! events. When the process exits, open sessions are mapped and the process is
//! started again. A failed `spawn` waits briefly so a missing binary cannot
//! spin; an exit is restarted immediately so a crash is back within 5 seconds.

use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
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

/// Supervise `command` until the task is dropped. `on_event` runs on the
/// daemon's runtime; it must not await.
pub async fn run_sidecar(
    command: SidecarCommand,
    data_dir: &Path,
    mut on_event: impl FnMut(BridgeEvent) + Send,
) {
    let home = t4_home(data_dir);
    if let Err(err) = std::fs::create_dir_all(&home) {
        eprintln!("t4 home {}: {err}", home.display());
        return;
    }
    let mut state = BridgeState::default();
    loop {
        match spawn_once(&command, &home, &mut state, &mut on_event).await {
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
    state: &mut BridgeState,
    on_event: &mut impl FnMut(BridgeEvent),
) -> Step {
    let mut child = match spawn(command, home) {
        Ok(child) => child,
        Err(err) => {
            eprintln!("t4 spawn {}: {err}", command.program);
            return Step::RetrySpawn;
        }
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return Step::RetrySpawn;
    };
    let mut lines = BufReader::new(stdout).lines();
    loop {
        tokio::select! {
            biased;
            line = lines.next_line() => {
                match line {
                    Ok(Some(line)) => dispatch(&line, state, on_event),
                    Ok(None) => break,
                    Err(err) => {
                        eprintln!("t4 stdout: {err}");
                        break;
                    }
                }
            }
            status = child.wait() => {
                drain(&mut lines, state, on_event).await;
                finish(status, state, on_event);
                return Step::RestartImmediately;
            }
        }
    }
    let status = child.wait().await;
    finish(status, state, on_event);
    Step::RestartImmediately
}

fn spawn(command: &SidecarCommand, home: &Path) -> std::io::Result<Child> {
    Command::new(&command.program)
        .args(&command.args)
        .current_dir(home)
        .env("HOME", home)
        .env("T4_HOME", home)
        .env("PYTHONUNBUFFERED", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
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
            eprintln!("t4 wait: {err}");
            None
        }
    };
    for event in map_sidecar_exit(code, state) {
        on_event(event);
    }
}
