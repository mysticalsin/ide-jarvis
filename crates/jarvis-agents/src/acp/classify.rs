//! Typed permission kinds from FR-4.4.
//!
//! A tool call is classified from fields the pinned wire formats actually
//! send: ACP `kind`, `rawInput`, and `locations`. Unknown `kind` strings are
//! rejected. The schema crate maps those strings to `other`, which would hide
//! a CLI format change.

use super::ContractError;
use super::RequestKind;
use serde_json::Value;

const TOOL_KINDS: &[&str] = &[
    "read",
    "edit",
    "delete",
    "move",
    "search",
    "execute",
    "think",
    "fetch",
    "switch_mode",
    "other",
];

pub(crate) enum Classified {
    Typed { kind: RequestKind, text: String },
    Untyped { text: String },
}

pub(crate) fn classify(tool: &Value, workspace_root: &str) -> Result<Classified, ContractError> {
    reject_unknown_kind(tool)?;
    if let Some(text) = secret_text(tool) {
        return Ok(Classified::Typed {
            kind: RequestKind::Secret,
            text,
        });
    }
    if let Some(text) = network_text(tool) {
        return Ok(Classified::Typed {
            kind: RequestKind::Network,
            text,
        });
    }
    if is_file_mutation(tool) {
        return Ok(classify_file_mutation(tool, workspace_root));
    }
    if let Some(command) = command_text(tool) {
        return Ok(Classified::Typed {
            kind: RequestKind::Command,
            text: command,
        });
    }
    if kind_str(tool) == Some("execute") || is_shell_name(name_str(tool)) {
        return Ok(Classified::Typed {
            kind: RequestKind::Command,
            text: display_text(tool, "command"),
        });
    }
    if let Some(text) = title_str(tool).filter(|text| !text.is_empty()) {
        return Ok(Classified::Untyped {
            text: text.to_owned(),
        });
    }
    Err(ContractError::UnclassifiedPermission {
        detail: "permission tool call has no kind, command, path, or title".to_owned(),
    })
}

fn reject_unknown_kind(tool: &Value) -> Result<(), ContractError> {
    let Some(kind) = tool.get("kind") else {
        return Ok(());
    };
    if kind.is_null() {
        return Ok(());
    }
    let Some(kind) = kind.as_str() else {
        return Err(ContractError::Unrecognized {
            contract: "acp-schema-1.22.0",
            detail: "tool kind is not a string".to_owned(),
        });
    };
    if TOOL_KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(ContractError::Unrecognized {
            contract: "acp-schema-1.22.0",
            detail: format!("unknown tool kind `{kind}`"),
        })
    }
}

fn classify_file_mutation(tool: &Value, workspace_root: &str) -> Classified {
    let paths = paths_of(tool);
    if let Some(path) = paths
        .iter()
        .find(|path| path_is_outside(workspace_root, path))
    {
        return Classified::Typed {
            kind: RequestKind::FileWriteOutsideWorkspace,
            text: path.clone(),
        };
    }
    Classified::Untyped {
        text: paths
            .into_iter()
            .next()
            .unwrap_or_else(|| display_text(tool, "file edit")),
    }
}

fn secret_text(tool: &Value) -> Option<String> {
    let name = name_str(tool).unwrap_or("");
    if name_is_secret(name) {
        return Some(display_text(tool, name));
    }
    if let Some(path) = paths_of(tool)
        .into_iter()
        .find(|path| looks_like_secret(path))
    {
        return Some(path);
    }
    if let Some(command) = command_text(tool) {
        if looks_like_secret(&command) {
            return Some(command);
        }
    }
    if input_has_secret_key(tool) {
        return Some(display_text(tool, name));
    }
    None
}

fn network_text(tool: &Value) -> Option<String> {
    let fetch = kind_str(tool) == Some("fetch") || is_fetch_name(name_str(tool));
    let network_only = network_enabled(tool) && command_text(tool).is_none();
    if !fetch && !network_only {
        return None;
    }
    raw_input(tool)
        .and_then(|input| string_field(input, &["url", "query", "host"]))
        .or_else(|| title_str(tool).map(str::to_owned))
        .or_else(|| Some("network".to_owned()))
}

