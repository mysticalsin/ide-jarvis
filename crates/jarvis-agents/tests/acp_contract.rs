//! Contract tests for the PRD risk "agent CLIs change their permission and event formats".
//!
//! Each test names the pinned CLI version and the permission or event shape it locks.
//! A format the schema or the CLI pin does not describe is rejected.

use jarvis_agents::{
    acp_permission_response_parses, acp_permission_tool_has_meta_key, permission_response,
    pinned_acp_protocol_version, pinned_acp_schema, translate_line, CardScope, CliContract,
    ContractError, PermissionDecision, RequestKind,
};
use jarvis_events::{EventKind, ModelFamily, Workspace};

fn scope() -> CardScope {
    CardScope {
        org_id: "amaris".into(),
        project_id: "jarvis".into(),
        card_id: "c1".into(),
        agent_id: "devon".into(),
        branch: "jarvis/c1".into(),
        workspace_root: "/workspace/card".into(),
    }
}

fn translate(contract: CliContract, line: &str) -> jarvis_agents::TranslatedLine {
    translate_line(contract, line, &scope()).unwrap_or_else(|err| panic!("{err}"))
}

fn reason(line: &jarvis_agents::TranslatedLine) -> &str {
    match &line.events[0].kind {
        EventKind::AgentNeedsInput { reason } => reason,
        other => panic!("expected agent_needs_input, got {other:?}"),
    }
}

fn assert_lane_only(kind: &EventKind) {
    match kind {
        EventKind::AgentStarted { .. }
        | EventKind::AgentNeedsInput { .. }
        | EventKind::AgentFinished
        | EventKind::Blocked { .. } => {}
        EventKind::ReviewVerdict { .. } | EventKind::Merged { .. } => {
            panic!("adapter forged a review or merge event: {kind:?}")
        }
        other => panic!("adapter emitted an unexpected event: {other:?}"),
    }
}

const ACP_COMMAND: &str = r#"{"jsonrpc":"2.0","id":5,"method":"session/request_permission","params":{"sessionId":"sess_1","toolCall":{"toolCallId":"call_1","title":"Run cargo test","kind":"execute","status":"pending","rawInput":{"command":"cargo test"}},"options":[{"optionId":"allow-once","name":"Allow once","kind":"allow_once"},{"optionId":"allow-always","name":"Allow always","kind":"allow_always"},{"optionId":"reject-once","name":"Reject","kind":"reject_once"}]}}"#;

const ACP_OUTSIDE: &str = r#"{"jsonrpc":"2.0","id":6,"method":"session/request_permission","params":{"sessionId":"sess_1","toolCall":{"toolCallId":"call_w","title":"Write /etc/passwd","kind":"edit","locations":[{"path":"/etc/passwd"}],"rawInput":{"file_path":"/etc/passwd"}},"options":[{"optionId":"allow-once","name":"Allow once","kind":"allow_once"},{"optionId":"reject-once","name":"Reject","kind":"reject_once"}]}}"#;

const ACP_INSIDE: &str = r#"{"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{"sessionId":"sess_1","toolCall":{"toolCallId":"call_i","title":"Edit main.rs","kind":"edit","locations":[{"path":"/workspace/card/src/main.rs"}]},"options":[{"optionId":"allow-once","name":"Allow once","kind":"allow_once"},{"optionId":"reject-once","name":"Reject","kind":"reject_once"}]}}"#;

const ACP_FETCH: &str = r#"{"jsonrpc":"2.0","id":8,"method":"session/request_permission","params":{"sessionId":"sess_1","toolCall":{"toolCallId":"call_n","title":"Fetch example","kind":"fetch","rawInput":{"url":"https://example.com/data"}},"options":[{"optionId":"allow-once","name":"Allow once","kind":"allow_once"},{"optionId":"reject-once","name":"Reject","kind":"reject_once"}]}}"#;

const ACP_SECRET: &str = r#"{"jsonrpc":"2.0","id":9,"method":"session/request_permission","params":{"sessionId":"sess_1","toolCall":{"toolCallId":"call_s","title":"Read .env","name":"Read","kind":"read","locations":[{"path":"/workspace/card/.env"}]},"options":[{"optionId":"allow-once","name":"Allow once","kind":"allow_once"},{"optionId":"reject-once","name":"Reject","kind":"reject_once"}]}}"#;

