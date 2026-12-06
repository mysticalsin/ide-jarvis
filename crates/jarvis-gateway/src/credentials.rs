//! Credential slots for direct calls and CLI agents.
//!
//! Direct calls resolve a BYO API key slot. CLI agents resolve a subscription
//! login (`claude-code` or `codex`). The gateway log records the slot name,
//! never the secret bytes.
//!
//! [`MemoryKeychain`] is an in-process MOCK. [`OsKeychain`] is the production
//! slot and is not linked in this scaffold: `put` and `get` return
//! [`KeychainError::NotLinked`] and store nothing.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Non-cryptographic tag so a test can prove which secret was attached
/// without copying the secret into a log or a `Debug` impl.
pub fn secret_fingerprint(value: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Secret material. `Debug` is redacted. There is no `Display`.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Result<Self, KeychainError> {
        let value = value.into();
        if value.is_empty() {
            return Err(KeychainError::Empty);
        }
        Ok(Self(value))
    }

    pub fn fingerprint(&self) -> u64 {
        secret_fingerprint(&self.0)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    ByoApiKey,
    Subscription,
}

impl CredentialKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ByoApiKey => "byo_api_key",
            Self::Subscription => "subscription",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeychainError {
    Empty,
    Missing { slot: String },
    NotLinked { slot: String },
}

impl fmt::Display for KeychainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty secret"),
            Self::Missing { slot } => write!(f, "missing credential in slot {slot}"),
            Self::NotLinked { slot } => write!(f, "os keychain is not linked for slot {slot}"),
        }
    }
}

pub trait Keychain {
    /// `MOCK` for the in-memory stand-in, `not_linked` for the OS slot.
    fn label(&self) -> &'static str;
    fn put(&mut self, slot: &str, secret: Secret) -> Result<(), KeychainError>;
    fn get(&self, slot: &str) -> Result<Secret, KeychainError>;
}

/// Process-local credential map. Not the OS keychain.
#[derive(Debug)]
pub struct MemoryKeychain {
    label: &'static str,
    slots: BTreeMap<String, Secret>,
}

impl MemoryKeychain {
    pub fn mock() -> Self {
        Self {
            label: "MOCK",
            slots: BTreeMap::new(),
        }
    }
}

impl Keychain for MemoryKeychain {
    fn label(&self) -> &'static str {
        self.label
    }

    fn put(&mut self, slot: &str, secret: Secret) -> Result<(), KeychainError> {
        if slot.is_empty() {
            return Err(KeychainError::Missing {
                slot: slot.to_owned(),
            });
        }
        self.slots.insert(slot.to_owned(), secret);
        Ok(())
    }

    fn get(&self, slot: &str) -> Result<Secret, KeychainError> {
        self.slots
            .get(slot)
            .cloned()
            .ok_or_else(|| KeychainError::Missing {
                slot: slot.to_owned(),
            })
    }
}

/// OS keychain slot. This build does not link a platform keychain crate.
#[derive(Debug, Default)]
pub struct OsKeychain;

impl Keychain for OsKeychain {
    fn label(&self) -> &'static str {
        "not_linked"
    }

    fn put(&mut self, slot: &str, _secret: Secret) -> Result<(), KeychainError> {
        Err(KeychainError::NotLinked {
            slot: slot.to_owned(),
        })
    }

    fn get(&self, slot: &str) -> Result<Secret, KeychainError> {
        Err(KeychainError::NotLinked {
            slot: slot.to_owned(),
        })
    }
}
