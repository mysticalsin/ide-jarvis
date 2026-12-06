//! Claude Code 2.1.220 stream-json control channel.
//!
//! Permission prompts are `control_request` lines whose `request.subtype` is
//! `can_use_tool`. Session lifecycle is `system`/`init` and `result`. The
//! normalized permission is an ACP `session/request_permission` body.

use serde_json::{json, Value};

use super::classify::{classify, Classified};
use super::{
    finish_or_block, require_object, require_str, started, BuiltPermission, CardScope, CliContract,
    ContractError, LineBody, ReplyContext,
};

const CONTRACT: CliContract = CliContract::ClaudeCode2_1_220;

const HOUSEKEEPING: &[&str] = &[
    "initialize",
    "hook_callback",
    "mcp_message",
    "rewind_files",
    "interrupt",
];

pub(crate) fn translate(value: &Value, scope: &CardScope) -> Result<LineBody, ContractError> {
    let kind = require_str(value, "type", CONTRACT)?;
    match kind {
        "system" => translate_system(value, scope),
        "assistant" => translate_assistant(value, scope),
        "user" => translate_user(value),
        "stream_event" => translate_stream_event(value),
        "control_request" => translate_control_request(value, scope),
        "control_cancel_request" => translate_cancel(value),
        "result" => translate_result(value, scope),
        other => Err(unrecognized(format!("unknown claude event type `{other}`"))),
    }
}

fn translate_system(value: &Value, scope: &CardScope) -> Result<LineBody, ContractError> {
    let subtype = require_str(value, "subtype", CONTRACT)?;
    if subtype != "init" {
        return Err(unrecognized(format!("unknown system subtype `{subtype}`")));
    }
    let session_id = require_str(value, "session_id", CONTRACT)?;
    if session_id.is_empty() {
        return Err(unrecognized("system init session_id is empty"));
    }
    Ok(LineBody::Events(vec![started(CONTRACT, scope)]))
}

fn translate_assistant(value: &Value, scope: &CardScope) -> Result<LineBody, ContractError> {
    let message = require_object(value, "message", CONTRACT)?;
    let content = message
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| unrecognized("assistant message.content is missing"))?;
    if let Some(text) = content.iter().find_map(text_block) {
        return Ok(session_text(scope, &text));
    }
    if let Some(tool) = content.iter().find_map(tool_use_block) {
        let (id, name) = tool;
        return Ok(session_tool(scope, &id, &name, "pending", "other", &name));
    }
    Err(unrecognized(
        "assistant message has no text or tool_use block",
    ))
}

fn translate_user(value: &Value) -> Result<LineBody, ContractError> {
    require_object(value, "message", CONTRACT)?;
    Ok(LineBody::Quiet)
}

fn translate_stream_event(value: &Value) -> Result<LineBody, ContractError> {
    require_object(value, "event", CONTRACT)?;
    Ok(LineBody::Quiet)
}

fn translate_cancel(value: &Value) -> Result<LineBody, ContractError> {
    require_str(value, "request_id", CONTRACT)?;
    Ok(LineBody::Quiet)
}

fn translate_result(value: &Value, scope: &CardScope) -> Result<LineBody, ContractError> {
    let is_error = value
        .get("is_error")
        .and_then(Value::as_bool)
        .ok_or_else(|| unrecognized("result is_error is missing"))?;
    let detail = value
        .get("result")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let kind = if is_error {
        finish_or_block(true, detail.unwrap_or("claude result error"))
    } else {
        finish_or_block(false, "")
    };
    Ok(LineBody::Events(vec![super::bridge(scope, kind)]))
}

