//! Spawn the provider server and append each event it causes.
//!
//! `JARVIS_T4_COMMAND` overrides the binary (tests point it at a fake provider
//! script). Otherwise the daemon runs `sidecars/t4/server` from this repo.
//!
//! `session.started` binds the worktree it names. `gates.file` on that line is
//! a path, not a verdict. When the card's agent process exits 0, the daemon
//! sends `session.finish`. The server answers `turn.completed`, which becomes
//! `agent_finished`, and this module runs `<worktree>/gates.json`. A non-zero
//! exit does not finish the card and does not run gates.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jarvis_agents::{run_sidecar, BridgeEvent, SidecarCommand, SidecarIn};
use jarvis_events::{Correlation, Envelope, EventKind, Workspace};
use jarvis_pty::SessionOwner;

use crate::board_route;

static INPUT: OnceLock<SidecarIn> = OnceLock::new();
static BINDS: Mutex<BTreeMap<(String, String), SessionBind>> = Mutex::new(BTreeMap::new());

#[derive(Clone)]
struct SessionBind {
    org_id: String,
    project_id: String,
    card_id: String,
    agent_id: Option<String>,
    worktree: PathBuf,
}

pub fn spawn_t4(data_dir: PathBuf) {
    let command = command_from_env();
    let input = SidecarIn::new();
    let _ = INPUT.set(input.clone());
    tokio::spawn(async move {
        run_sidecar(command, &data_dir, input, |event| {
            if let Err(err) = record(event) {
                jarvis_log::error("jarvis.provider", &format!("provider bridge: {err}"));
            }
        })
        .await;
    });
    watch_agent_exits();
}

/// Ask the provider process to start one session. It answers on stdout.
pub async fn send_to_sidecar(line: &str) -> Result<(), String> {
    let Some(input) = INPUT.get() else {
        return Err("provider sidecar not ready".to_owned());
    };
    input.send_line(line).await
}

fn command_from_env() -> SidecarCommand {
    if let Ok(raw) = std::env::var("JARVIS_T4_COMMAND") {
        let mut parts = raw.split_whitespace();
        if let Some(program) = parts.next() {
            return SidecarCommand {
                program: program.to_owned(),
                args: parts.map(str::to_owned).collect(),
            };
        }
    }
    let server = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sidecars/t4/server");
    SidecarCommand {
        program: server.to_string_lossy().into_owned(),
        args: Vec::new(),
    }
}

fn record(event: BridgeEvent) -> Result<(), String> {
    let finished = matches!(event.kind, EventKind::AgentFinished);
    let org_id = event.org_id.clone();
    let project_id = event.project_id.clone();
    let card_id = event.card_id.clone();
    let agent_id = event.agent_id.clone();
    let worktree = worktree_path(&event.kind).map(PathBuf::from);
    let gates_file = event.gates_file.clone();
    if matches!(event.kind, EventKind::AgentResumed)
        && board_route::card_lane(&project_id, &card_id)? == Some(jarvis_board::Lane::Working)
    {
        return Ok(());
    }
    let accepted = board_route::append_assigned(envelope_from(&event))?;
    if accepted {
        if let Some(path) = worktree {
            note_gates_hint(&path, gates_file.as_deref());
            remember_session(SessionBind {
                org_id: org_id.clone(),
                project_id: project_id.clone(),
                card_id: card_id.clone(),
                agent_id: agent_id.clone(),
                worktree: path,
            });
        }
    }
    if finished && accepted {
        run_finish_gates(&org_id, &project_id, &card_id, agent_id)?;
    }
    Ok(())
}

fn worktree_path(kind: &EventKind) -> Option<&str> {
    match kind {
        EventKind::AgentStarted {
            workspace: Workspace::Worktree { path },
            ..
        } if !path.is_empty() => Some(path.as_str()),
        _ => None,
    }
}

