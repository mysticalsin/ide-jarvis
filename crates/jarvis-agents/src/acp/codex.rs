//! Codex app-server protocol v2 approvals and turn events.
//!
//! Command, file, and permission approvals are server-initiated JSON-RPC
//! requests. `turn/started` and `turn/completed` carry a `turn` object.
//! Each approval is normalized to ACP `session/request_permission`.

use serde_json::{json, Map, Value};

use super::classify::{classify, path_is_outside, Classified};
use super::{
    finish_or_block, id_string, require_object, require_str, started, BuiltPermission, CardScope,
    CliContract, ContractError, LineBody, ReplyContext,
};

const CONTRACT: CliContract = CliContract::CodexAppServerV2;

pub(crate) fn translate(value: &Value, scope: &CardScope) -> Result<LineBody, ContractError> {
    let method = require_str(value, "method", CONTRACT)?;
    let params = require_object(value, "params", CONTRACT)?;
    match method {
        "turn/started" => translate_turn(params, scope, true),
        "turn/completed" => translate_turn(params, scope, false),
        "item/started" => translate_item(params, scope, true),
        "item/completed" => translate_item(params, scope, false),
        "item/commandExecution/outputDelta" => quiet_ids(params, &["threadId", "itemId"]),
        "serverRequest/resolved" => quiet_ids(params, &["threadId", "requestId"]),
        "item/commandExecution/requestApproval" => command_approval(value, params, scope),
        "item/fileChange/requestApproval" => file_approval(value, params, scope),
        "item/permissions/requestApproval" => permissions_approval(value, params, scope),
        other => Err(unrecognized(format!("unknown codex method `{other}`"))),
    }
}

pub(crate) fn permission_reply(decision: super::PermissionDecision) -> Value {
    let decision = match decision {
        super::PermissionDecision::AllowOnce => "accept",
        super::PermissionDecision::AllowAlways => "acceptForSession",
        super::PermissionDecision::DenyOnce => "decline",
        super::PermissionDecision::Cancel => "cancel",
    };
    json!({ "decision": decision })
}

fn translate_turn(
    params: &Map<String, Value>,
    scope: &CardScope,
    started_turn: bool,
) -> Result<LineBody, ContractError> {
    require_map_str(params, "threadId")?;
    let turn = params
        .get("turn")
        .and_then(Value::as_object)
        .ok_or_else(|| unrecognized("turn object is missing"))?;
    require_map_str(turn, "id")?;
    let status = require_map_str(turn, "status")?;
    let kind = if started_turn {
        if status != "inProgress" {
            return Err(unrecognized(format!(
                "turn/started status `{status}` is not inProgress"
            )));
        }
        return Ok(LineBody::Events(vec![started(CONTRACT, scope)]));
    } else {
        match status {
            "completed" => finish_or_block(false, ""),
            "failed" => {
                let message = turn
                    .get("error")
                    .and_then(|error| error.get("message"))
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                    .unwrap_or("turn failed");
                finish_or_block(true, message)
            }
            "interrupted" => finish_or_block(true, "turn interrupted"),
            other => {
                return Err(unrecognized(format!(
                    "turn/completed status `{other}` is not a terminal status"
                )));
            }
        }
    };
    Ok(LineBody::Events(vec![super::bridge(scope, kind)]))
}

fn translate_item(
    params: &Map<String, Value>,
    _scope: &CardScope,
    is_start: bool,
) -> Result<LineBody, ContractError> {
    let thread_id = require_map_str(params, "threadId")?;
    require_map_str(params, "turnId")?;
    let item = params
        .get("item")
        .and_then(Value::as_object)
        .ok_or_else(|| unrecognized("item object is missing"))?;
    let item_type = require_map_str(item, "type")?;
    let item_id = require_map_str(item, "id")?;
    let status = acp_status(require_map_str(item, "status")?)?;
    let (title, kind) = match item_type {
        "commandExecution" => (require_map_str(item, "command")?.to_owned(), "execute"),
        "fileChange" => (file_change_title(item), "edit"),
        other => {
            return Err(unrecognized(format!(
                "unsupported codex item type `{other}`"
            )));
        }
    };
    let tag = if is_start {
        "tool_call"
    } else {
        "tool_call_update"
    };
    Ok(LineBody::SessionUpdate {
        tag: tag.to_owned(),
        params: json!({
            "sessionId": thread_id,
            "update": {
                "sessionUpdate": tag,
                "toolCallId": item_id,
                "title": title,
                "kind": kind,
                "status": status
            }
        }),
    })
}