/// Prefer ACP: schema 1.22.0 is protocol version 1, the latest stable pin.
#[test]
fn acp_schema_1_22_0_pins_protocol_version_1() {
    assert_eq!(pinned_acp_schema(), "1.22.0");
    assert_eq!(pinned_acp_protocol_version(), 1);
}

/// ACP session/request_permission for a command maps to agent_needs_input kind command.
#[test]
fn acp_schema_1_22_0_command_permission_maps_to_agent_needs_input_kind_command() {
    let line = translate(CliContract::AcpSchema1_22_0, ACP_COMMAND);
    assert_eq!(
        line.acp_method.as_deref(),
        Some("session/request_permission")
    );
    let permission = line.permission.as_ref().unwrap();
    assert_eq!(permission.kind, Some(RequestKind::Command));
    assert_eq!(permission.text, "cargo test");
    assert_eq!(permission.request_id, "5");
    assert_eq!(reason(&line), "permission:command: cargo test");
}

/// An edit whose path is outside the workspace is kind file_write_outside_workspace.
#[test]
fn acp_schema_1_22_0_edit_outside_workspace_maps_to_kind_file_write_outside_workspace() {
    let line = translate(CliContract::AcpSchema1_22_0, ACP_OUTSIDE);
    assert_eq!(
        line.permission.unwrap().kind,
        Some(RequestKind::FileWriteOutsideWorkspace)
    );
    assert_eq!(
        reason(&translate(CliContract::AcpSchema1_22_0, ACP_OUTSIDE)),
        "permission:file_write_outside_workspace: /etc/passwd"
    );
}

/// An edit inside the workspace is not typed as a write outside the workspace.
#[test]
fn acp_schema_1_22_0_edit_inside_workspace_is_not_kind_file_write_outside_workspace() {
    let line = translate(CliContract::AcpSchema1_22_0, ACP_INSIDE);
    assert_eq!(line.permission.as_ref().unwrap().kind, None);
    let text = reason(&line);
    assert!(!text.contains("file_write_outside_workspace"));
    assert!(text.contains("/workspace/card/src/main.rs"));
}

/// ACP tool kind fetch maps to kind network.
#[test]
fn acp_schema_1_22_0_fetch_maps_to_kind_network() {
    let line = translate(CliContract::AcpSchema1_22_0, ACP_FETCH);
    assert_eq!(line.permission.unwrap().kind, Some(RequestKind::Network));
    assert_eq!(
        reason(&translate(CliContract::AcpSchema1_22_0, ACP_FETCH)),
        "permission:network: https://example.com/data"
    );
}

/// A read of .env maps to kind secret and the reason does not copy file contents.
#[test]
fn acp_schema_1_22_0_secret_read_maps_to_kind_secret() {
    let line = translate(CliContract::AcpSchema1_22_0, ACP_SECRET);
    assert_eq!(line.permission.unwrap().kind, Some(RequestKind::Secret));
    assert_eq!(
        reason(&translate(CliContract::AcpSchema1_22_0, ACP_SECRET)),
        "permission:secret: /workspace/card/.env"
    );
}

/// session/update tool_call and agent_message_chunk parse and do not ask for input.
#[test]
fn acp_schema_1_22_0_session_update_tool_call_and_agent_message_chunk_parse_and_do_not_emit_needs_input(
) {
    let tool = translate(
        CliContract::AcpSchema1_22_0,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sess_1","update":{"sessionUpdate":"tool_call","toolCallId":"call_1","title":"Run cargo test","kind":"execute","status":"pending"}}}"#,
    );
    assert!(tool.events.is_empty());
    assert_eq!(tool.session_update.as_deref(), Some("tool_call"));
    assert!(tool.permission.is_none());

    let message = translate(
        CliContract::AcpSchema1_22_0,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sess_1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hello"}}}}"#,
    );
    assert!(message.events.is_empty());
    assert_eq!(
        message.session_update.as_deref(),
        Some("agent_message_chunk")
    );
}