/// `gates.file` is checked against `<worktree>/gates.json` and then dropped.
/// The runner always uses the worktree file. A hint outside that file is not
/// a result and is not executed.
fn note_gates_hint(worktree: &Path, hint: Option<&str>) {
    let Some(hint) = hint.filter(|hint| !hint.is_empty()) else {
        return;
    };
    let expected = worktree.join("gates.json");
    let Ok(expected) = std::fs::canonicalize(&expected) else {
        return;
    };
    let Ok(hinted) = std::fs::canonicalize(hint) else {
        return;
    };
    if hinted != expected {
        eprintln!(
            "t4 bridge: ignoring gates file {}; running {}",
            hinted.display(),
            expected.display()
        );
    }
}

fn remember_session(bind: SessionBind) {
    let mut binds = BINDS.lock().unwrap_or_else(|err| err.into_inner());
    binds.insert((bind.project_id.clone(), bind.card_id.clone()), bind);
}

fn session_bind(project_id: &str, card_id: &str) -> Option<SessionBind> {
    let binds = BINDS.lock().unwrap_or_else(|err| err.into_inner());
    binds
        .get(&(project_id.to_owned(), card_id.to_owned()))
        .cloned()
}

fn envelope_from(event: &BridgeEvent) -> Envelope {
    Envelope {
        id: "t4".into(),
        seq: 0,
        ts_ms: now_ms(),
        corr: Correlation {
            org_id: event.org_id.clone(),
            project_id: event.project_id.clone(),
            card_id: event.card_id.clone(),
            agent_id: event.agent_id.clone(),
            ..Default::default()
        },
        kind: event.kind.clone(),
    }
}

/// After an accepted `agent_finished`, run `gates.json` in the worktree named
/// by `session.started`. The board path is the fallback for a finish that did
/// not come through this sidecar.
fn run_finish_gates(
    org_id: &str,
    project_id: &str,
    card_id: &str,
    agent_id: Option<String>,
) -> Result<(), String> {
    let workspace = if let Some(bind) = session_bind(project_id, card_id) {
        Some(bind.worktree)
    } else {
        board_route::card_workspace(project_id, card_id)?.map(PathBuf::from)
    };
    let Some(workspace) = workspace else {
        return Ok(());
    };
    let data_dir = board_route::data_dir()?;
    let kinds =
        crate::workflow::run_gates_hook(std::path::Path::new(&workspace), &data_dir, card_id)?;
    for kind in kinds {
        let envelope = Envelope {
            id: "gate".into(),
            seq: 0,
            ts_ms: now_ms(),
            corr: Correlation {
                org_id: org_id.to_owned(),
                project_id: project_id.to_owned(),
                card_id: card_id.to_owned(),
                agent_id: agent_id.clone(),
                ..Default::default()
            },
            kind,
        };
        board_route::append_assigned(envelope)?;
    }
    Ok(())
}

/// Exit 0 of an agent PTY becomes `session.finish` only after `session.started`
/// has bound that card. Any other exit leaves the card where it is.
fn watch_agent_exits() {
    tokio::spawn(async move {
        let mut sent = HashSet::new();
        loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let ready = finished_agents(&sent);
            for (terminal_id, bind) in ready {
                let line = finish_line(&bind);
                match send_to_sidecar(&line).await {
                    Ok(()) => {
                        sent.insert(terminal_id);
                    }
                    Err(err) => eprintln!("t4 bridge: session.finish: {err}"),
                }
            }
        }
    });
}

fn finished_agents(sent: &HashSet<String>) -> Vec<(String, SessionBind)> {
    let mut ready = Vec::new();
    for snap in crate::start::pty_manager().list() {
        if snap.owner != SessionOwner::Agent || snap.running || snap.exit_code != Some(0) {
            continue;
        }
        if snap.card_id.is_empty() || sent.contains(&snap.id) {
            continue;
        }
        let Some(bind) = session_bind(&snap.project_id, &snap.card_id) else {
            continue;
        };
        ready.push((snap.id, bind));
    }
    ready
}

fn finish_line(bind: &SessionBind) -> String {
    let mut line = serde_json::json!({
        "type": "session.finish",
        "cardId": bind.card_id,
        "orgId": bind.org_id,
        "projectId": bind.project_id,
    });
    if let Some(agent_id) = &bind.agent_id {
        line["agentId"] = serde_json::Value::String(agent_id.clone());
    }
    line.to_string()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
