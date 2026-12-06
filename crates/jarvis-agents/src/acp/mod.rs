//! ACP adapter contract.
//!
//! Agent CLIs change their permission and event formats. This module prefers
//! ACP protocol version 1, pinned to `agent-client-protocol-schema` 1.22.0
//! (Apache-2.0, checked 2026-12-06, latest on crates.io). Claude Code 2.1.220
//! stream-json and Codex app-server v2 are translated into that shape before
//! any Jarvis event is produced. Gemini CLI already speaks ACP; its permission
//! option ids are the `ToolConfirmationOutcome` values.
//!
//! The adapter returns events. It does not append to the log.

mod classify;
mod claude;
mod codex;

use agent_client_protocol_schema::v1::{
    AgentNotification, AgentRequest, PromptResponse, RequestPermissionResponse, StopReason,
};
use agent_client_protocol_schema::ProtocolVersion;
use jarvis_events::{EventKind, ModelFamily, Workspace};
use serde_json::Value;

use crate::BridgeEvent;
use classify::{classify, Classified};

/// ACP schema crate this adapter deserializes.
pub const ACP_SCHEMA_VERSION: &str = "1.22.0";

/// Pinned schema crate version.
#[must_use]
pub fn pinned_acp_schema() -> &'static str {
    ACP_SCHEMA_VERSION
}

/// Stable ACP protocol version selected by schema 1.22.0.
#[must_use]
pub fn pinned_acp_protocol_version() -> u16 {
    ProtocolVersion::LATEST.as_u16()
}

/// One CLI wire format the contract tests pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliContract {
    /// ACP protocol 1 as decoded by schema crate 1.22.0.
    AcpSchema1_22_0,
    /// Claude Code stream-json, verified against CLI 2.1.220.
    ClaudeCode2_1_220,
    /// Codex app-server protocol v2.
    CodexAppServerV2,
    /// Gemini CLI ACP mode on schema 1.22.0.
    GeminiCliAcp1_22_0,
}

impl CliContract {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::AcpSchema1_22_0 => "acp-schema-1.22.0",
            Self::ClaudeCode2_1_220 => "claude-code-2.1.220",
            Self::CodexAppServerV2 => "codex-app-server-v2",
            Self::GeminiCliAcp1_22_0 => "gemini-cli-acp-1.22.0",
        }
    }

    fn family(self) -> ModelFamily {
        match self {
            Self::ClaudeCode2_1_220 => ModelFamily::Anthropic,
            Self::CodexAppServerV2 => ModelFamily::OpenAi,
            Self::GeminiCliAcp1_22_0 => ModelFamily::Google,
            Self::AcpSchema1_22_0 => ModelFamily::Other("acp".to_owned()),
        }
    }
}

/// FR-4.4 permission kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    FileWriteOutsideWorkspace,
    Command,
    Network,
    Secret,
}

impl RequestKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FileWriteOutsideWorkspace => "file_write_outside_workspace",
            Self::Command => "command",
            Self::Network => "network",
            Self::Secret => "secret",
        }
    }
}

/// What the operator chose on a permission prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionDecision {
    AllowOnce,
    AllowAlways,
    DenyOnce,
    Cancel,
}

/// Card the translated events belong to. The adapter never reads the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardScope {
    pub org_id: String,
    pub project_id: String,
    pub card_id: String,
    pub agent_id: String,
    pub branch: String,
    pub workspace_root: String,
}

/// A permission prompt after it has been checked against ACP schema 1.22.0.
#[derive(Debug, Clone, PartialEq)]
pub struct PermissionRequest {
    pub contract: CliContract,
    pub kind: Option<RequestKind>,
    pub text: String,
    pub request_id: String,
    /// `session/request_permission` params that parsed with schema 1.22.0.
    pub acp_params: Value,
    reply: ReplyContext,
}

