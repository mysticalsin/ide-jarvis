//! Spawn the provider server and append each event it causes.
//!
//! `JARVIS_T4_COMMAND` overrides the binary (tests point it at a fake provider
//! script). Otherwise the daemon runs `sidecars/t4/server` from this repo.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_agents::{run_sidecar, BridgeEvent, SidecarCommand};
use jarvis_events::{Correlation, Envelope};

use crate::board_route;

pub fn spawn_t4(data_dir: PathBuf) {
    let command = command_from_env();
    tokio::spawn(async move {
        run_sidecar(command, &data_dir, |event| {
            if let Err(err) = record(event) {
                eprintln!("t4 bridge: {err}");
            }
        })
        .await;
    });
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
    let envelope = Envelope {
        id: "t4".into(),
        seq: 0,
        ts_ms: now_ms(),
        corr: Correlation {
            org_id: event.org_id,
            project_id: event.project_id,
            card_id: event.card_id,
            agent_id: event.agent_id,
            ..Default::default()
        },
        kind: event.kind,
    };
    board_route::append_assigned(envelope)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