fn is_file_mutation(tool: &Value) -> bool {
    matches!(kind_str(tool), Some("edit" | "delete" | "move"))
        || matches!(
            name_str(tool),
            Some("Write" | "Edit" | "MultiEdit" | "NotebookEdit")
        )
}

fn command_text(tool: &Value) -> Option<String> {
    let input = raw_input(tool)?;
    let command = input.get("command")?.as_str()?.trim();
    if command.is_empty() {
        None
    } else {
        Some(command.to_owned())
    }
}

fn network_enabled(tool: &Value) -> bool {
    raw_input(tool)
        .and_then(|input| input.get("networkEnabled"))
        .and_then(Value::as_bool)
        == Some(true)
        || raw_input(tool)
            .and_then(|input| input.get("host"))
            .and_then(Value::as_str)
            .is_some()
}

fn input_has_secret_key(tool: &Value) -> bool {
    let Some(input) = raw_input(tool) else {
        return false;
    };
    ["api_key", "apiKey", "token", "password", "secret"]
        .into_iter()
        .any(|key| input.get(key).is_some())
}

fn looks_like_secret(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains(".env")
        || lower.contains("secret")
        || lower.contains("api_key")
        || lower.contains("api-key")
        || lower.contains("apikey")
        || lower.contains("password")
        || lower.contains("credential")
        || lower
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|word| word == "token")
}

fn name_is_secret(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("secret") || lower.contains("credential") || lower.contains("password")
}

fn is_shell_name(name: Option<&str>) -> bool {
    matches!(name, Some("Bash" | "Shell" | "PowerShell"))
}

fn is_fetch_name(name: Option<&str>) -> bool {
    matches!(name, Some("WebFetch" | "WebSearch"))
}

fn paths_of(tool: &Value) -> Vec<String> {
    let mut paths = Vec::new();
    if let Some(locations) = tool.get("locations").and_then(Value::as_array) {
        for location in locations {
            if let Some(path) = location.get("path").and_then(Value::as_str) {
                push_path(&mut paths, path);
            }
        }
    }
    if let Some(input) = raw_input(tool) {
        for key in ["file_path", "path", "filePath"] {
            if let Some(path) = input.get(key).and_then(Value::as_str) {
                push_path(&mut paths, path);
            }
        }
    }
    paths
}

fn push_path(paths: &mut Vec<String>, path: &str) {
    let path = path.trim();
    if !path.is_empty() {
        paths.push(path.to_owned());
    }
}

pub(crate) fn path_is_outside(root: &str, candidate: &str) -> bool {
    let root = normalize_abs(root);
    let full = if candidate.starts_with('/') {
        normalize_abs(candidate)
    } else {
        normalize_abs(&format!("{root}/{candidate}"))
    };
    full != root && !full.starts_with(&format!("{root}/"))
}

fn normalize_abs(path: &str) -> String {
    let mut parts = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            parts.pop();
            continue;
        }
        parts.push(part);
    }
    format!("/{}", parts.join("/"))
}

fn raw_input(tool: &Value) -> Option<&serde_json::Map<String, Value>> {
    tool.get("rawInput").and_then(Value::as_object)
}

fn kind_str(tool: &Value) -> Option<&str> {
    tool.get("kind").and_then(Value::as_str)
}

fn name_str(tool: &Value) -> Option<&str> {
    tool.get("name").and_then(Value::as_str)
}

fn title_str(tool: &Value) -> Option<&str> {
    tool.get("title").and_then(Value::as_str)
}

fn display_text(tool: &Value, fallback: &str) -> String {
    title_str(tool)
        .filter(|text| !text.is_empty())
        .or_else(|| name_str(tool).filter(|text| !text.is_empty()))
        .unwrap_or(fallback)
        .to_owned()
}

fn string_field(input: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        input
            .get(*key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    })
}