/// One CLI line after translation.
#[derive(Debug, Clone, PartialEq)]
pub struct TranslatedLine {
    pub events: Vec<BridgeEvent>,
    pub permission: Option<PermissionRequest>,
    pub acp_method: Option<String>,
    pub session_update: Option<String>,
}

/// The line is not the pinned format, or it cannot be classified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContractError {
    Unrecognized {
        contract: &'static str,
        detail: String,
    },
    InvalidAcp {
        detail: String,
    },
    UnclassifiedPermission {
        detail: String,
    },
    NoMatchingOption {
        detail: String,
    },
}

impl std::fmt::Display for ContractError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unrecognized { contract, detail } => {
                write!(formatter, "{contract}: {detail}")
            }
            Self::InvalidAcp { detail } => write!(formatter, "invalid acp: {detail}"),
            Self::UnclassifiedPermission { detail } => {
                write!(formatter, "unclassified permission: {detail}")
            }
            Self::NoMatchingOption { detail } => write!(formatter, "no matching option: {detail}"),
        }
    }
}

impl std::error::Error for ContractError {}

#[derive(Debug, Clone, PartialEq)]
enum ReplyContext {
    Acp,
    Claude {
        updated_input: Value,
        permission_suggestions: Option<Value>,
    },
    Codex,
}

pub(crate) struct BuiltPermission {
    kind: Option<RequestKind>,
    text: String,
    request_id: String,
    acp_params: Value,
    reply: ReplyContext,
}

pub(crate) enum LineBody {
    Permission(BuiltPermission),
    SessionUpdate { tag: String, params: Value },
    Events(Vec<BridgeEvent>),
    Quiet,
}

/// Translate one CLI line into ACP and then into Jarvis events.
///
/// # Errors
///
/// Returns [`ContractError`] when the line is not the pinned format for
/// `contract`, when ACP schema 1.22.0 rejects the normalized payload, or when
/// a permission prompt has no typed kind and no display text.
pub fn translate_line(
    contract: CliContract,
    line: &str,
    scope: &CardScope,
) -> Result<TranslatedLine, ContractError> {
    let value =
        serde_json::from_str::<Value>(line.trim()).map_err(|err| ContractError::Unrecognized {
            contract: contract.label(),
            detail: format!("line is not json: {err}"),
        })?;
    let body = match contract {
        CliContract::AcpSchema1_22_0 => translate_acp(&value, scope, false)?,
        CliContract::GeminiCliAcp1_22_0 => translate_acp(&value, scope, true)?,
        CliContract::ClaudeCode2_1_220 => claude::translate(&value, scope)?,
        CliContract::CodexAppServerV2 => codex::translate(&value, scope)?,
    };
    finish(contract, scope, body)
}

/// Encode the operator's decision in that CLI's reply format.
///
/// ACP and Gemini replies are `RequestPermissionResponse` bodies. Claude Code
/// replies are `control_response` lines. Codex replies are `{decision}`.
///
/// # Errors
///
/// Returns [`ContractError`] when `contract` does not match the request, or
/// when the request did not offer an option of the chosen kind.
pub fn permission_response(
    contract: CliContract,
    request: &PermissionRequest,
    decision: PermissionDecision,
) -> Result<Value, ContractError> {
    if contract != request.contract {
        return Err(ContractError::Unrecognized {
            contract: contract.label(),
            detail: format!("permission belongs to {}", request.contract.label()),
        });
    }
    match &request.reply {
        ReplyContext::Acp => acp_reply(&request.acp_params, decision),
        ReplyContext::Claude {
            updated_input,
            permission_suggestions,
        } => claude::permission_reply(
            &request.request_id,
            decision,
            updated_input,
            permission_suggestions.as_ref(),
        ),
        ReplyContext::Codex => Ok(codex::permission_reply(decision)),
    }
}

/// `value` is a schema 1.22.0 `RequestPermissionResponse`.
///
/// # Errors
///
/// Returns [`ContractError::InvalidAcp`] when the body does not deserialize.
pub fn acp_permission_response_parses(value: &Value) -> Result<(), ContractError> {
    serde_json::from_value::<RequestPermissionResponse>(value.clone())
        .map(|_| ())
        .map_err(|err| ContractError::InvalidAcp {
            detail: err.to_string(),
        })
}

