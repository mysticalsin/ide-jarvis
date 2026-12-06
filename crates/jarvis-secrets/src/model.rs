//! Names, redacted values, and the status line. Secret values are not serialized.

use std::fmt;

/// Visible label on the MOCK store, its file, and its access notes.
pub const MOCK_LABEL: &str = "MOCK";

/// Largest secret value this stub will store, in bytes.
pub const MAX_SECRET_BYTES: usize = 4096;

/// Same cap as a plugin manifest's secret list.
pub const MAX_MANIFEST_SECRETS: usize = 16;

/// One org and one workspace. A secret stored here is not visible in another pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretScope {
    pub org_id: String,
    pub workspace_id: String,
}

impl SecretScope {
    pub fn new(org_id: impl Into<String>, workspace_id: impl Into<String>) -> Self {
        Self {
            org_id: org_id.into(),
            workspace_id: workspace_id.into(),
        }
    }
}

/// A stored secret. `Debug` and `Display` redact the bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretValue {
    inner: String,
}

impl SecretValue {
    pub(crate) fn new(inner: String) -> Self {
        Self { inner }
    }

    /// The stored bytes. Callers that inject a manifest name use this.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.inner
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue([redacted])")
    }
}

impl fmt::Display for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// Record of a put. It names the secret and carries no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretRef {
    pub org_id: String,
    pub workspace_id: String,
    pub name: String,
    pub label: String,
    pub mock: bool,
}

/// One manifest name and its stored value.
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedSecret {
    pub name: String,
    pub value: SecretValue,
}

impl fmt::Debug for ResolvedSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedSecret")
            .field("name", &self.name)
            .field("value", &self.value)
            .finish()
    }
}

/// Local observation of a vault call. There is no value field.
///
/// This is not a board envelope and not the FR-18.3 audit log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessNote {
    pub org_id: String,
    pub workspace_id: String,
    pub name: String,
    pub action: String,
    pub label: String,
}

/// What `GET /v1/secrets` is allowed to say. No secret names and no values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VaultStatus {
    pub enabled: bool,
    pub mode: &'static str,
    pub backend: &'static str,
    pub label: Option<&'static str>,
    pub mock: bool,
    pub keychain_linked: bool,
}

impl VaultStatus {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            mode: "disabled",
            backend: "none",
            label: None,
            mock: false,
            keychain_linked: false,
        }
    }

    pub fn mock() -> Self {
        Self {
            enabled: true,
            mode: "mock",
            backend: "mock",
            label: Some(MOCK_LABEL),
            mock: true,
            keychain_linked: false,
        }
    }

    /// Status for a process flag. On means the MOCK backend, not the keychain.
    #[must_use]
    pub fn from_flags(flags: crate::VaultFlags) -> Self {
        if flags.enabled {
            Self::mock()
        } else {
            Self::disabled()
        }
    }

    /// Fixed key order. The body has no secret field.
    #[must_use]
    pub fn json(self) -> String {
        let enabled = if self.enabled { "true" } else { "false" };
        let mock = if self.mock { "true" } else { "false" };
        let linked = if self.keychain_linked {
            "true"
        } else {
            "false"
        };
        let label = match self.label {
            Some(label) => format!("\"{label}\""),
            None => "null".to_owned(),
        };
        format!(
            r#"{{"enabled":{enabled},"mode":"{}","backend":"{}","label":{label},"mock":{mock},"keychain_linked":{linked}}}"#,
            self.mode, self.backend
        )
    }
}

/// FR-7.5 rule: a stored value wins, and an environment value is never returned.
///
/// `environment_value` is accepted so the rule is visible at the call. The
/// vault passes `None` because it does not read the process environment.
#[must_use]
pub fn value_from_store_not_environment(
    stored: Option<String>,
    environment_value: Option<&str>,
) -> Option<String> {
    match (stored, environment_value) {
        (Some(stored), _) => Some(stored),
        (None, _) => None,
    }
}

pub(crate) fn require_scope(scope: &SecretScope) -> Result<(), crate::VaultError> {
    require_token(&scope.org_id, "org id")?;
    require_token(&scope.workspace_id, "workspace id")?;
    Ok(())
}

fn require_token(value: &str, kind: &str) -> Result<(), crate::VaultError> {
    let ok = !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.');
    if ok {
        Ok(())
    } else {
        Err(crate::VaultError::invalid(format!(
            "{kind} is empty or not a token"
        )))
    }
}

pub(crate) fn validate_secret_name(name: &str) -> Result<(), crate::VaultError> {
    if name.len() > 128 {
        return Err(crate::VaultError::invalid(
            "secret name is longer than 128 bytes",
        ));
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(crate::VaultError::invalid("secret name must not be empty"));
    };
    let ok = (first == '_' || first.is_ascii_uppercase())
        && chars.all(|ch| ch == '_' || ch.is_ascii_uppercase() || ch.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(crate::VaultError::invalid(format!(
            "secret name `{name}` is not an uppercase environment name"
        )))
    }
}

pub(crate) fn validate_secret_value(name: &str, value: &str) -> Result<(), crate::VaultError> {
    if value.is_empty() {
        return Err(crate::VaultError::invalid("secret value is empty"));
    }
    if value.len() > MAX_SECRET_BYTES {
        return Err(crate::VaultError::invalid(format!(
            "secret `{name}` is longer than {MAX_SECRET_BYTES} bytes"
        )));
    }
    if value.contains('\n') || value.contains('\0') {
        return Err(crate::VaultError::invalid(format!(
            "secret `{name}` contains a newline or NUL"
        )));
    }
    Ok(())
}
