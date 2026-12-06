//! Spawn the provider server and append each event it causes.
//!
//! `JARVIS_T4_COMMAND` overrides the binary (tests point it at a fake provider
//! script). Otherwise the daemon runs `sidecars/t4/server` from this repo.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_agents::{run_sidecar, BridgeEvent, SidecarCommand, SidecarIn};
use jarvis_events::{Correlation, Envelope};

use crate::board_route;

static INPUT: OnceLock<SidecarIn> = OnceLock::new();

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
    let finished = matches!(event.kind, jarvis_events::EventKind::AgentFinished);
    let org_id = event.org_id.clone();
    let project_id = event.project_id.clone();
    let card_id = event.card_id.clone();
    let agent_id = event.agent_id.clone();
    let accepted = board_route::append_assigned(envelope_from(&event))?;
    if finished && accepted {
        run_finish_gates(&org_id, &project_id, &card_id, agent_id)?;
    }
    Ok(())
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

/// After an accepted `agent_finished`, run `gates.json` in that card's worktree.
fn run_finish_gates(
    org_id: &str,
    project_id: &str,
    card_id: &str,
    agent_id: Option<String>,
) -> Result<(), String> {
    let Some(workspace) = board_route::card_workspace(project_id, card_id)? else {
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

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
