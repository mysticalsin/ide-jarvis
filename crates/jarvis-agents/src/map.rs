//! Map one provider session line onto Jarvis [`EventKind`]s.
//!
//! Accepted stdout lines (JSON objects):
//!
//! | `type` | Jarvis event |
//! | --- | --- |
//! | `start`, `session.started` | `agent_started` |
//! | `approval.requested`, `request.opened` | `agent_needs_input` |
//! | `turn.completed`, `turn.complete` | `agent_finished` |
//! | `process.exited` with `code` ≠ 0 | `blocked` (`process exit <code>`) |
//!
//! `session.started` may name `gates.file` (a path to `gates.json`). That path
//! is an observation. A `passed` field on `gates` is ignored and does not
//! become `gate_result`.
//!
//! `process.exited` with code 0 records nothing. A sidecar crash uses
//! [`map_sidecar_exit`] for the same `blocked` wording on every card that
//! started and has not finished or exited.

use std::collections::{BTreeMap, BTreeSet};

use jarvis_events::{EventKind, ModelFamily, Workspace};
use serde_json::Value;

/// One provider event after it has been translated. `jarvisd` assigns `id`,
/// `seq` and `ts_ms` when it appends the envelope.
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeEvent {
    pub org_id: String,
    pub project_id: String,
    pub card_id: String,
    pub agent_id: Option<String>,
    pub kind: EventKind,
    /// Path named by `gates.file` on `session.started`. Not a verdict.
    pub gates_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Session {
    org_id: String,
    project_id: String,
    agent_id: Option<String>,
}

/// Sessions seen on this sidecar, and which of them are still in progress.
#[derive(Debug, Default)]
pub struct BridgeState {
    known: BTreeMap<String, Session>,
    affected: BTreeSet<String>,
}

/// Translate one stdout line. Unknown or malformed lines yield nothing.
pub fn map_provider_line(line: &str, state: &mut BridgeState) -> Vec<BridgeEvent> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
        return Vec::new();
    };
    let Some(kind) = value.get("type").and_then(Value::as_str) else {
        return Vec::new();
    };
    match kind {
        "start" | "session.started" => map_start(&value, state),
        "approval.requested" | "request.opened" => map_approval(&value, state),
        "session.resumed" | "approval.resolved" => map_resumed(&value, state),
        "turn.completed" | "turn.complete" => map_turn(&value, state),
        "process.exited" => map_process_exit(&value, state),
        _ => Vec::new(),
    }
}

/// The sidecar process itself ended. Code `Some(0)` is a clean stop.
/// `Some(other)` or `None` (signal) blocks every still-open card.
pub fn map_sidecar_exit(code: Option<i32>, state: &mut BridgeState) -> Vec<BridgeEvent> {
    let cards: Vec<String> = state.affected.iter().cloned().collect();
    state.affected.clear();
    if code == Some(0) {
        return Vec::new();
    }
    let reason = exit_reason(code);
    cards
        .into_iter()
        .filter_map(|card_id| {
            let session = state.known.get(&card_id)?.clone();
            Some(event(
                &card_id,
                &session,
                EventKind::Blocked {
                    reason: reason.clone(),
                },
            ))
        })
        .collect()
}

fn map_start(value: &Value, state: &mut BridgeState) -> Vec<BridgeEvent> {
    let Some(card_id) = field(value, "cardId", "card_id") else {
        return Vec::new();
    };
    let Some(session) = session_from_line(value) else {
        return Vec::new();
    };
    let card_id = card_id.to_owned();
    let kind = EventKind::AgentStarted {
        family: family(value),
        workspace: workspace(value),
        branch: field(value, "branch", "branch").unwrap_or("").to_owned(),
    };
    state.affected.insert(card_id.clone());
    state.known.insert(card_id.clone(), session.clone());
    let mut bridged = event(&card_id, &session, kind);
    bridged.gates_file = gates_file(value);
    vec![bridged]
}

/// `gates.file` is a path. Any verdict on that object is dropped.
fn gates_file(value: &Value) -> Option<String> {
    let file = value.get("gates")?.get("file")?.as_str()?.trim();
    if file.is_empty() {
        None
    } else {
        Some(file.to_owned())
    }
}