/// True when schema 1.22.0 kept `toolCall._meta[key]` on a permission request.
///
/// # Errors
///
/// Returns [`ContractError::InvalidAcp`] when `params` is not a permission request.
pub fn acp_permission_tool_has_meta_key(params: &Value, key: &str) -> Result<bool, ContractError> {
    match AgentRequest::from_method_and_params("session/request_permission", params) {
        Ok(AgentRequest::RequestPermissionRequest(request)) => Ok(request
            .tool_call
            .meta
            .as_ref()
            .and_then(|meta| meta.get(key))
            .is_some()),
        Ok(_) => Err(ContractError::InvalidAcp {
            detail: "payload was not session/request_permission".to_owned(),
        }),
        Err(err) => Err(ContractError::InvalidAcp {
            detail: err.to_string(),
        }),
    }
}

fn finish(
    contract: CliContract,
    scope: &CardScope,
    body: LineBody,
) -> Result<TranslatedLine, ContractError> {
    match body {
        LineBody::Quiet => Ok(empty_line()),
        LineBody::Events(events) => Ok(TranslatedLine {
            events,
            ..empty_line()
        }),
        LineBody::SessionUpdate { tag, params } => {
            accept_session_update(&params, &tag)?;
            Ok(TranslatedLine {
                acp_method: Some("session/update".to_owned()),
                session_update: Some(tag),
                ..empty_line()
            })
        }
        LineBody::Permission(permission) => {
            accept_permission(&permission.acp_params)?;
            if contract == CliContract::GeminiCliAcp1_22_0 {
                accept_gemini_option_ids(&permission.acp_params)?;
            }
            let event = needs_input(scope, permission.kind, &permission.text);
            Ok(TranslatedLine {
                events: vec![event],
                acp_method: Some("session/request_permission".to_owned()),
                permission: Some(PermissionRequest {
                    contract,
                    kind: permission.kind,
                    text: permission.text,
                    request_id: permission.request_id,
                    acp_params: permission.acp_params,
                    reply: permission.reply,
                }),
                session_update: None,
            })
        }
    }
}

fn empty_line() -> TranslatedLine {
    TranslatedLine {
        events: Vec::new(),
        permission: None,
        acp_method: None,
        session_update: None,
    }
}

fn translate_acp(
    value: &Value,
    scope: &CardScope,
    gemini: bool,
) -> Result<LineBody, ContractError> {
    let contract = if gemini {
        CliContract::GeminiCliAcp1_22_0
    } else {
        CliContract::AcpSchema1_22_0
    };
    if let Some(method) = value.get("method").and_then(Value::as_str) {
        let params = value
            .get("params")
            .ok_or_else(|| ContractError::Unrecognized {
                contract: contract.label(),
                detail: format!("{method} params are missing"),
            })?;
        return match method {
            "session/request_permission" => acp_permission(value, params, scope, contract),
            "session/update" => acp_update(params, contract),
            other => Err(ContractError::Unrecognized {
                contract: contract.label(),
                detail: format!("unknown acp method `{other}`"),
            }),
        };
    }
    if let Some(result) = value.get("result") {
        if result.get("stopReason").is_some() {
            return prompt_result(result, scope);
        }
    }
    Err(ContractError::Unrecognized {
        contract: contract.label(),
        detail: "acp line has no method and no stopReason".to_owned(),
    })
}