/// A session/prompt result stopReason end_turn maps to agent_finished.
#[test]
fn acp_schema_1_22_0_prompt_stop_reason_end_turn_maps_to_agent_finished() {
    let line = translate(
        CliContract::AcpSchema1_22_0,
        r#"{"jsonrpc":"2.0","id":2,"result":{"stopReason":"end_turn"}}"#,
    );
    assert_eq!(line.events[0].kind, EventKind::AgentFinished);
    assert!(line.permission.is_none());
}

/// ACP protocol v2 permission (subject, no toolCall) is rejected by schema 1.22.0.
#[test]
fn acp_schema_1_22_0_v2_subject_permission_without_tool_call_is_rejected() {
    let err = translate_line(
        CliContract::AcpSchema1_22_0,
        r#"{"jsonrpc":"2.0","id":5,"method":"session/request_permission","params":{"sessionId":"sess_1","title":"Run tests?","subject":{"type":"command","command":"cargo test","cwd":"/workspace/card"},"options":[{"optionId":"allow-once","name":"Allow once","kind":"allow_once"}]}}"#,
        &scope(),
    )
    .unwrap_err();
    assert!(matches!(err, ContractError::InvalidAcp { .. }), "{err}");
}

/// An unknown sessionUpdate tag is rejected rather than skipped.
#[test]
fn acp_schema_1_22_0_unknown_session_update_tag_is_rejected() {
    let err = translate_line(
        CliContract::AcpSchema1_22_0,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sess_1","update":{"sessionUpdate":"widget_dance"}}}"#,
        &scope(),
    )
    .unwrap_err();
    assert!(matches!(err, ContractError::InvalidAcp { .. }), "{err}");
}

/// A permission with no kind, command, path, or title is rejected rather than guessed.
#[test]
fn acp_schema_1_22_0_permission_without_tool_detail_is_rejected() {
    let err = translate_line(
        CliContract::AcpSchema1_22_0,
        r#"{"jsonrpc":"2.0","id":1,"method":"session/request_permission","params":{"sessionId":"sess_1","toolCall":{"toolCallId":"call_x"},"options":[{"optionId":"allow-once","name":"Allow once","kind":"allow_once"}]}}"#,
        &scope(),
    )
    .unwrap_err();
    assert!(
        matches!(err, ContractError::UnclassifiedPermission { .. }),
        "{err}"
    );
}

/// The selected ACP option id round-trips through RequestPermissionResponse.
#[test]
fn acp_schema_1_22_0_permission_answer_selects_an_offered_option_and_parses() {
    let line = translate(CliContract::AcpSchema1_22_0, ACP_COMMAND);
    let request = line.permission.as_ref().unwrap();
    let allow = permission_response(
        CliContract::AcpSchema1_22_0,
        request,
        PermissionDecision::AllowOnce,
    )
    .unwrap();
    assert_eq!(allow["outcome"]["optionId"], "allow-once");
    acp_permission_response_parses(&allow).unwrap();

    let cancel = permission_response(
        CliContract::AcpSchema1_22_0,
        request,
        PermissionDecision::Cancel,
    )
    .unwrap();
    assert_eq!(cancel["outcome"]["outcome"], "cancelled");
    acp_permission_response_parses(&cancel).unwrap();

    let missing = permission_response(
        CliContract::AcpSchema1_22_0,
        translate(CliContract::AcpSchema1_22_0, ACP_OUTSIDE)
            .permission
            .as_ref()
            .unwrap(),
        PermissionDecision::AllowAlways,
    )
    .unwrap_err();
    assert!(matches!(missing, ContractError::NoMatchingOption { .. }));
}

const CLAUDE_BASH: &str = r#"{"type":"control_request","request_id":"req_1","request":{"subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"toolu_1","description":"Run the tests","input":{"command":"cargo test"},"permission_suggestions":[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"cargo test"}]}]}}"#;

/// Claude Code 2.1.220 can_use_tool Bash maps to kind command through ACP.
#[test]
fn claude_code_2_1_220_can_use_tool_bash_maps_to_kind_command() {
    let line = translate(CliContract::ClaudeCode2_1_220, CLAUDE_BASH);
    assert_eq!(
        line.acp_method.as_deref(),
        Some("session/request_permission")
    );
    assert_eq!(
        line.permission.as_ref().unwrap().kind,
        Some(RequestKind::Command)
    );
    assert_eq!(reason(&line), "permission:command: cargo test");
}

