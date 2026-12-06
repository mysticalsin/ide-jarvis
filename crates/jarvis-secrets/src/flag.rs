//! Release switch for the secrets vault.
//!
//! Unset, empty, or any value other than `1` leaves the vault disabled.
//! This module is the only place that reads the process environment, and it
//! reads only [`SECRETS_VAULT_ENV`].

/// Process environment variable that opens the MOCK vault. The value `1` is on.
pub const SECRETS_VAULT_ENV: &str = "JARVIS_SECRETS_VAULT";

/// Whether the MOCK vault may open.
///
/// The derived default is off. No vault file is created in that mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VaultFlags {
    /// `false` unless [`SECRETS_VAULT_ENV`] is `1`.
    pub enabled: bool,
}

impl VaultFlags {
    /// Read [`SECRETS_VAULT_ENV`] from the process environment.
    pub fn from_env() -> Self {
        flags_from_value(std::env::var(SECRETS_VAULT_ENV).ok().as_deref())
    }

    /// `disabled` when the flag is off, `mock` when it is on.
    ///
    /// `mock` means the MOCK store, not the OS keychain.
    pub fn mode(self) -> &'static str {
        if self.enabled {
            "mock"
        } else {
            "disabled"
        }
    }
}

/// `Some("1")` after trimming is the only on value. Missing and every other
/// string leave the vault disabled.
pub fn flags_from_value(value: Option<&str>) -> VaultFlags {
    VaultFlags {
        enabled: value.map(str::trim) == Some("1"),
    }
}