fn map_approval(value: &Value, state: &mut BridgeState) -> Vec<BridgeEvent> {
    let Some(card_id) = field(value, "cardId", "card_id") else {
        return Vec::new();
    };
    let Some(session) = resolve(state, card_id, value) else {
        return Vec::new();
    };
    let reason = field(value, "detail", "detail")
        .or_else(|| field(value, "requestType", "request_type"))
        .unwrap_or("approval request")
        .to_owned();
    vec![event(
        card_id,
        &session,
        EventKind::AgentNeedsInput { reason },
    )]
}

fn map_resumed(value: &Value, state: &mut BridgeState) -> Vec<BridgeEvent> {
    let Some(card_id) = field(value, "cardId", "card_id") else {
        return Vec::new();
    };
    let Some(session) = resolve(state, card_id, value) else {
        return Vec::new();
    };
    vec![event(card_id, &session, EventKind::AgentResumed)]
}

fn map_turn(value: &Value, state: &mut BridgeState) -> Vec<BridgeEvent> {
    let Some(card_id) = field(value, "cardId", "card_id") else {
        return Vec::new();
    };
    let Some(session) = resolve(state, card_id, value) else {
        return Vec::new();
    };
    state.affected.remove(card_id);
    vec![event(card_id, &session, EventKind::AgentFinished)]
}

fn map_process_exit(value: &Value, state: &mut BridgeState) -> Vec<BridgeEvent> {
    let Some(card_id) = field(value, "cardId", "card_id") else {
        return Vec::new();
    };
    let Some(session) = resolve(state, card_id, value) else {
        return Vec::new();
    };
    state.affected.remove(card_id);
    let code = int_field(value, "code", "exitCode").unwrap_or(1);
    if code == 0 {
        return Vec::new();
    }
    vec![event(
        card_id,
        &session,
        EventKind::Blocked {
            reason: format!("process exit {code}"),
        },
    )]
}

fn resolve(state: &BridgeState, card_id: &str, value: &Value) -> Option<Session> {
    state
        .known
        .get(card_id)
        .cloned()
        .or_else(|| session_from_line(value))
}

fn session_from_line(value: &Value) -> Option<Session> {
    Some(Session {
        org_id: field(value, "orgId", "org_id")?.to_owned(),
        project_id: field(value, "projectId", "project_id")?.to_owned(),
        agent_id: field(value, "agentId", "agent_id").map(str::to_owned),
    })
}

fn event(card_id: &str, session: &Session, kind: EventKind) -> BridgeEvent {
    BridgeEvent {
        org_id: session.org_id.clone(),
        project_id: session.project_id.clone(),
        card_id: card_id.to_owned(),
        agent_id: session.agent_id.clone(),
        kind,
        gates_file: None,
    }
}

fn exit_reason(code: Option<i32>) -> String {
    match code {
        Some(code) => format!("process exit {code}"),
        None => "process exit signal".to_owned(),
    }
}

fn field<'a>(value: &'a Value, camel: &str, snake: &str) -> Option<&'a str> {
    value
        .get(camel)
        .or_else(|| value.get(snake))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn int_field(value: &Value, camel: &str, snake: &str) -> Option<i32> {
    let raw = value.get(camel).or_else(|| value.get(snake))?;
    let number = raw
        .as_i64()
        .or_else(|| raw.as_str().and_then(|text| text.parse().ok()))?;
    i32::try_from(number).ok()
}

fn family(value: &Value) -> ModelFamily {
    match field(value, "family", "family").unwrap_or("") {
        "anthropic" => ModelFamily::Anthropic,
        "open_ai" | "openai" => ModelFamily::OpenAi,
        "google" => ModelFamily::Google,
        "open_weights" => ModelFamily::OpenWeights,
        other => ModelFamily::Other(other.to_owned()),
    }
}

fn workspace(value: &Value) -> Workspace {
    let Some(spec) = value.get("workspace").filter(|item| item.is_object()) else {
        return Workspace::Worktree {
            path: field(value, "workspacePath", "workspace_path")
                .unwrap_or("")
                .to_owned(),
        };
    };
    match field(spec, "kind", "kind").unwrap_or("worktree") {
        "container" => Workspace::Container {
            id: field(spec, "id", "id").unwrap_or("").to_owned(),
        },
        "micro_vm" | "microVm" => Workspace::MicroVm {
            id: field(spec, "id", "id").unwrap_or("").to_owned(),
        },
        "remote" => Workspace::Remote {
            host: field(spec, "host", "host").unwrap_or("").to_owned(),
        },
        _ => Workspace::Worktree {
            path: field(spec, "path", "path").unwrap_or("").to_owned(),
        },
    }
}