/// Claude Code Write outside the workspace maps to kind file_write_outside_workspace.
#[test]
fn claude_code_2_1_220_write_outside_workspace_maps_to_kind_file_write_outside_workspace() {
    let line = translate(
        CliContract::ClaudeCode2_1_220,
        r#"{"type":"control_request","request_id":"req_w","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"/etc/passwd","content":"x"},"description":"Write passwd"}}"#,
    );
    assert_eq!(
        line.permission.unwrap().kind,
        Some(RequestKind::FileWriteOutsideWorkspace)
    );
}

/// Claude Code WebFetch maps to kind network.
#[test]
fn claude_code_2_1_220_webfetch_maps_to_kind_network() {
    let line = translate(
        CliContract::ClaudeCode2_1_220,
        r#"{"type":"control_request","request_id":"req_n","request":{"subtype":"can_use_tool","tool_name":"WebFetch","input":{"url":"https://example.com/data"},"description":"Fetch example"}}"#,
    );
    assert_eq!(line.permission.unwrap().kind, Some(RequestKind::Network));
    assert_eq!(
        reason(&translate(
            CliContract::ClaudeCode2_1_220,
            r#"{"type":"control_request","request_id":"req_n","request":{"subtype":"can_use_tool","tool_name":"WebFetch","input":{"url":"https://example.com/data"},"description":"Fetch example"}}"#,
        )),
        "permission:network: https://example.com/data"
    );
}

/// Claude Code Read of .env maps to kind secret.
#[test]
fn claude_code_2_1_220_secret_read_maps_to_kind_secret() {
    let line = translate(
        CliContract::ClaudeCode2_1_220,
        r#"{"type":"control_request","request_id":"req_s","request":{"subtype":"can_use_tool","tool_name":"Read","input":{"file_path":"/workspace/card/.env"},"description":"Read env"}}"#,
    );
    assert_eq!(line.permission.unwrap().kind, Some(RequestKind::Secret));
}

/// system/init maps to agent_started and a successful result maps to agent_finished.
#[test]
fn claude_code_2_1_220_system_init_maps_to_agent_started_and_result_maps_to_agent_finished() {
    let started = translate(
        CliContract::ClaudeCode2_1_220,
        r#"{"type":"system","subtype":"init","session_id":"sess_c","model":"claude-sonnet"}"#,
    );
    assert_eq!(
        started.events[0].kind,
        EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace: Workspace::Worktree {
                path: "/workspace/card".into(),
            },
            branch: "jarvis/c1".into(),
        }
    );
    let finished = translate(
        CliContract::ClaudeCode2_1_220,
        r#"{"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"sess_c"}"#,
    );
    assert_eq!(finished.events[0].kind, EventKind::AgentFinished);
}

/// A can_use_tool request that drops tool_name is rejected.
#[test]
fn claude_code_2_1_220_can_use_tool_missing_tool_name_is_rejected() {
    let err = translate_line(
        CliContract::ClaudeCode2_1_220,
        r#"{"type":"control_request","request_id":"req_x","request":{"subtype":"can_use_tool","input":{"command":"ls"}}}"#,
        &scope(),
    )
    .unwrap_err();
    assert!(matches!(err, ContractError::Unrecognized { .. }), "{err}");
}

/// Allow and deny control_response lines echo the request id.
#[test]
fn claude_code_2_1_220_allow_and_deny_control_responses_match_the_request_id() {
    let request = translate(CliContract::ClaudeCode2_1_220, CLAUDE_BASH)
        .permission
        .unwrap();
    let allow = permission_response(
        CliContract::ClaudeCode2_1_220,
        &request,
        PermissionDecision::AllowOnce,
    )
    .unwrap();
    assert_eq!(allow["type"], "control_response");
    assert_eq!(allow["response"]["request_id"], "req_1");
    assert_eq!(allow["response"]["response"]["behavior"], "allow");
    assert_eq!(
        allow["response"]["response"]["updatedInput"]["command"],
        "cargo test"
    );

    let always = permission_response(
        CliContract::ClaudeCode2_1_220,
        &request,
        PermissionDecision::AllowAlways,
    )
    .unwrap();
    assert!(always["response"]["response"]["updatedPermissions"].is_array());

    let deny = permission_response(
        CliContract::ClaudeCode2_1_220,
        &request,
        PermissionDecision::DenyOnce,
    )
    .unwrap();
    assert_eq!(deny["response"]["response"]["behavior"], "deny");
    assert_eq!(deny["response"]["request_id"], "req_1");
}

