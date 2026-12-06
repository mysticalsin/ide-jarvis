//! SSH and workspace-VM host records.
//!
//! The registry stores addresses. It does not open a connection. A caller that
//! asks to attach receives [`CONNECTION_MOCK`] and [`SSH_ATTACH_MOCK_REASON`].

use serde::{Deserialize, Serialize};

use crate::{check_id, ControlError, ShellOwner};

/// Shown on every host view. Live attach is not implemented.
pub const CONNECTION_MOCK: &str = "MOCK";

/// Why an allowed attach still opens nothing.
pub const SSH_ATTACH_MOCK_REASON: &str =
    "SSH attach is not connected. The host is registered and no session is opened.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostKind {
    Ssh,
    WorkspaceVm,
}

/// One registered machine. Key bytes are never a field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshHost {
    pub id: String,
    pub label: String,
    pub user: String,
    pub hostname: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_path: Option<String>,
    pub kind: HostKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HostDraft {
    pub id: Option<String>,
    pub label: String,
    pub user: String,
    pub hostname: String,
    pub port: Option<u16>,
    pub identity_path: Option<String>,
    pub kind: HostKind,
    pub card_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AttachResult {
    pub host_id: String,
    pub connection: String,
    pub spawned: bool,
    pub reason: String,
}

pub(crate) fn prepare(
    draft: HostDraft,
    next_host: &mut u64,
    existing: &[SshHost],
) -> Result<SshHost, ControlError> {
    let label = draft.label.trim();
    if label.is_empty() || label.chars().count() > 128 || label.chars().any(char::is_control) {
        return Err(ControlError::invalid("label must be 1-128 characters"));
    }
    let user = draft.user.trim();
    if !is_user(user) {
        return Err(ControlError::invalid(
            "user must be 1-32 characters of letters, digits, '.', '_' or '-'",
        ));
    }
    let hostname = normalize_hostname(&draft.hostname)?;
    let port = draft.port.unwrap_or(22);
    if port == 0 {
        return Err(ControlError::invalid("port 0 is not a bindable port"));
    }
    let identity_path = match draft.identity_path {
        Some(path) => Some(check_identity_path(&path)?),
        None => None,
    };
    if let Some(card_id) = draft.card_id.as_deref() {
        check_id(card_id, "card_id")?;
    }
    let id = match draft.id {
        Some(id) => {
            check_id(&id, "id")?;
            if existing.iter().any(|host| host.id == id) {
                return Err(ControlError::invalid(format!("host {id} already exists")));
            }
            note_generated(next_host, &id);
            id
        }
        None => {
            *next_host = next_host.saturating_add(1);
            format!("ssh-{next_host}")
        }
    };
    Ok(SshHost {
        id,
        label: label.to_owned(),
        user: user.to_owned(),
        hostname,
        port,
        identity_path,
        kind: draft.kind,
        card_id: draft.card_id,
    })
}

pub(crate) fn decide_attach(
    host: &SshHost,
    owner: ShellOwner,
    card_id: &str,
) -> Result<AttachResult, ControlError> {
    check_id(card_id, "card_id")?;
    if owner == ShellOwner::Agent && agent_blocked(host, card_id) {
        return Err(ControlError::HostShellForbidden);
    }
    Ok(AttachResult {
        host_id: host.id.clone(),
        connection: CONNECTION_MOCK.to_owned(),
        spawned: false,
        reason: SSH_ATTACH_MOCK_REASON.to_owned(),
    })
}

fn agent_blocked(host: &SshHost, card_id: &str) -> bool {
    if host_is_local(&host.hostname) {
        return true;
    }
    !matches!(&host.card_id, Some(bound) if bound == card_id)
}

/// `localhost`, loopback, and this machine's hostname are the host.
pub fn host_is_local(hostname: &str) -> bool {
    let host = normalize_hostname(hostname).unwrap_or_default();
    if matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "0.0.0.0") {
        return true;
    }
    if let Ok(name) = std::fs::read_to_string("/etc/hostname") {
        let mine = name.trim().trim_end_matches('.').to_ascii_lowercase();
        if !mine.is_empty() && host == mine {
            return true;
        }
    }
    false
}

fn normalize_hostname(hostname: &str) -> Result<String, ControlError> {
    let host = hostname
        .trim()
        .trim_end_matches('.')
        .trim_matches(|ch| ch == '[' || ch == ']')
        .to_ascii_lowercase();
    if host.is_empty()
        || host.len() > 253
        || host.contains('@')
        || host.contains('/')
        || host.contains('\\')
        || host.chars().any(char::is_whitespace)
    {
        return Err(ControlError::invalid(
            "hostname must be a host name or address without a user or path",
        ));
    }
    Ok(host)
}

fn is_user(user: &str) -> bool {
    let bytes = user.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 32
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn check_identity_path(path: &str) -> Result<String, ControlError> {
    let path = path.trim();
    if path.is_empty()
        || path.len() > 4096
        || path.contains("BEGIN ")
        || path.chars().any(char::is_control)
    {
        return Err(ControlError::invalid(
            "identity_path must be a file path, not key material",
        ));
    }
    Ok(path.to_owned())
}

fn note_generated(next_host: &mut u64, id: &str) {
    let Some(rest) = id.strip_prefix("ssh-") else {
        return;
    };
    let Ok(value) = rest.parse::<u64>() else {
        return;
    };
    if value > *next_host {
        *next_host = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_names_are_the_host() {
        assert!(host_is_local("localhost"));
        assert!(host_is_local("LOCALHOST"));
        assert!(host_is_local("127.0.0.1"));
        assert!(host_is_local("[::1]"));
        assert!(!host_is_local("shell.example"));
    }
}
