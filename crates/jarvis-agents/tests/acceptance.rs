//! Acceptance tests for US-010. Each test name states its criterion.
//!
//! The daemon test covers the live process. This one checks the bridge table
//! itself: each provider line becomes the Jarvis event the contract names.

use jarvis_agents::{map_provider_line, BridgeState};
use jarvis_events::{EventKind, ModelFamily, Workspace};

const START: &str = r#"{"type":"start","cardId":"c1","orgId":"amaris","projectId":"jarvis","agentId":"claude-code","family":"anthropic","branch":"jarvis/c1-fix","workspace":{"kind":"worktree","path":"/data/worktrees/R/c1"}}"#;

/// A bridge maps T4 session events to Jarvis events: start → agent_started, approval request → agent_needs_input, turn complete → agent_finished, process exit ≠ 0 → blocked
#[test]
fn a_bridge_maps_t4_session_events_to_jarvis_events_start_approval_turn_and_nonzero_exit() {
    let mut state = BridgeState::default();
    let started = map_provider_line(START, &mut state);
    assert_eq!(
        started,
        vec![bridge(EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace: Workspace::Worktree {
                path: "/data/worktrees/R/c1".into(),
            },
            branch: "jarvis/c1-fix".into(),
        })],
        "start must map to agent_started"
    );

    let session_started = map_provider_line(
        r#"{"type":"session.started","cardId":"c1","orgId":"amaris","projectId":"jarvis","family":"anthropic","branch":"jarvis/c1-fix","workspace":{"kind":"worktree","path":"/data/worktrees/R/c1"}}"#,
        &mut BridgeState::default(),
    );
    assert!(
        matches!(
            session_started.first().map(|event| &event.kind),
            Some(EventKind::AgentStarted { .. })
        ),
        "session.started is the provider's start event"
    );

    let approval = map_provider_line(
        r#"{"type":"request.opened","cardId":"c1","requestType":"command_execution_approval","detail":"allow cargo test"}"#,
        &mut state,
    );
    assert_eq!(
        approval,
        vec![bridge(EventKind::AgentNeedsInput {
            reason: "allow cargo test".into(),
        })],
        "approval request must map to agent_needs_input"
    );
    let approval_alias = map_provider_line(
        r#"{"type":"approval.requested","cardId":"c1","detail":"allow cargo test"}"#,
        &mut state,
    );
    assert!(
        matches!(
            approval_alias.first().map(|event| &event.kind),
            Some(EventKind::AgentNeedsInput { .. })
        ),
        "approval.requested must map to agent_needs_input"
    );

    let turned = map_provider_line(
        r#"{"type":"turn.completed","cardId":"c1","state":"completed"}"#,
        &mut state,
    );
    assert_eq!(
        turned,
        vec![bridge(EventKind::AgentFinished)],
        "turn complete must map to agent_finished"
    );

    let clean = map_provider_line(
        r#"{"type":"process.exited","cardId":"c1","code":0}"#,
        &mut state,
    );
    assert!(clean.is_empty(), "process exit 0 is not blocked: {clean:?}");

    let failed = map_provider_line(
        r#"{"type":"process.exited","cardId":"c2","orgId":"amaris","projectId":"jarvis","code":3}"#,
        &mut state,
    );
    assert_eq!(
        failed,
        vec![BridgeEventExpect {
            card_id: "c2",
            kind: EventKind::Blocked {
                reason: "process exit 3".into(),
            },
        }
        .into_event()],
        "process exit ≠ 0 must map to blocked"
    );
}

struct BridgeEventExpect {
    card_id: &'static str,
    kind: EventKind,
}

impl BridgeEventExpect {
    fn into_event(self) -> jarvis_agents::BridgeEvent {
        jarvis_agents::BridgeEvent {
            org_id: "amaris".into(),
            project_id: "jarvis".into(),
            card_id: self.card_id.into(),
            agent_id: if self.card_id == "c1" {
                Some("claude-code".into())
            } else {
                None
            },
            kind: self.kind,
        }
    }
}

fn bridge(kind: EventKind) -> jarvis_agents::BridgeEvent {
    BridgeEventExpect {
        card_id: "c1",
        kind,
    }
    .into_event()
}