fn command_approval(
    envelope: &Value,
    params: &Map<String, Value>,
    scope: &CardScope,
) -> Result<LineBody, ContractError> {
    let request_id = approval_id(envelope)?;
    let thread_id = require_map_str(params, "threadId")?;
    require_map_str(params, "turnId")?;
    let item_id = require_map_str(params, "itemId")?;
    let command = optional_str(params, "command")?;
    let host = network_host(params)?;
    let network = network_flag(params, "additionalPermissions")?;
    if command.is_none() && host.is_none() && !network {
        return Err(ContractError::UnclassifiedPermission {
            detail: "command approval has no command and no network request".to_owned(),
        });
    }
    let kind = if command.is_none() {
        "fetch"
    } else {
        "execute"
    };
    let title = command
        .clone()
        .or_else(|| host.clone())
        .unwrap_or_else(|| "network".to_owned());
    let tool = json!({
        "toolCallId": item_id,
        "title": title,
        "name": "Bash",
        "kind": kind,
        "rawInput": raw_command(command.as_deref(), host.as_deref(), network),
    });
    permission_from_tool(scope, thread_id, &request_id, &tool, &title)
}

fn file_approval(
    envelope: &Value,
    params: &Map<String, Value>,
    scope: &CardScope,
) -> Result<LineBody, ContractError> {
    let request_id = approval_id(envelope)?;
    let thread_id = require_map_str(params, "threadId")?;
    require_map_str(params, "turnId")?;
    let item_id = require_map_str(params, "itemId")?;
    let grant_root = optional_str(params, "grantRoot")?;
    let reason = optional_str(params, "reason")?;
    let title = grant_root
        .clone()
        .or(reason)
        .unwrap_or_else(|| "file change".to_owned());
    let locations = grant_root
        .as_ref()
        .map(|path| vec![json!({"path": path})])
        .unwrap_or_default();
    let tool = json!({
        "toolCallId": item_id,
        "title": title,
        "name": "Edit",
        "kind": "edit",
        "locations": locations,
    });
    permission_from_tool(scope, thread_id, &request_id, &tool, &title)
}

fn permissions_approval(
    envelope: &Value,
    params: &Map<String, Value>,
    scope: &CardScope,
) -> Result<LineBody, ContractError> {
    let request_id = approval_id(envelope)?;
    let thread_id = require_map_str(params, "threadId")?;
    require_map_str(params, "turnId")?;
    let item_id = require_map_str(params, "itemId")?;
    let permissions = params
        .get("permissions")
        .and_then(Value::as_object)
        .ok_or_else(|| unrecognized("permissions object is missing"))?;
    let writes = string_list(permissions, &["fileSystem", "write"])?;
    let network = network_flag_from_profile(permissions)?;
    if writes.is_empty() && !network {
        return Err(ContractError::UnclassifiedPermission {
            detail: "permissions approval has no write path and no network request".to_owned(),
        });
    }
    let outside = writes
        .iter()
        .any(|path| path_is_outside(&scope.workspace_root, path));
    let (kind, locations, raw, title) = if outside || (!writes.is_empty() && !network) {
        let title = writes
            .first()
            .cloned()
            .unwrap_or_else(|| "file write".to_owned());
        (
            "edit",
            writes
                .iter()
                .map(|path| json!({"path": path}))
                .collect::<Vec<_>>(),
            json!({}),
            title,
        )
    } else {
        (
            "fetch",
            Vec::new(),
            json!({"networkEnabled": true}),
            "network".to_owned(),
        )
    };
    let tool = json!({
        "toolCallId": item_id,
        "title": title,
        "kind": kind,
        "locations": locations,
        "rawInput": raw,
    });
    permission_from_tool(scope, thread_id, &request_id, &tool, &title)
}

fn permission_from_tool(
    scope: &CardScope,
    session_id: &str,
    request_id: &str,
    tool: &Value,
    title: &str,
) -> Result<LineBody, ContractError> {
    let classified = classify(tool, &scope.workspace_root)?;
    let (kind, text) = match classified {
        Classified::Typed { kind, text } => (Some(kind), text),
        Classified::Untyped { text } => (None, text),
    };
    let mut tool_call = tool.clone();
    if let Some(object) = tool_call.as_object_mut() {
        object.insert("status".to_owned(), json!("pending"));
        object.insert("title".to_owned(), json!(title));
    }
    Ok(LineBody::Permission(BuiltPermission {
        kind,
        text,
        request_id: request_id.to_owned(),
        acp_params: json!({
            "sessionId": session_id,
            "toolCall": tool_call,
            "options": [
                {"optionId": "accept", "name": "Accept", "kind": "allow_once"},
                {"optionId": "accept-for-session", "name": "Accept for session", "kind": "allow_always"},
                {"optionId": "decline", "name": "Decline", "kind": "reject_once"}
            ]
        }),
        reply: ReplyContext::Codex,
    }))
}

