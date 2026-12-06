//! Failures from the vault stub. Variants do not carry secret values.

use std::path::Path;

use crate::flag::SECRETS_VAULT_ENV;
use crate::model::MOCK_LABEL;

#[derive(Debug)]
pub enum VaultError {
    /// The feature flag is off. Nothing was read or written.
    Disabled,
    /// The real backend cannot run. Nothing was read or written.
    Unavailable {
        message: String,
    },
    /// The name is not stored for this org and workspace.
    NotAvailable {
        name: String,
    },
    /// The request itself is invalid. `reason` does not include a secret value.
    Invalid {
        reason: String,
    },
    Io {
        path: String,
        source: std::io::Error,
    },
    Sqlite(rusqlite::Error),
}

impl VaultError {
    pub(crate) fn invalid(reason: impl Into<String>) -> Self {
        Self::Invalid {
            reason: reason.into(),
        }
    }

    pub(crate) fn io(path: impl AsRef<Path>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().display().to_string(),
            source,
        }
    }
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disabled => write!(
                f,
                "secrets vault is disabled; set {SECRETS_VAULT_ENV}=1 to open the {MOCK_LABEL} vault"
            ),
            Self::Unavailable { message } => write!(f, "{message}"),
            Self::NotAvailable { name } => {
                write!(f, "secret `{name}` is not available to this card")
            }
            Self::Invalid { reason } => write!(f, "{reason}"),
            Self::Io { path, source } => write!(f, "io error at {path}: {source}"),
            Self::Sqlite(source) => write!(f, "vault store error: {source}"),
        }
    }
}

impl std::error::Error for VaultError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Sqlite(source) => Some(source),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for VaultError {
    fn from(source: rusqlite::Error) -> Self {
        Self::Sqlite(source)
    }
}