/// Assistant text normalizes to an ACP agent_message_chunk and does not ask for input.
#[test]
fn claude_code_2_1_220_assistant_text_normalizes_to_acp_agent_message_chunk() {
    let line = translate(
        CliContract::ClaudeCode2_1_220,
        r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"hello"}]}}"#,
    );
    assert!(line.events.is_empty());
    assert_eq!(line.session_update.as_deref(), Some("agent_message_chunk"));
    assert!(line.permission.is_none());
}

/// Codex app-server v2 command approval maps to kind command.
#[test]
fn codex_app_server_v2_command_approval_maps_to_kind_command() {
    let line = translate(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","id":7,"method":"item/commandExecution/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_1","command":"cargo test","cwd":"/workspace/card","reason":"run tests"}}"#,
    );
    assert_eq!(
        line.acp_method.as_deref(),
        Some("session/request_permission")
    );
    assert_eq!(
        line.permission.as_ref().unwrap().kind,
        Some(RequestKind::Command)
    );
    assert_eq!(reason(&line), "permission:command: cargo test");
    assert_eq!(
        line.events[0].kind,
        EventKind::AgentNeedsInput {
            reason: "permission:command: cargo test".into(),
        }
    );
}

/// A network-only Codex approval maps to kind network.
#[test]
fn codex_app_server_v2_network_only_approval_maps_to_kind_network() {
    let line = translate(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","id":8,"method":"item/commandExecution/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_net","networkApprovalContext":{"host":"example.com","protocol":"https"}}}"#,
    );
    assert_eq!(line.permission.unwrap().kind, Some(RequestKind::Network));
    assert_eq!(
        reason(&translate(
            CliContract::CodexAppServerV2,
            r#"{"jsonrpc":"2.0","id":8,"method":"item/commandExecution/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_net","networkApprovalContext":{"host":"example.com","protocol":"https"}}}"#,
        )),
        "permission:network: example.com"
    );
}

/// A file-change grant outside the workspace maps to kind file_write_outside_workspace.
#[test]
fn codex_app_server_v2_file_change_outside_workspace_maps_to_kind_file_write_outside_workspace() {
    let line = translate(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","id":9,"method":"item/fileChange/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_f","reason":"edit hosts","grantRoot":"/etc"}}"#,
    );
    assert_eq!(
        line.permission.unwrap().kind,
        Some(RequestKind::FileWriteOutsideWorkspace)
    );
}

/// item/permissions/requestApproval write paths outside the workspace use that kind.
#[test]
fn codex_app_server_v2_permissions_write_outside_workspace_maps_to_kind_file_write_outside_workspace(
) {
    let line = translate(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","id":10,"method":"item/permissions/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_p","reason":"write outside","permissions":{"fileSystem":{"write":["/etc/passwd"]}}}}"#,
    );
    assert_eq!(
        line.permission.unwrap().kind,
        Some(RequestKind::FileWriteOutsideWorkspace)
    );
    assert_eq!(
        reason(&translate(
            CliContract::CodexAppServerV2,
            r#"{"jsonrpc":"2.0","id":10,"method":"item/permissions/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_p","reason":"write outside","permissions":{"fileSystem":{"write":["/etc/passwd"]}}}}"#,
        )),
        "permission:file_write_outside_workspace: /etc/passwd"
    );
}