fn acp_permission(
    envelope: &Value,
    params: &Value,
    scope: &CardScope,
    contract: CliContract,
) -> Result<LineBody, ContractError> {
    let request_id = id_string(
        envelope
            .get("id")
            .ok_or_else(|| ContractError::Unrecognized {
                contract: contract.label(),
                detail: "session/request_permission id is missing".to_owned(),
            })?,
        contract,
    )?;
    let tool = params
        .get("toolCall")
        .ok_or_else(|| ContractError::InvalidAcp {
            detail: "session/request_permission toolCall is missing".to_owned(),
        })?;
    let classified = classify(tool, &scope.workspace_root)?;
    let (kind, text) = match classified {
        Classified::Typed { kind, text } => (Some(kind), text),
        Classified::Untyped { text } => (None, text),
    };
    Ok(LineBody::Permission(BuiltPermission {
        kind,
        text,
        request_id,
        acp_params: params.clone(),
        reply: ReplyContext::Acp,
    }))
}

fn acp_update(params: &Value, contract: CliContract) -> Result<LineBody, ContractError> {
    let tag = params
        .pointer("/update/sessionUpdate")
        .and_then(Value::as_str)
        .filter(|tag| !tag.is_empty())
        .ok_or_else(|| ContractError::Unrecognized {
            contract: contract.label(),
            detail: "sessionUpdate tag is missing".to_owned(),
        })?;
    Ok(LineBody::SessionUpdate {
        tag: tag.to_owned(),
        params: params.clone(),
    })
}

fn prompt_result(result: &Value, scope: &CardScope) -> Result<LineBody, ContractError> {
    let parsed = serde_json::from_value::<PromptResponse>(result.clone()).map_err(|err| {
        ContractError::InvalidAcp {
            detail: err.to_string(),
        }
    })?;
    let kind = match parsed.stop_reason {
        StopReason::EndTurn | StopReason::MaxTokens | StopReason::MaxTurnRequests => {
            EventKind::AgentFinished
        }
        StopReason::Refusal => EventKind::Blocked {
            reason: "agent refusal".to_owned(),
        },
        StopReason::Cancelled => EventKind::Blocked {
            reason: "turn cancelled".to_owned(),
        },
        _ => {
            return Err(ContractError::InvalidAcp {
                detail: "stop reason is not part of acp schema 1.22.0".to_owned(),
            });
        }
    };
    Ok(LineBody::Events(vec![bridge(scope, kind)]))
}

fn accept_permission(params: &Value) -> Result<(), ContractError> {
    match AgentRequest::from_method_and_params("session/request_permission", params) {
        Ok(AgentRequest::RequestPermissionRequest(request)) => {
            if request.options.is_empty() {
                return Err(ContractError::InvalidAcp {
                    detail: "permission options are empty".to_owned(),
                });
            }
            Ok(())
        }
        Ok(_) => Err(ContractError::InvalidAcp {
            detail: "payload was not session/request_permission".to_owned(),
        }),
        Err(err) => Err(ContractError::InvalidAcp {
            detail: err.to_string(),
        }),
    }
}