fn raw_command(command: Option<&str>, host: Option<&str>, network: bool) -> Value {
    let mut raw = Map::new();
    if let Some(command) = command {
        raw.insert("command".to_owned(), json!(command));
    }
    if let Some(host) = host {
        raw.insert("host".to_owned(), json!(host));
    }
    if network {
        raw.insert("networkEnabled".to_owned(), json!(true));
    }
    Value::Object(raw)
}

fn network_host(params: &Map<String, Value>) -> Result<Option<String>, ContractError> {
    let Some(context) = params.get("networkApprovalContext") else {
        return Ok(None);
    };
    if context.is_null() {
        return Ok(None);
    }
    let context = context
        .as_object()
        .ok_or_else(|| unrecognized("networkApprovalContext is not an object"))?;
    let host = require_map_str(context, "host")?;
    require_map_str(context, "protocol")?;
    Ok(Some(host.to_owned()))
}

fn network_flag(params: &Map<String, Value>, key: &str) -> Result<bool, ContractError> {
    let Some(profile) = params.get(key) else {
        return Ok(false);
    };
    if profile.is_null() {
        return Ok(false);
    }
    let profile = profile
        .as_object()
        .ok_or_else(|| unrecognized(format!("{key} is not an object")))?;
    network_flag_from_profile(profile)
}

fn network_flag_from_profile(profile: &Map<String, Value>) -> Result<bool, ContractError> {
    let Some(network) = profile.get("network") else {
        return Ok(false);
    };
    if network.is_null() {
        return Ok(false);
    }
    let network = network
        .as_object()
        .ok_or_else(|| unrecognized("network permissions are not an object"))?;
    match network.get("enabled") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(enabled)) => Ok(*enabled),
        Some(_) => Err(unrecognized("network.enabled is not a bool")),
    }
}

fn string_list(profile: &Map<String, Value>, path: &[&str]) -> Result<Vec<String>, ContractError> {
    let mut cursor = Value::Object(profile.clone());
    for key in path {
        let Some(next) = cursor.get(*key) else {
            return Ok(Vec::new());
        };
        if next.is_null() {
            return Ok(Vec::new());
        }
        cursor = next.clone();
    }
    let array = cursor
        .as_array()
        .ok_or_else(|| unrecognized("permission path list is not an array"))?;
    let mut paths = Vec::new();
    for entry in array {
        let Some(path) = entry.as_str().filter(|text| !text.is_empty()) else {
            return Err(unrecognized("permission path is not a string"));
        };
        paths.push(path.to_owned());
    }
    Ok(paths)
}

fn file_change_title(item: &Map<String, Value>) -> String {
    item.get("changes")
        .and_then(Value::as_array)
        .and_then(|changes| {
            changes.iter().find_map(|change| {
                change
                    .get("path")
                    .or_else(|| change.get("filePath"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
        })
        .unwrap_or_else(|| "file change".to_owned())
}

fn acp_status(status: &str) -> Result<&'static str, ContractError> {
    match status {
        "inProgress" => Ok("in_progress"),
        "completed" => Ok("completed"),
        "failed" | "declined" => Ok("failed"),
        other => Err(unrecognized(format!("unknown codex item status `{other}`"))),
    }
}

fn quiet_ids(params: &Map<String, Value>, keys: &[&str]) -> Result<LineBody, ContractError> {
    for key in keys {
        require_map_str(params, key)?;
    }
    Ok(LineBody::Quiet)
}

fn approval_id(envelope: &Value) -> Result<String, ContractError> {
    let id = envelope
        .get("id")
        .ok_or_else(|| unrecognized("approval request id is missing"))?;
    id_string(id, CONTRACT)
}

fn optional_str(params: &Map<String, Value>, key: &str) -> Result<Option<String>, ContractError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let text = value
                .as_str()
                .filter(|text| !text.is_empty())
                .ok_or_else(|| unrecognized(format!("{key} is not a string")))?;
            Ok(Some(text.to_owned()))
        }
    }
}

fn require_map_str<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a str, ContractError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| unrecognized(format!("{key} is missing")))
}

fn unrecognized(detail: impl Into<String>) -> ContractError {
    ContractError::Unrecognized {
        contract: CONTRACT.label(),
        detail: detail.into(),
    }
}