/// turn/started, item/started, and turn/completed map to start, a tool event, and finished.
#[test]
fn codex_app_server_v2_turn_started_item_started_and_turn_completed_map_to_start_tool_event_and_finished(
) {
    let started = translate(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","method":"turn/started","params":{"threadId":"thr_1","turn":{"id":"turn_1","items":[],"status":"inProgress"}}}"#,
    );
    assert_eq!(
        started.events[0].kind,
        EventKind::AgentStarted {
            family: ModelFamily::OpenAi,
            workspace: Workspace::Worktree {
                path: "/workspace/card".into(),
            },
            branch: "jarvis/c1".into(),
        }
    );
    let item = translate(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","method":"item/started","params":{"threadId":"thr_1","turnId":"turn_1","item":{"type":"commandExecution","id":"call_1","command":"cargo test","cwd":"/workspace/card","status":"inProgress"}}}"#,
    );
    assert!(item.events.is_empty());
    assert_eq!(item.acp_method.as_deref(), Some("session/update"));
    assert_eq!(item.session_update.as_deref(), Some("tool_call"));
    let finished = translate(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"thr_1","turn":{"id":"turn_1","items":[],"status":"completed"}}}"#,
    );
    assert_eq!(finished.events[0].kind, EventKind::AgentFinished);
}

/// A command approval with neither a command nor a network request is rejected.
#[test]
fn codex_app_server_v2_approval_missing_command_and_network_is_rejected() {
    let err = translate_line(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","id":11,"method":"item/commandExecution/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_z"}}"#,
        &scope(),
    )
    .unwrap_err();
    assert!(
        matches!(err, ContractError::UnclassifiedPermission { .. }),
        "{err}"
    );
}

/// A Codex command that reads .env is kind secret, and the reason is the command text.
#[test]
fn codex_app_server_v2_secret_command_maps_to_kind_secret() {
    let line = translate(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","id":12,"method":"item/commandExecution/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_sec","command":"cat /workspace/card/.env","cwd":"/workspace/card"}}"#,
    );
    assert_eq!(line.permission.unwrap().kind, Some(RequestKind::Secret));
    assert_eq!(
        reason(&translate(
            CliContract::CodexAppServerV2,
            r#"{"jsonrpc":"2.0","id":12,"method":"item/commandExecution/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_sec","command":"cat /workspace/card/.env","cwd":"/workspace/card"}}"#,
        )),
        "permission:secret: cat /workspace/card/.env"
    );
}

/// Codex answers are accept, acceptForSession, decline, and cancel.
#[test]
fn codex_app_server_v2_accept_decline_and_cancel_decisions() {
    let request = translate(
        CliContract::CodexAppServerV2,
        r#"{"jsonrpc":"2.0","id":7,"method":"item/commandExecution/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"call_1","command":"cargo test","cwd":"/workspace/card"}}"#,
    )
    .permission
    .unwrap();
    let accept = permission_response(
        CliContract::CodexAppServerV2,
        &request,
        PermissionDecision::AllowOnce,
    )
    .unwrap();
    assert_eq!(accept["decision"], "accept");
    let session = permission_response(
        CliContract::CodexAppServerV2,
        &request,
        PermissionDecision::AllowAlways,
    )
    .unwrap();
    assert_eq!(session["decision"], "acceptForSession");
    let decline = permission_response(
        CliContract::CodexAppServerV2,
        &request,
        PermissionDecision::DenyOnce,
    )
    .unwrap();
    assert_eq!(decline["decision"], "decline");
    let cancel = permission_response(
        CliContract::CodexAppServerV2,
        &request,
        PermissionDecision::Cancel,
    )
    .unwrap();
    assert_eq!(cancel["decision"], "cancel");
}

const GEMINI_PERMISSION: &str = r#"{"jsonrpc":"2.0","id":5,"method":"session/request_permission","params":{"sessionId":"sess_gemini","options":[{"optionId":"proceed_always","name":"Allow for this session","kind":"allow_always"},{"optionId":"proceed_once","name":"Allow","kind":"allow_once"},{"optionId":"cancel","name":"Reject","kind":"reject_once"}],"toolCall":{"toolCallId":"call_1","status":"pending","title":"Run cargo test","kind":"execute","rawInput":{"command":"cargo test"},"_meta":{"gemini-cli":{"mcp":{"server_name":"shell","tool_name":"run_command"}}}}}}"#;

