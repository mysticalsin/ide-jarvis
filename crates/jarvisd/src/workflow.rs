//! Serve the factory workflow as a projection, and run the template's gate hook.
//!
//! `GET /v1/projects/{id}/cards/{card}/workflow` reads that card's events and
//! folds the shipped 12-stage template. It does not keep a node-state table.
//! After `agent_finished`, the gates node's `gates_json` hook calls
//! [`crate::gates::run`]. The runner is unchanged.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path as UrlPath, Query};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use jarvis_events::EventKind;
use jarvis_workflow::{gallery, project, software_factory_12_stage};
use serde::Deserialize;

use crate::board_route;

/// Run the template's gates hook. The hook kind and file come from the template.
pub(crate) fn run_gates_hook(
    worktree: &Path,
    data_dir: &Path,
    card_id: &str,
) -> Result<Vec<EventKind>, String> {
    let template = software_factory_12_stage();
    let node = template
        .nodes
        .iter()
        .find(|node| node.id == "gates")
        .ok_or_else(|| "template has no gates node".to_owned())?;
    let hook = node
        .hook
        .as_ref()
        .ok_or_else(|| "gates node has no hook".to_owned())?;
    if hook.kind != "gates_json" || hook.file != "gates.json" {
        return Err(format!(
            "gates hook is not gates.json: {} {}",
            hook.kind, hook.file
        ));
    }
    crate::gates::run(worktree, data_dir, card_id)
}

pub(crate) fn router() -> Router {
    Router::new()
        .route(
            "/v1/projects/{project_id}/cards/{card_id}/workflow",
            get(get_workflow),
        )
        .route("/v1/factory/templates", get(get_templates))
}

async fn get_templates() -> Response {
    let body = match gallery() {
        Ok(body) => body,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let bytes = match serde_json::to_vec(&body) {
        Ok(bytes) => bytes,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|_| Response::new(axum::body::Body::empty()))
}

#[derive(Deserialize)]
struct NowQuery {
    now: Option<i64>,
}

async fn get_workflow(
    UrlPath((project_id, card_id)): UrlPath<(String, String)>,
    Query(query): Query<NowQuery>,
) -> Response {
    let events = match board_route::card_events(&card_id) {
        Ok(events) => events
            .into_iter()
            .filter(|event| event.corr.project_id == project_id)
            .collect::<Vec<_>>(),
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let now_ms = query.now.unwrap_or_else(now_ms);
    let body = project(&software_factory_12_stage(), &events, now_ms);
    let bytes = match serde_json::to_vec(&body) {
        Ok(bytes) => bytes,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|_| Response::new(axum::body::Body::empty()))
}

fn error(status: StatusCode, message: String) -> Response {
    let body = serde_json::json!({"error": message});
    (status, axum::Json(body)).into_response()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};
    use jarvis_workflow::{project, NodeState};
    use std::fs;
    use std::process::Command;

    /// The gates.json hook runs the existing runner, and those events light the gates node.
    #[test]
    fn gates_json_hook_runs_the_existing_runner_and_gate_result_events_light_the_gates_node() {
        let sidecar = include_str!("sidecar.rs");
        assert!(
            sidecar.contains("workflow::run_gates_hook"),
            "agent_finished must run gates through the template hook"
        );
        assert!(
            !sidecar.contains("gates::run"),
            "the finish path must not call the runner except through the hook"
        );
        assert_eq!(
            jarvis_workflow::NO_GATES_CONFIGURED,
            jarvis_board::NO_GATES_CONFIGURED
        );

        let root = std::env::temp_dir().join(format!("jarvis-hook-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let work = root.join("repo");
        fs::create_dir_all(&work).unwrap();
        let init = Command::new("git")
            .arg("init")
            .current_dir(&work)
            .output()
            .expect("git init");
        assert!(init.status.success(), "git init: {init:?}");
        let gates = serde_json::json!({
            "commands": [{ "id": "speak", "argv": ["echo", "hook-ok"] }]
        });
        fs::write(work.join("gates.json"), gates.to_string()).unwrap();
        let data = root.join("data");
        fs::create_dir_all(&data).unwrap();
        let kinds = run_gates_hook(&work, &data, "ticket").expect("hook");
        let speak = kinds.iter().find_map(|kind| match kind {
            EventKind::GateResult {
                gate,
                passed,
                evidence,
                ..
            } if gate == "speak" => Some((*passed, evidence.clone())),
            _ => None,
        });
        let (passed, evidence) = speak.expect("one gate_result");
        assert!(passed, "exit 0");
        let text = fs::read_to_string(&evidence).expect("evidence file");
        assert!(text.contains("exit: 0"), "{text}");
        assert!(text.contains("hook-ok"), "{text}");

        let mut events = vec![
            event(
                1,
                EventKind::IdeaCaptured {
                    title: "Ticket".into(),
                },
            ),
            event(
                2,
                EventKind::SpecApproved {
                    spec_ref: "openspec/changes/ticket/proposal.md".into(),
                    size: TaskSize::S,
                    touched_paths: vec![],
                },
            ),
            event(3, EventKind::TaskReady),
            event(
                4,
                EventKind::AgentStarted {
                    family: ModelFamily::Anthropic,
                    workspace: Workspace::Worktree {
                        path: work.display().to_string(),
                    },
                    branch: "jarvis/ticket".into(),
                },
            ),
            event(5, EventKind::AgentFinished),
        ];
        for kind in kinds {
            let seq = events.len() as u64 + 1;
            events.push(event(seq, kind));
        }
        let seq = events.len() as u64 + 1;
        events.push(event(
            seq,
            EventKind::ReviewVerdict {
                family: ModelFamily::OpenAi,
                passed: true,
                head_sha: "abc".into(),
            },
        ));
        let view = project(&software_factory_12_stage(), &events, seq as i64);
        let gates = view
            .nodes
            .iter()
            .find(|node| node.id == "gates")
            .expect("gates");
        assert_eq!(gates.state, NodeState::Passed);
        assert_eq!(gates.tokens, None);
        let _ = fs::remove_dir_all(&root);
    }

    fn event(seq: u64, kind: EventKind) -> Envelope {
        Envelope {
            id: format!("e{seq}"),
            seq,
            ts_ms: seq as i64,
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: "jarvis".into(),
                card_id: "ticket".into(),
                ..Default::default()
            },
            kind,
        }
    }
}