fn translate_control_request(value: &Value, scope: &CardScope) -> Result<LineBody, ContractError> {
    let request_id = require_str(value, "request_id", CONTRACT)?;
    let request = require_object(value, "request", CONTRACT)?;
    let subtype = request
        .get("subtype")
        .and_then(Value::as_str)
        .ok_or_else(|| unrecognized("control_request subtype is missing"))?;
    if HOUSEKEEPING.contains(&subtype) {
        return Ok(LineBody::Quiet);
    }
    if subtype != "can_use_tool" {
        return Err(unrecognized(format!(
            "unknown control_request subtype `{subtype}`"
        )));
    }
    let tool_name = request
        .get("tool_name")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| unrecognized("can_use_tool tool_name is missing"))?;
    let input = request
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(|| unrecognized("can_use_tool input is missing"))?;
    let suggestions = match request.get("permission_suggestions") {
        None => None,
        Some(value) if value.is_array() => Some(value.clone()),
        Some(_) => return Err(unrecognized("permission_suggestions is not an array")),
    };
    let tool_call_id = request
        .get("tool_use_id")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .unwrap_or(request_id);
    let title = request
        .get("description")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .unwrap_or(tool_name);
    let mut locations = Vec::new();
    for key in ["file_path", "path"] {
        if let Some(path) = input.get(key).and_then(Value::as_str) {
            locations.push(path.to_owned());
        }
    }
    if let Some(path) = request.get("blocked_path").and_then(Value::as_str) {
        locations.push(path.to_owned());
    }
    let tool = json!({
        "toolCallId": tool_call_id,
        "title": title,
        "name": tool_name,
        "kind": claude_kind(tool_name),
        "rawInput": Value::Object(input.clone()),
        "locations": locations.iter().map(|path| json!({"path": path})).collect::<Vec<_>>(),
    });
    let classified = classify(&tool, &scope.workspace_root)?;
    let (kind, text) = split_classified(classified);
    let include_always = suggestions.is_some();
    let acp_params = json!({
        "sessionId": scope.card_id,
        "toolCall": {
            "toolCallId": tool_call_id,
            "title": title,
            "name": tool_name,
            "kind": claude_kind(tool_name),
            "status": "pending",
            "rawInput": Value::Object(input.clone()),
            "locations": locations.iter().map(|path| json!({"path": path})).collect::<Vec<_>>(),
        },
        "options": permission_options(include_always),
    });
    Ok(LineBody::Permission(BuiltPermission {
        kind,
        text,
        request_id: request_id.to_owned(),
        acp_params,
        reply: ReplyContext::Claude {
            updated_input: Value::Object(input.clone()),
            permission_suggestions: suggestions,
        },
    }))
}

fn claude_kind(tool_name: &str) -> &'static str {
    match tool_name {
        "Bash" | "Shell" | "PowerShell" => "execute",
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => "edit",
        "WebFetch" | "WebSearch" => "fetch",
        "Read" => "read",
        _ => "other",
    }
}

fn permission_options(include_always: bool) -> Value {
    let mut options = Vec::new();
    if include_always {
        options.push(json!({
            "optionId": "allow-always",
            "name": "Allow always",
            "kind": "allow_always"
        }));
    }
    options.push(json!({
        "optionId": "allow-once",
        "name": "Allow once",
        "kind": "allow_once"
    }));
    options.push(json!({
        "optionId": "reject-once",
        "name": "Reject",
        "kind": "reject_once"
    }));
    Value::Array(options)
}

fn session_text(scope: &CardScope, text: &str) -> LineBody {
    LineBody::SessionUpdate {
        tag: "agent_message_chunk".to_owned(),
        params: json!({
            "sessionId": scope.card_id,
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": text}
            }
        }),
    }
}

fn session_tool(
    scope: &CardScope,
    tool_call_id: &str,
    title: &str,
    status: &str,
    kind: &str,
    name: &str,
) -> LineBody {
    LineBody::SessionUpdate {
        tag: "tool_call".to_owned(),
        params: json!({
            "sessionId": scope.card_id,
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": tool_call_id,
                "title": title,
                "name": name,
                "kind": kind,
                "status": status
            }
        }),
    }
}

fn text_block(block: &Value) -> Option<String> {
    if block.get("type").and_then(Value::as_str) != Some("text") {
        return None;
    }
    block
        .get("text")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn tool_use_block(block: &Value) -> Option<(String, String)> {
    if block.get("type").and_then(Value::as_str) != Some("tool_use") {
        return None;
    }
    let id = block.get("id").and_then(Value::as_str)?.to_owned();
    let name = block.get("name").and_then(Value::as_str)?.to_owned();
    if id.is_empty() || name.is_empty() {
        return None;
    }
    Some((id, name))
}

fn split_classified(classified: Classified) -> (Option<super::RequestKind>, String) {
    match classified {
        Classified::Typed { kind, text } => (Some(kind), text),
        Classified::Untyped { text } => (None, text),
    }
}

fn unrecognized(detail: impl Into<String>) -> ContractError {
    ContractError::Unrecognized {
        contract: CONTRACT.label(),
        detail: detail.into(),
    }
}

pub(crate) fn permission_reply(
    request_id: &str,
    decision: super::PermissionDecision,
    updated_input: &Value,
    suggestions: Option<&Value>,
) -> Result<Value, ContractError> {
    let response = match decision {
        super::PermissionDecision::AllowOnce => json!({
            "behavior": "allow",
            "updatedInput": updated_input
        }),
        super::PermissionDecision::AllowAlways => {
            let Some(suggestions) = suggestions else {
                return Err(ContractError::NoMatchingOption {
                    detail: "claude 2.1.220 allow-always needs permission_suggestions".to_owned(),
                });
            };
            json!({
                "behavior": "allow",
                "updatedInput": updated_input,
                "updatedPermissions": suggestions
            })
        }
        super::PermissionDecision::DenyOnce => json!({
            "behavior": "deny",
            "message": "denied"
        }),
        super::PermissionDecision::Cancel => json!({
            "behavior": "deny",
            "message": "cancelled"
        }),
    };
    Ok(json!({
        "type": "control_response",
        "response": {
            "subtype": "success",
            "request_id": request_id,
            "response": response
        }
    }))
}