/// Gemini CLI ACP options use ToolConfirmationOutcome ids and map a command to kind command.
#[test]
fn gemini_cli_acp_permission_options_proceed_once_and_cancel_map_to_kind_command() {
    let line = translate(CliContract::GeminiCliAcp1_22_0, GEMINI_PERMISSION);
    assert_eq!(
        line.permission.as_ref().unwrap().kind,
        Some(RequestKind::Command)
    );
    let request = line.permission.as_ref().unwrap();
    let allow = permission_response(
        CliContract::GeminiCliAcp1_22_0,
        request,
        PermissionDecision::AllowOnce,
    )
    .unwrap();
    assert_eq!(allow["outcome"]["optionId"], "proceed_once");
    let deny = permission_response(
        CliContract::GeminiCliAcp1_22_0,
        request,
        PermissionDecision::DenyOnce,
    )
    .unwrap();
    assert_eq!(deny["outcome"]["optionId"], "cancel");
    acp_permission_response_parses(&allow).unwrap();
}

/// Gemini toolCall._meta.gemini-cli survives schema 1.22.0 deserialization.
#[test]
fn gemini_cli_acp_mcp_meta_is_preserved_on_the_schema_1_22_0_tool_call() {
    let line = translate(CliContract::GeminiCliAcp1_22_0, GEMINI_PERMISSION);
    let kept = acp_permission_tool_has_meta_key(&line.permission.unwrap().acp_params, "gemini-cli")
        .unwrap();
    assert!(kept);
}

/// Gemini session/update tool_call parses as an ACP event and does not ask for input.
#[test]
fn gemini_cli_acp_session_update_tool_call_parses() {
    let line = translate(
        CliContract::GeminiCliAcp1_22_0,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"sess_gemini","update":{"sessionUpdate":"tool_call","toolCallId":"call_1","status":"pending","title":"Run cargo test","kind":"execute"}}}"#,
    );
    assert!(line.events.is_empty());
    assert_eq!(line.session_update.as_deref(), Some("tool_call"));
}

/// Gemini CLI edit outside the workspace is kind file_write_outside_workspace.
#[test]
fn gemini_cli_acp_edit_outside_workspace_maps_to_kind_file_write_outside_workspace() {
    let line = translate(
        CliContract::GeminiCliAcp1_22_0,
        r#"{"jsonrpc":"2.0","id":6,"method":"session/request_permission","params":{"sessionId":"sess_gemini","options":[{"optionId":"proceed_always","name":"Allow for this session","kind":"allow_always"},{"optionId":"proceed_once","name":"Allow","kind":"allow_once"},{"optionId":"cancel","name":"Reject","kind":"reject_once"}],"toolCall":{"toolCallId":"call_w","status":"pending","title":"Write /etc/passwd","kind":"edit","locations":[{"path":"/etc/passwd"}]}}}"#,
    );
    assert_eq!(
        line.permission.unwrap().kind,
        Some(RequestKind::FileWriteOutsideWorkspace)
    );
    assert_eq!(
        reason(&translate(
            CliContract::GeminiCliAcp1_22_0,
            r#"{"jsonrpc":"2.0","id":6,"method":"session/request_permission","params":{"sessionId":"sess_gemini","options":[{"optionId":"proceed_always","name":"Allow for this session","kind":"allow_always"},{"optionId":"proceed_once","name":"Allow","kind":"allow_once"},{"optionId":"cancel","name":"Reject","kind":"reject_once"}],"toolCall":{"toolCallId":"call_w","status":"pending","title":"Write /etc/passwd","kind":"edit","locations":[{"path":"/etc/passwd"}]}}}"#,
        )),
        "permission:file_write_outside_workspace: /etc/passwd"
    );
}