fn accept_session_update(params: &Value, tag: &str) -> Result<(), ContractError> {
    let actual = params
        .pointer("/update/sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or("");
    if actual != tag {
        return Err(ContractError::InvalidAcp {
            detail: format!("session update tag `{actual}` does not match `{tag}`"),
        });
    }
    match AgentNotification::from_method_and_params("session/update", params) {
        Ok(AgentNotification::SessionNotification(_)) => Ok(()),
        Ok(_) => Err(ContractError::InvalidAcp {
            detail: "payload was not session/update".to_owned(),
        }),
        Err(err) => Err(ContractError::InvalidAcp {
            detail: err.to_string(),
        }),
    }
}

const GEMINI_OPTION_IDS: &[&str] = &[
    "proceed_once",
    "proceed_always",
    "proceed_always_and_save",
    "proceed_always_server",
    "proceed_always_tool",
    "modify_with_editor",
    "cancel",
];

fn accept_gemini_option_ids(params: &Value) -> Result<(), ContractError> {
    let options = params
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(|| ContractError::Unrecognized {
            contract: CliContract::GeminiCliAcp1_22_0.label(),
            detail: "gemini permission options are missing".to_owned(),
        })?;
    for option in options {
        let option_id = option.get("optionId").and_then(Value::as_str).unwrap_or("");
        if !GEMINI_OPTION_IDS.contains(&option_id) {
            return Err(ContractError::Unrecognized {
                contract: CliContract::GeminiCliAcp1_22_0.label(),
                detail: format!("gemini option id `{option_id}` is not a ToolConfirmationOutcome"),
            });
        }
    }
    Ok(())
}

fn acp_reply(params: &Value, decision: PermissionDecision) -> Result<Value, ContractError> {
    if decision == PermissionDecision::Cancel {
        return Ok(serde_json::json!({"outcome": {"outcome": "cancelled"}}));
    }
    let kind = match decision {
        PermissionDecision::AllowOnce => "allow_once",
        PermissionDecision::AllowAlways => "allow_always",
        PermissionDecision::DenyOnce => "reject_once",
        PermissionDecision::Cancel => "reject_once",
    };
    let option_id = option_id_for_kind(params, kind)?;
    Ok(serde_json::json!({
        "outcome": {"outcome": "selected", "optionId": option_id}
    }))
}

fn option_id_for_kind(params: &Value, kind: &str) -> Result<String, ContractError> {
    let options = params.get("options").and_then(Value::as_array);
    let found = options.and_then(|options| {
        options.iter().find_map(|option| {
            let matches = option.get("kind").and_then(Value::as_str) == Some(kind);
            if matches {
                option
                    .get("optionId")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            } else {
                None
            }
        })
    });
    found.ok_or_else(|| ContractError::NoMatchingOption {
        detail: format!("no permission option with kind `{kind}`"),
    })
}

pub(crate) fn bridge(scope: &CardScope, kind: EventKind) -> BridgeEvent {
    BridgeEvent {
        org_id: scope.org_id.clone(),
        project_id: scope.project_id.clone(),
        card_id: scope.card_id.clone(),
        agent_id: Some(scope.agent_id.clone()),
        kind,
        gates_file: None,
    }
}

pub(crate) fn started(contract: CliContract, scope: &CardScope) -> BridgeEvent {
    bridge(
        scope,
        EventKind::AgentStarted {
            family: contract.family(),
            workspace: Workspace::Worktree {
                path: scope.workspace_root.clone(),
            },
            branch: scope.branch.clone(),
        },
    )
}

pub(crate) fn needs_input(scope: &CardScope, kind: Option<RequestKind>, text: &str) -> BridgeEvent {
    let reason = match kind {
        Some(kind) => format!("permission:{}: {text}", kind.as_str()),
        None => format!("permission: {text}"),
    };
    bridge(scope, EventKind::AgentNeedsInput { reason })
}

pub(crate) fn finish_or_block(is_error: bool, detail: &str) -> EventKind {
    if is_error {
        EventKind::Blocked {
            reason: detail.to_owned(),
        }
    } else {
        EventKind::AgentFinished
    }
}

pub(crate) fn require_str<'a>(
    value: &'a Value,
    key: &str,
    contract: CliContract,
) -> Result<&'a str, ContractError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| ContractError::Unrecognized {
            contract: contract.label(),
            detail: format!("{key} is missing"),
        })
}

pub(crate) fn require_object<'a>(
    value: &'a Value,
    key: &str,
    contract: CliContract,
) -> Result<&'a serde_json::Map<String, Value>, ContractError> {
    value
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(|| ContractError::Unrecognized {
            contract: contract.label(),
            detail: format!("{key} is missing"),
        })
}

pub(crate) fn id_string(value: &Value, contract: CliContract) -> Result<String, ContractError> {
    if let Some(text) = value.as_str().filter(|text| !text.is_empty()) {
        return Ok(text.to_owned());
    }
    if let Some(number) = value.as_i64() {
        return Ok(number.to_string());
    }
    if let Some(number) = value.as_u64() {
        return Ok(number.to_string());
    }
    Err(ContractError::Unrecognized {
        contract: contract.label(),
        detail: "request id is not a string or number".to_owned(),
    })
}