/// Gemini CLI tool kind fetch maps to kind network.
#[test]
fn gemini_cli_acp_fetch_maps_to_kind_network() {
    let line = translate(
        CliContract::GeminiCliAcp1_22_0,
        r#"{"jsonrpc":"2.0","id":8,"method":"session/request_permission","params":{"sessionId":"sess_gemini","options":[{"optionId":"proceed_once","name":"Allow","kind":"allow_once"},{"optionId":"cancel","name":"Reject","kind":"reject_once"}],"toolCall":{"toolCallId":"call_n","status":"pending","title":"Fetch example","kind":"fetch","rawInput":{"url":"https://example.com/data"}}}}"#,
    );
    assert_eq!(line.permission.unwrap().kind, Some(RequestKind::Network));
    assert_eq!(
        reason(&translate(
            CliContract::GeminiCliAcp1_22_0,
            r#"{"jsonrpc":"2.0","id":8,"method":"session/request_permission","params":{"sessionId":"sess_gemini","options":[{"optionId":"proceed_once","name":"Allow","kind":"allow_once"},{"optionId":"cancel","name":"Reject","kind":"reject_once"}],"toolCall":{"toolCallId":"call_n","status":"pending","title":"Fetch example","kind":"fetch","rawInput":{"url":"https://example.com/data"}}}}"#,
        )),
        "permission:network: https://example.com/data"
    );
}

/// Gemini CLI read of .env maps to kind secret.
#[test]
fn gemini_cli_acp_secret_read_maps_to_kind_secret() {
    let line = translate(
        CliContract::GeminiCliAcp1_22_0,
        r#"{"jsonrpc":"2.0","id":9,"method":"session/request_permission","params":{"sessionId":"sess_gemini","options":[{"optionId":"proceed_once","name":"Allow","kind":"allow_once"},{"optionId":"cancel","name":"Reject","kind":"reject_once"}],"toolCall":{"toolCallId":"call_s","status":"pending","title":"Read .env","name":"Read","kind":"read","locations":[{"path":"/workspace/card/.env"}]}}}"#,
    );
    assert_eq!(line.permission.unwrap().kind, Some(RequestKind::Secret));
    assert_eq!(
        reason(&translate(
            CliContract::GeminiCliAcp1_22_0,
            r#"{"jsonrpc":"2.0","id":9,"method":"session/request_permission","params":{"sessionId":"sess_gemini","options":[{"optionId":"proceed_once","name":"Allow","kind":"allow_once"},{"optionId":"cancel","name":"Reject","kind":"reject_once"}],"toolCall":{"toolCallId":"call_s","status":"pending","title":"Read .env","name":"Read","kind":"read","locations":[{"path":"/workspace/card/.env"}]}}}"#,
        )),
        "permission:secret: /workspace/card/.env"
    );
}

/// An option id outside ToolConfirmationOutcome is rejected for the Gemini pin.
#[test]
fn gemini_cli_acp_unknown_option_id_is_rejected() {
    let err = translate_line(
        CliContract::GeminiCliAcp1_22_0,
        r#"{"jsonrpc":"2.0","id":5,"method":"session/request_permission","params":{"sessionId":"sess_gemini","options":[{"optionId":"allow-once","name":"Allow","kind":"allow_once"}],"toolCall":{"toolCallId":"call_1","title":"Run cargo test","kind":"execute","rawInput":{"command":"cargo test"}}}}"#,
        &scope(),
    )
    .unwrap_err();
    assert!(matches!(err, ContractError::Unrecognized { .. }), "{err}");
}

/// Translated lines only produce lane events. They never forge a review or a merge.
#[test]
fn adapter_maps_do_not_emit_review_verdict_or_merged() {
    let samples = [
        (CliContract::AcpSchema1_22_0, ACP_COMMAND),
        (CliContract::ClaudeCode2_1_220, CLAUDE_BASH),
        (
            CliContract::ClaudeCode2_1_220,
            r#"{"type":"system","subtype":"init","session_id":"sess_c"}"#,
        ),
        (
            CliContract::CodexAppServerV2,
            r#"{"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"thr_1","turn":{"id":"turn_1","items":[],"status":"failed","error":{"message":"sandbox"}}}}"#,
        ),
        (CliContract::GeminiCliAcp1_22_0, GEMINI_PERMISSION),
    ];
    for (contract, line) in samples {
        let translated = translate(contract, line);
        for event in &translated.events {
            assert_lane_only(&event.kind);
        }
        let again = translate_line(contract, line, &scope()).unwrap();
        assert_eq!(translated, again);
    }
}
